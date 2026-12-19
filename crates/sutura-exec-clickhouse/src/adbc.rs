//! The `ClickHouse` ADBC transport, the only one this adapter has.
//!
//! The driver is the vendored, linked-or-mounted archive prepared by #1571. This module keeps the
//! request identity and channel options on one per-call connection, then hands the driver's Arrow
//! stream straight to `Accumulating`.
//!
//! An `impersonation-at-source` caller presented as a principal is run through `EXECUTE AS` on the
//! deployment's own sign-in; a caller presented with an exchanged token signs in with that token
//! instead.

use std::sync::Arc;
use std::time::Instant;

#[cfg(feature = "fixtures")]
use adbc_core::Optionable as _;
use adbc_core::error::{Error as CoreError, Status};
use adbc_core::options::{AdbcVersion, OptionDatabase, OptionStatement};
use adbc_core::{Connection as _, Database as _, Driver as _, Statement as _};
use adbc_driver_manager::{ManagedConnection, ManagedDriver};
use arrow_array::{Array, RecordBatch, RecordBatchReader as _, StringArray, StructArray};
use arrow_schema::{ArrowError, Field, Schema, SchemaRef};

use sutura_adbc::DriverLocation;
use sutura_domain::identity::{Presented, PresentedDisagreesWithPosture, Secret};
use sutura_domain::model::SourceName;
#[cfg(feature = "fixtures")]
use sutura_domain::model::TableName;
use sutura_domain::plan::{AnchorPlan, Executable, LegPlan};
use sutura_domain::source::{ImpersonationCapability, SourcePosture};
use sutura_domain::warehouse::cardinality::{CountsNotRead, DeclaredKey, KeyUniqueness};
use sutura_domain::warehouse::deadline::{Budget, Deadline};
use sutura_domain::warehouse::schema::TypeDialect;
use sutura_domain::warehouse::{Accumulating, AnchorRows, ResultBatches, ResultBudget, UnreadableCell, Warehouse};
use sutura_sql::generate::{generate, generate_key_probe, generate_leg, generate_stacked};
use sutura_sql::{Dialect, GenerateError, GeneratedQuery};

use crate::deadline;
use crate::execute_as::{ClickHouseUser, NotAClickHouseUser};
use crate::settings;
use crate::sum::{self, SlotScale, SumType};

const QUERY_TIMEOUT_SECONDS: &str = "clickhouse.client.timeout_seconds.query";
/// What the vendored driver's error text ends with when a read of the result stream outran
/// `QUERY_TIMEOUT_SECONDS` (`vendor/adbc_clickhouse/src/reader.rs`, `STREAM_TIMED_OUT`). Only text
/// crosses the driver's C interface: a typed signal needs upstream support (`adbc_ffi`'s
/// `ErrorFromArrayStream` carries none). The tier cell `a_stream_that_outruns_the_deadline_is_a_deadline`
/// ties this text to the driver the tier mounts.
const STREAM_TIMED_OUT: &str = "query result stream timed out";
const TLS_ROOT_CERTS: &str = "clickhouse.client.tls_root_certs";
const MTLS_CERT_CHAIN: &str = "clickhouse.client.mtls_cert_chain";
const MTLS_PRIVATE_KEY: &str = "clickhouse.client.mtls_private_key";
const MAX_EXECUTION_TIME: &str = "clickhouse.setting.max_execution_time";
pub const MOST_RESULT_ROWS: usize = 1_000_000;

/// TLS material already validated by the composition root, in the PEM shape the driver accepts.
#[derive(Clone)]
pub struct TlsOptions {
    root_certs: Option<String>,
    mtls_cert_chain: Option<String>,
    mtls_private_key: Option<String>,
}

impl core::fmt::Debug for TlsOptions {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TlsOptions")
            .field("root_certs", &self.root_certs.as_ref().map(|_| "<pem>"))
            .field("mtls_cert_chain", &self.mtls_cert_chain.as_ref().map(|_| "<pem>"))
            .field("mtls_private_key", &self.mtls_private_key.as_ref().map(|_| "<pem>"))
            .finish()
    }
}

impl TlsOptions {
    /// PEM roots, and optionally the client certificate and key, for one declared channel.
    #[must_use]
    pub const fn new(root_certs: Option<String>, mtls_cert_chain: Option<String>, mtls_private_key: Option<String>) -> Self {
        Self {
            root_certs,
            mtls_cert_chain,
            mtls_private_key,
        }
    }
}

/// Why the `ClickHouse` driver location could not be resolved.
#[derive(Debug, thiserror::Error)]
pub enum DriverLocationError {
    /// The mounted path did not meet the absolute-path requirement.
    #[error(transparent)]
    InvalidPath(#[from] sutura_adbc::UnusableDriverPath),
    /// This build carries no linked driver and no mount was declared.
    #[error("no `ClickHouse` ADBC driver is mounted or linked into this build")]
    NoDriver,
    /// The environment variable could not be interpreted as UTF-8.
    #[error("SUTURA_CLICKHOUSE_ADBC_DRIVER is not valid UTF-8")]
    NotUnicode,
}

/// The driver this process opens: the one this artefact links, else the one [`crate::MOUNTED_DRIVER`]
/// names. Never both: a build that links one never reads the variable.
pub fn driver_location() -> Result<DriverLocation, DriverLocationError> {
    located(DriverLocation::clickhouse_linked_in(), || {
        std::env::var(crate::MOUNTED_DRIVER)
    })
}

/// `linked` when there is one, and only otherwise what `named` reads: it is not called when `linked`
/// is `Some`.
fn located(
    linked: Option<DriverLocation>,
    named: impl FnOnce() -> Result<String, std::env::VarError>,
) -> Result<DriverLocation, DriverLocationError> {
    if let Some(linked) = linked {
        return Ok(linked);
    }
    match named() {
        Ok(path) => DriverLocation::parse(&path).map_err(DriverLocationError::InvalidPath),
        Err(std::env::VarError::NotPresent) => Err(DriverLocationError::NoDriver),
        Err(std::env::VarError::NotUnicode(_)) => Err(DriverLocationError::NotUnicode),
    }
}

#[derive(Debug)]
pub struct DriverMessage {
    text: String,
    status: Status,
    server: Option<ServerCode>,
}

impl DriverMessage {
    fn of(error: &CoreError) -> Self {
        Self {
            text: error.to_string(),
            status: error.status,
            server: ServerCode::parse(&error.message),
        }
    }

    /// The driver reports a server's error as `Internal`, so the server's own code decides.
    const fn refused_identity(&self) -> bool {
        matches!(self.status, Status::Unauthorized)
            || matches!(
                self.server,
                Some(ServerCode::ACCESS_DENIED | ServerCode::AUTHENTICATION_FAILED)
            )
    }

    const fn timed_out(&self) -> bool {
        matches!(self.status, Status::Timeout) || matches!(self.server, Some(ServerCode::TIMEOUT_EXCEEDED))
    }

    const fn refused_setting(&self) -> bool {
        matches!(
            self.server,
            Some(ServerCode::READONLY | ServerCode::SETTING_CONSTRAINT_VIOLATION)
        )
    }
}

/// The exception code `ClickHouse` opens its error text with (`Code: 497. DB::Exception: ...`),
/// the classification `transport::Http` reads too. The driver passes that text on as the message
/// behind its own fixed prefixes, which name no code, so the first `Code: ` is the server's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ServerCode(u32);

impl ServerCode {
    const TIMEOUT_EXCEEDED: Self = Self(159);
    const READONLY: Self = Self(164);
    const SETTING_CONSTRAINT_VIOLATION: Self = Self(452);
    const ACCESS_DENIED: Self = Self(497);
    const AUTHENTICATION_FAILED: Self = Self(516);

    fn parse(message: &str) -> Option<Self> {
        let (_, after) = message.split_once("Code: ")?;
        let digits = after.split(|c: char| !c.is_ascii_digit()).next()?;
        digits.parse().ok().map(Self)
    }
}

impl core::fmt::Display for DriverMessage {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.text)
    }
}

/// Why the ADBC `ClickHouse` path could not answer.
#[derive(Debug, thiserror::Error)]
pub enum AdbcError {
    #[error("could not load the ClickHouse ADBC driver: {0}")]
    Load(DriverMessage),
    #[error("ClickHouse ADBC call failed: {0}")]
    Driver(DriverMessage),
    /// The profile of the user the statement runs as forbids a setting the answer needs: it is
    /// `readonly`, or a constraint holds the setting away from sutura's value. Refused rather than
    /// answered without the setting, and [`source_refused`](Warehouse::source_refused): the same
    /// profile refuses the same statement again, so it is not an outage to retry.
    #[error("ClickHouse refused a setting the answer needs: {0}")]
    SettingRefused(DriverMessage),
    /// The rendered statement carries a top-level `keyword`, or does not open with `SELECT` or
    /// `WITH`, so its `SETTINGS` would not be its own and `EXECUTE AS` could lift it past the
    /// switch. Refused before it is sent.
    #[error("the rendered statement's settings would not be its own: {keyword}")]
    SettingsNotOwn { keyword: &'static str },
    #[error("could not read a ClickHouse ADBC result batch: {0}")]
    Batch(#[source] ArrowError),
    #[error("the ClickHouse ADBC result stream was refused: {0}")]
    Unannounced(#[source] sutura_domain::warehouse::UnannouncedBatch),
    #[error("the ClickHouse result exceeded the answer limit of {limit} rows")]
    AnswerRows { limit: u32 },
    #[error("the query parameters could not be assembled: {0}")]
    Parameters(#[source] ArrowError),
    #[error("the ClickHouse ADBC result could not be read as domain values: {0}")]
    Decode(#[source] UnreadableCell),
    #[error("column {column}'s decimal total has a digit past its column's scale of {scale}")]
    DecimalTotalPastScale { column: String, scale: usize },
    #[error("the request deadline was already spent before the statement was sent")]
    DeadlineSpent,
    #[error("the plan could not be rendered for ClickHouse")]
    Render(#[source] GenerateError),
    #[error("the source was handed a subject credential with no ClickHouse user")]
    NoPlaceForASubject,
    #[error("the principal is not a ClickHouse user this adapter can name")]
    NotAClickHouseUser(#[source] NotAClickHouseUser),
    #[error("the presented credential disagrees with the source posture")]
    PresentedDisagreesWithPosture(#[source] PresentedDisagreesWithPosture),
    #[error("the key probe did not return two counts")]
    KeyCounts(#[source] CountsNotRead),
    #[error("ClickHouse hash buckets were not declared for this source")]
    HashBucketsNotDeclared,
    #[error("the ClickHouse root estimate did not return two non-negative integer counts")]
    EstimateNotCounts,
    #[error("the ClickHouse bucket descriptor is malformed: {0}")]
    BucketDescriptor(#[source] InvalidBucketDescriptor),
    #[error("the ClickHouse bucket could not be rendered: {0}")]
    BucketRender(#[source] sutura_sql::generate::BucketsRefused),
    #[error("the ClickHouse partition's schema differs from the granted schema")]
    PartitionSchemaChanged,
    #[error("the ClickHouse partition identity disagrees with this source's posture")]
    PartitionIdentityDisagrees,
}

/// A `ClickHouse` warehouse over its ADBC driver.
pub struct AdbcClickHouseWarehouse {
    source: SourceName,
    posture: SourcePosture,
    driver: DriverLocation,
    endpoint: String,
    username: String,
    password: Secret,
    tls: Option<TlsOptions>,
    result_budget: ResultBudget,
    hash_buckets: bool,
}

impl core::fmt::Debug for AdbcClickHouseWarehouse {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AdbcClickHouseWarehouse")
            .field("source", &self.source)
            .field("endpoint", &self.endpoint)
            .field("driver", &self.driver)
            .finish_non_exhaustive()
    }
}

impl AdbcClickHouseWarehouse {
    /// Opens one source over a driver location and its declared channel.
    #[must_use]
    pub const fn new(
        source: SourceName,
        posture: SourcePosture,
        driver: DriverLocation,
        endpoint: String,
        username: String,
        password: Secret,
        tls: Option<TlsOptions>,
        result_budget: ResultBudget,
    ) -> Self {
        Self {
            source,
            posture,
            driver,
            endpoint,
            username,
            password,
            tls,
            result_budget,
            hash_buckets: false,
        }
    }

    /// Enables the per-key-consistent split this source explicitly acknowledged.
    #[must_use]
    pub const fn with_hash_buckets(mut self, _declared: &sutura_domain::source::HashBucketsDeclared) -> Self {
        self.hash_buckets = true;
        self
    }

    fn deliverable<'p>(&self, presented: &'p Presented) -> Result<RunsAs<'p>, AdbcError> {
        let (named, token) = match *presented {
            Presented::SharedServiceUser { .. } => (None, None),
            Presented::SubjectPrincipal { ref name } => (Some(name), None),
            Presented::SubjectSignIn { ref name, ref material } => (Some(name), Some(material)),
            Presented::SubjectToken { .. } => return Err(AdbcError::NoPlaceForASubject),
        };
        presented
            .agrees_with(&self.posture, &self.source)
            .map_err(AdbcError::PresentedDisagreesWithPosture)?;
        let Some(name) = named else {
            return Ok(RunsAs::Deployment);
        };
        let user = ClickHouseUser::parse(name.as_str()).map_err(AdbcError::NotAClickHouseUser)?;
        Ok(match token {
            None => RunsAs::Switched(user),
            Some(token) => RunsAs::SignedIn { user, token },
        })
    }

    fn render(executable: Executable<'_>) -> Result<GeneratedQuery, AdbcError> {
        match executable {
            Executable::Query(plan) => generate(plan, Dialect::ClickHouse),
            Executable::Leg(leg) => generate_leg(leg, Dialect::ClickHouse),
            Executable::Stacked(plan) => generate_stacked(plan, Dialect::ClickHouse),
        }
        .map_err(AdbcError::Render)
    }

    /// One connection to `endpoint` signed in as `username`, carrying the request settings that
    /// decide what the rows say and the declared channel's TLS material.
    fn connect(&self, endpoint: &str, username: &str, password: &Secret) -> Result<ManagedConnection, AdbcError> {
        let mut driver = load_driver(&self.driver)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the deployment password's destination is the ADBC driver's connection handshake, which is the one place the value itself is the payload"
        )]
        let mut options = vec![
            (OptionDatabase::Uri, endpoint.to_owned().into()),
            (OptionDatabase::Username, username.to_owned().into()),
            (OptionDatabase::Password, password.expose_secret().to_owned().into()),
        ];
        options.extend(settings::driver_options().map(|(key, value)| (OptionDatabase::Other(key), value.into())));
        if let Some(tls) = &self.tls {
            if let Some(value) = &tls.root_certs {
                options.push((OptionDatabase::Other(TLS_ROOT_CERTS.to_owned()), value.clone().into()));
            }
            if let Some(value) = &tls.mtls_cert_chain {
                options.push((OptionDatabase::Other(MTLS_CERT_CHAIN.to_owned()), value.clone().into()));
            }
            if let Some(value) = &tls.mtls_private_key {
                options.push((OptionDatabase::Other(MTLS_PRIVATE_KEY.to_owned()), value.clone().into()));
            }
        }
        driver
            .new_database_with_opts(options)
            .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))?
            .new_connection()
            .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))
    }

    /// Opens the adapter on the tier at `host:port`, as the tier's one declared user and resolving
    /// every unqualified table name in `database`.
    ///
    /// The database is created here if absent, so several opens can share one server without
    /// clobbering each other's tables. `sutura_exec_postgres::fixture::FixtureCredential::conninfo_in`'s
    /// shape, over a database because that is `ClickHouse`'s namespace for a table. The driver is
    /// the one a served source reads, named by [`driver_location`].
    ///
    /// # Errors
    ///
    /// A `database` that is not a word, no driver to reach the tier, and the server refusing the
    /// statement that creates the database.
    #[cfg(feature = "fixtures")]
    pub fn connect_in_database(
        source: SourceName,
        posture: SourcePosture,
        host: &str,
        port: u16,
        credential: &crate::fixture::FixtureCredential,
        database: &str,
        result_budget: ResultBudget,
    ) -> Result<Self, crate::fixture::FixtureError> {
        crate::fixture::connect_in_database(source, posture, host, port, credential, database, result_budget)
    }

    /// Exposes a fixture CSV as a table.
    ///
    /// Columns are typed by `sutura_domain::warehouse::csv::infer` (see [`crate::fixture`] for the
    /// one deliberate departure), and the rows go to the server as one bulk-ingested batch of those
    /// types.
    ///
    /// The rows go into a staging table of this load's own, which then replaces `table` in one
    /// `CREATE OR REPLACE ... AS SELECT`: a reader of `table` sees its previous rows or the new
    /// ones, never an empty table, and a load refused before the swap leaves `table` as it was.
    ///
    /// # Errors
    ///
    /// An unreadable or unclassifiable file, an empty cell (which a non-`Nullable` column would read
    /// as its type's default), a blank line, and the server refusing a statement.
    #[cfg(feature = "fixtures")]
    pub fn load_csv(&self, table: &TableName, path: &std::path::Path) -> Result<(), crate::fixture::FixtureError> {
        crate::fixture::load_csv(self, table, path)
    }

    /// [`Self::load_csv`], except a column holding an empty cell is `Nullable`, so the cell is NULL.
    ///
    /// # Errors
    ///
    /// [`Self::load_csv`]'s, bar the empty cell.
    #[cfg(feature = "fixtures")]
    pub fn load_federated_csv(&self, table: &TableName, path: &std::path::Path) -> Result<(), crate::fixture::FixtureError> {
        crate::fixture::load_federated_csv(self, table, path)
    }

    /// The conformance corpus keeps exact Decimal columns and its empty cells as NULL.
    ///
    /// # Errors
    ///
    /// [`Self::load_csv`]'s, bar the empty cell.
    #[cfg(feature = "fixtures")]
    pub fn load_conformance_csv(&self, table: &TableName, path: &std::path::Path) -> Result<(), crate::fixture::FixtureError> {
        crate::fixture::load_conformance_csv(self, table, path)
    }

    /// `query` run as the deployment and answered as rows, for a fixture cell whose statement the
    /// port has no [`Executable`] for.
    ///
    /// # Errors
    ///
    /// The server's refusal, or an answer this adapter cannot read.
    #[cfg(feature = "fixtures")]
    pub fn rows_of(&self, query: &GeneratedQuery, deadline: Deadline) -> Result<sutura_domain::warehouse::RowSet, AdbcError> {
        self.run(query, deadline, MOST_RESULT_ROWS, &RunsAs::Deployment)?
            .to_rows()
            .map_err(AdbcError::Decode)
    }

    /// Runs `sql`, which answers no rows, against this source's own endpoint.
    #[cfg(feature = "fixtures")]
    pub(crate) fn command(&self, sql: &str) -> Result<(), AdbcError> {
        self.command_at(&self.endpoint, sql)
    }

    /// Runs `sql`, which answers no rows, against `endpoint` - one that names no database, for the
    /// statement that creates this source's.
    #[cfg(feature = "fixtures")]
    pub(crate) fn command_at(&self, endpoint: &str, sql: &str) -> Result<(), AdbcError> {
        let mut connection = self.connect(endpoint, &self.username, &self.password)?;
        let mut statement = connection
            .new_statement()
            .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))?;
        statement
            .set_sql_query(sql)
            .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))?;
        update(&mut statement)
    }

    /// Appends `batch` to `table`, which already exists, through the driver's bulk ingest.
    #[cfg(feature = "fixtures")]
    pub(crate) fn ingest(&self, table: &str, batch: RecordBatch) -> Result<(), AdbcError> {
        let mut connection = self.connect(&self.endpoint, &self.username, &self.password)?;
        let mut statement = connection
            .new_statement()
            .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))?;
        statement
            .set_option(OptionStatement::TargetTable, table.into())
            .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))?;
        statement
            .bind(batch)
            .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))?;
        update(&mut statement)
    }

    fn run(
        &self,
        query: &GeneratedQuery,
        deadline: Deadline,
        most_rows: usize,
        runs_as: &RunsAs<'_>,
    ) -> Result<ResultBatches, AdbcError> {
        self.run_sql(query.sql(), query.params(), deadline, most_rows, runs_as)
    }

    fn run_sql(
        &self,
        sql: &str,
        params: &[sutura_domain::warehouse::ParamValue],
        deadline: Deadline,
        most_rows: usize,
        runs_as: &RunsAs<'_>,
    ) -> Result<ResultBatches, AdbcError> {
        if deadline::refuse_if_spent(deadline).is_err() {
            return Err(AdbcError::DeadlineSpent);
        }
        let (username, password) = match *runs_as {
            RunsAs::Deployment | RunsAs::Switched(_) => (self.username.as_str(), &self.password),
            RunsAs::SignedIn { ref user, token } => (user.as_str(), token),
        };
        let mut connection = self.connect(&self.endpoint, username, password)?;
        let mut statement = connection
            .new_statement()
            .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))?;
        let seconds = bound_by(&mut statement, deadline, Instant::now())?;
        let sql = settings::with_clause(&rewrite_placeholders(sql, params)?, seconds)
            .map_err(|settings::Lifted(keyword)| AdbcError::SettingsNotOwn { keyword })?;
        let sql = match *runs_as {
            RunsAs::Switched(ref user) => user.execute_as(&sql),
            RunsAs::Deployment | RunsAs::SignedIn { .. } => sql,
        };
        let execution = sutura_domain::warehouse::execution::Execution::sql(
            self.source.clone(),
            TypeDialect::ClickHouse,
            sql.clone(),
            params,
        );
        statement
            .set_sql_query(sql)
            .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))?;
        if let Some(batch) = sutura_adbc::parameter_batch(params).map_err(AdbcError::Parameters)? {
            statement
                .bind(batch)
                .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))?;
        }
        execute_to_completion(&mut statement, most_rows, self.result_budget).map(|rows| rows.with_execution(execution))
    }
    /// Estimates and cuts an opted-in lookup leg under its whole-read identity.
    ///
    /// # Errors
    ///
    /// The source's failure to estimate or describe the leg, or to render its buckets.
    pub fn split_by_estimate(
        &self,
        leg: &LegPlan,
        presented: &Presented,
        deadline: Deadline,
        above_bytes: core::num::NonZeroU64,
        per_stream_bound: core::num::NonZeroUsize,
        ready_workers: core::num::NonZeroUsize,
    ) -> Result<Planned<'_>, AdbcError> {
        buckets::split_by_estimate(self, leg, presented, deadline, above_bytes, per_stream_bound, ready_workers)
    }

    /// Reads the granted bucket under the declared identity after caller-side grant admission.
    ///
    /// # Errors
    ///
    /// An undeclared split, malformed descriptor, mismatched identity or schema, and source failures.
    pub fn read_partition(
        &self,
        leg: &LegPlan,
        descriptor: &[u8],
        granted: &SchemaRef,
        identity: PartitionIdentity,
        deadline: Deadline,
    ) -> Result<ResultBatches, AdbcError> {
        buckets::read_partition(self, leg, descriptor, granted, identity, deadline)
    }
}

mod buckets;

pub use buckets::{BucketDescriptor, BucketSplit, InvalidBucketDescriptor, PartitionIdentity, Planned};
#[cfg(test)]
mod driver_order_tests;
#[cfg(test)]
mod sum_slot;
#[cfg(test)]
mod tests;

/// Who a statement runs as. `Switched` signs in as the deployment and sends the one statement as
/// [`ClickHouseUser::execute_as`] - the per-statement form, so the switch ends with the statement.
enum RunsAs<'a> {
    Deployment,
    Switched(ClickHouseUser),
    SignedIn { user: ClickHouseUser, token: &'a Secret },
}

fn load_driver(location: &DriverLocation) -> Result<ManagedDriver, AdbcError> {
    if let Some(path) = location.mounted() {
        return ManagedDriver::load_dynamic_from_filename(path, Some(b"AdbcClickhouseInit"), AdbcVersion::default())
            .map_err(|error| AdbcError::Load(DriverMessage::of(&error)));
    }
    sutura_adbc::linked_clickhouse_driver().map_err(|error| AdbcError::Load(DriverMessage::of(&error)))
}

fn rewrite_placeholders(statement: &str, params: &[sutura_domain::warehouse::ParamValue]) -> Result<String, AdbcError> {
    if params.is_empty() {
        return Ok(statement.to_owned());
    }
    let found = statement.matches('?').count();
    if found != params.len() {
        return Err(AdbcError::Driver(DriverMessage {
            text: format!(
                "the rendered statement carried {found} placeholders, and {} parameters were bound",
                params.len()
            ),
            status: Status::InvalidArguments,
            server: None,
        }));
    }
    let mut out = String::with_capacity(statement.len() + params.len() * 12);
    let mut parts = statement.split('?').collect::<Vec<_>>().into_iter();
    let Some(tail) = parts.next_back() else {
        return Ok(out);
    };
    for (index, (part, param)) in parts.zip(params.iter()).enumerate() {
        out.push_str(part);
        out.push_str("{p");
        out.push_str(&index.to_string());
        out.push(':');
        out.push_str(match param {
            sutura_domain::warehouse::ParamValue::Text(_) => "String",
            sutura_domain::warehouse::ParamValue::Date(_) => "Date",
        });
        out.push('}');
    }
    out.push_str(tail);
    Ok(out)
}

/// Bounds `statement` by `deadline` twice: the server stops its work at `max_execution_time`, and
/// the driver ends its own wait - for the first response and for every later batch of the result
/// stream - at the exact remainder. Answers the whole seconds the server was given.
fn bound_by<S>(statement: &mut S, deadline: Deadline, now: Instant) -> Result<u64, AdbcError>
where
    S: adbc_core::Optionable<Option = OptionStatement>,
{
    let seconds = deadline::max_execution_time_seconds(deadline, now).ok_or(AdbcError::DeadlineSpent)?;
    let client = deadline::client_timeout_seconds(deadline, now).ok_or(AdbcError::DeadlineSpent)?;
    for (key, value) in [(QUERY_TIMEOUT_SECONDS, client), (MAX_EXECUTION_TIME, seconds.to_string())] {
        statement
            .set_option(OptionStatement::Other(key.to_owned()), value.into())
            .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))?;
    }
    Ok(seconds)
}

/// Whether a read of the result stream ended in the deadline: the server's `TIMEOUT_EXCEEDED`
/// arriving in the stream, or - with no server code in the text - the driver's own client-side
/// bound. A text that carries another server code is not a deadline, whatever else it says.
fn stream_timed_out(error: &ArrowError) -> bool {
    let text = error.to_string();
    ServerCode::parse(&text).map_or_else(
        || text.ends_with(STREAM_TIMED_OUT),
        |code| code == ServerCode::TIMEOUT_EXCEEDED,
    )
}

/// Runs the statement for its effect. The fixture loader's only call of the method the workspace
/// bans for PostgreSQL's simple protocol, kept on the one statement it names.
#[cfg(feature = "fixtures")]
#[expect(
    clippy::disallowed_methods,
    reason = "the text is a fixture load's DDL or a bulk ingest, built from a parsed table name, a validated database word and the loader's own staging name - never caller text - and the ClickHouse driver sends one statement per request"
)]
fn update<S>(statement: &mut S) -> Result<(), AdbcError>
where
    S: adbc_core::Statement,
{
    statement
        .execute_update()
        .map(|_rows| ())
        .map_err(|error| AdbcError::Driver(DriverMessage::of(&error)))
}

fn execute_to_completion<S>(statement: &mut S, most_rows: usize, budget: ResultBudget) -> Result<ResultBatches, AdbcError>
where
    S: adbc_core::Statement,
{
    let reader = statement.execute().map_err(|error| {
        let message = DriverMessage::of(&error);
        if message.refused_setting() {
            AdbcError::SettingRefused(message)
        } else {
            AdbcError::Driver(message)
        }
    })?;
    let schema = reader.schema();
    let mut accumulating = None;
    for batch in reader {
        let batch = batch.map_err(AdbcError::Batch)?;
        let batch = normalize_batch(&batch)?;
        if accumulating.is_none() {
            accumulating = Some(Accumulating::announcing(batch.schema(), most_rows, budget));
        }
        if let Some(accumulating) = accumulating.as_mut() {
            accumulating.push(batch).map_err(AdbcError::Unannounced)?;
        }
    }
    Ok(accumulating.map_or_else(
        || Accumulating::announcing(schema, most_rows, budget).finish(),
        Accumulating::finish,
    ))
}

/// The `ClickHouse` sum expression is a tuple carrying a type name and three nullable slots. The
/// ADBC driver reports that tuple faithfully as an Arrow `Struct`; the domain reader accepts the
/// scalar total, so select the slot named by the type before the batch enters `Accumulating`, and
/// read a decimal slot at the column's own scale.
fn normalize_batch(batch: &RecordBatch) -> Result<RecordBatch, AdbcError> {
    let schema = batch.schema();
    let mut fields = Vec::with_capacity(schema.fields().len());
    let mut columns = Vec::with_capacity(batch.num_columns());
    for (field, column) in schema.fields().iter().zip(batch.columns()) {
        let Some(struct_array) = column.as_any().downcast_ref::<StructArray>() else {
            fields.push(Arc::clone(field));
            columns.push(Arc::clone(column));
            continue;
        };
        if struct_array.num_columns() != 4 || batch.num_rows() == 0 {
            fields.push(Arc::clone(field));
            columns.push(Arc::clone(column));
            continue;
        }
        let Some(type_names) = struct_array.column(0).as_any().downcast_ref::<StringArray>() else {
            return Err(unsupported_struct(field));
        };
        if type_names.is_null(0) {
            return Err(unsupported_struct(field));
        }
        let Some(sum_type) = SumType::parse(type_names.value(0)) else {
            return Err(unsupported_struct(field));
        };
        for row in 1..type_names.len() {
            if !type_names.is_null(row) && type_names.value(row) != type_names.value(0) {
                return Err(unsupported_struct(field));
            }
        }
        let slot = struct_array.column(sum_type.slot());
        // A `tuple()` is never `Nullable`, so the server declares the column non-nullable and only
        // its slots nullable: the total takes its slot's nullability, or a NULL total is refused.
        let nullable = field.is_nullable()
            || struct_array
                .fields()
                .get(sum_type.slot())
                .is_some_and(|slot| slot.is_nullable());
        let selected: Arc<dyn Array> = match sum_type {
            SumType::Decimal { scale } => Arc::new(sum::at_scale(slot, scale).map_err(|refused| match refused {
                SlotScale::NotADecimalSlot => unsupported_struct(field),
                SlotScale::PastScale => AdbcError::DecimalTotalPastScale {
                    column: field.name().to_owned(),
                    scale,
                },
            })?),
            SumType::Integer | SumType::Float => Arc::clone(slot),
        };
        fields.push(Arc::new(
            field
                .as_ref()
                .clone()
                .with_data_type(selected.data_type().clone())
                .with_nullable(nullable),
        ));
        columns.push(selected);
    }
    let schema = Arc::new(Schema::new(fields));
    RecordBatch::try_new(schema, columns).map_err(AdbcError::Batch)
}

fn unsupported_struct(field: &Field) -> AdbcError {
    AdbcError::Decode(UnreadableCell::UnsupportedType {
        column: field.name().to_owned(),
        arrow_type: format!("{}", field.data_type()),
    })
}

impl Warehouse for AdbcClickHouseWarehouse {
    type Error = AdbcError;

    const IMPERSONATION: ImpersonationCapability = ImpersonationCapability::PerSubjectCredential;
    const EXECUTES_LEGS: bool = true;

    fn source(&self) -> &SourceName {
        &self.source
    }

    fn posture(&self) -> &SourcePosture {
        &self.posture
    }

    fn execute(
        &self,
        executable: Executable<'_>,
        presented: &Presented,
        deadline: Deadline,
    ) -> Result<ResultBatches, Self::Error> {
        let runs_as = self.deliverable(presented)?;
        let most_rows = executable.row_limit().unwrap_or(MOST_RESULT_ROWS);
        let answer_limit = match executable {
            Executable::Query(plan) => Some(plan.max_rows()),
            Executable::Stacked(plan) => Some(plan.max_rows()),
            Executable::Leg(_) => None,
        };
        self.run(&Self::render(executable)?, deadline, most_rows, &runs_as)
            .map_err(|error| match (answer_limit, error) {
                (Some(limit), AdbcError::Unannounced(sutura_domain::warehouse::UnannouncedBatch::OverBound { .. })) => {
                    AdbcError::AnswerRows { limit }
                }
                (_, cause) => cause,
            })
    }

    fn accepts_planned_statements(&self) -> bool {
        true
    }

    fn execute_planned_statement(
        &self,
        statement: &sutura_domain::raw::RawStatement,
        _tables: &std::collections::BTreeSet<sutura_domain::model::QualifiedTable>,
        presented: &Presented,
        deadline: Deadline,
    ) -> sutura_domain::warehouse::RawExecution<Self::Error> {
        Some((|| {
            let runs_as = self.deliverable(presented)?;
            let query = GeneratedQuery::literal(self.source.clone(), statement.as_str().to_owned());
            let rows = self.run(&query, deadline, MOST_RESULT_ROWS, &runs_as)?;
            let (columns, rows) = rows.to_rows().map_err(AdbcError::Decode)?.into_parts();
            Ok(sutura_domain::warehouse::RawRows::of(columns, rows))
        })())
    }

    fn type_dialect(&self) -> Option<TypeDialect> {
        Some(TypeDialect::ClickHouse)
    }

    fn verify_anchor(&self, plan: AnchorPlan<'_>) -> Result<AnchorRows, Self::Error> {
        let query = generate(plan.plan(), Dialect::ClickHouse).map_err(AdbcError::Render)?;
        let rows = self.run(&query, boot_deadline(), MOST_RESULT_ROWS, &RunsAs::Deployment)?;
        rows.to_rows().map(AnchorRows::of).map_err(AdbcError::Decode)
    }

    fn declared_key(&self, key: DeclaredKey<'_>) -> Result<KeyUniqueness, Self::Error> {
        let query = generate_key_probe(&key, Dialect::ClickHouse).map_err(AdbcError::Render)?;
        let rows = self.run(&query, boot_deadline(), MOST_RESULT_ROWS, &RunsAs::Deployment)?;
        let rows = rows.to_rows().map_err(AdbcError::Decode)?;
        KeyUniqueness::read(&rows).map_err(AdbcError::KeyCounts)
    }

    fn source_refused(&self, error: &Self::Error) -> bool {
        matches!(error, AdbcError::Driver(message) | AdbcError::Load(message) if message.refused_identity())
            || matches!(error, AdbcError::SettingRefused(_))
    }

    fn deadline_exceeded(&self, error: &Self::Error) -> bool {
        matches!(error, AdbcError::DeadlineSpent)
            || matches!(error, AdbcError::Driver(message) if message.timed_out())
            || matches!(error, AdbcError::Batch(error) if stream_timed_out(error))
    }

    fn result_did_not_fit(&self, error: &Self::Error) -> bool {
        self.result_limit(error).is_some()
    }

    fn result_limit(&self, error: &Self::Error) -> Option<sutura_domain::warehouse::ResultLimit> {
        match error {
            AdbcError::AnswerRows { limit } => Some(sutura_domain::warehouse::ResultLimit::AnswerRows { limit: *limit }),
            AdbcError::Unannounced(cause) => cause.result_limit(),
            _ => None,
        }
    }
}

fn boot_deadline() -> Deadline {
    #[expect(
        clippy::expect_used,
        reason = "3600 seconds is a literal, non-zero constant - Budget::parse can only fail on zero, so this cannot actually panic"
    )]
    let budget = Budget::parse(core::time::Duration::from_secs(3600)).expect("3600 seconds is a non-zero duration");
    Deadline::opened_at(Instant::now(), budget)
}
