//! The PostgreSQL adapter's one transport, the second adapter on `sutura-adbc` (`telekom/sutura#913`).
//!
//! The [`Warehouse`](sutura_domain::warehouse::Warehouse) port over the self-built driver
//! (`nix/postgres-adbc.nix`), answering with [`PostgresError`](crate::PostgresError). A certified
//! answer's Arrow batches are handed on as they arrive, except a `NUMERIC` column, which `numeric`
//! re-reads per cell. **Every `kind: postgres` source is answered here**: the composition root
//! constructs [`AdbcPostgres`](crate::adbc::AdbcPostgres) for each, over the driver this artefact
//! links (both musl triples) or the one `SUTURA_POSTGRES_ADBC_DRIVER` names.
//!
//! # What holds what
//!
//! - **Caller text reaches the driver only through `execute`.** The pinned driver
//!   (`apache-arrow-adbc-24`) sends a parameterless `execute_update` through `PQexec`, the simple
//!   protocol, which runs every statement of a multi-statement string; `execute` asks for a result
//!   stream and goes through `PQprepare`, where the server refuses a second statement at `Parse`.
//!   So `session`'s `Setting::apply` is the one shipped `execute_update` here, its text is fixed
//!   literals, a [`NonZeroU32`](core::num::NonZeroU32) and a snapshot id held to hex digits and
//!   hyphens (the `fixtures` loader is the other, in no release), and `clippy.toml` bans every other
//!   call in the workspace - except one written inside an existing `disallowed_methods`
//!   expectation's scope, which that expectation covers too (the ban's own entry states it).
//! - **The per-request deadline is `SET LOCAL statement_timeout`** in the transaction the driver
//!   opens when autocommit is switched off, clamped to the ceiling
//!   (`SUTURA_DEV_STATEMENT_TIMEOUT_MS` in a `fixtures` build, else 15 s), and rolled back - all but
//!   a split leg's exporting transaction, which [`SplitLeg`](crate::adbc::SplitLeg) holds open. A
//!   statement the server cancelled for it (`57014`), or a stream that failed once that timeout had
//!   run out, is the deadline to `Warehouse::deadline_exceeded`.
//! - **The channel is the declared one.** [`Conninfo`](crate::adbc::Conninfo) builds the libpq
//!   connection string from the declaration and classifies every libpq keyword, pinning each one the
//!   environment could weaken; its own header carries what it refuses and what it cannot pin.
//! - **The driver is the linked one where there is one.**
//!   [`PostgresDriver`](crate::adbc::PostgresDriver) is the archive this artefact links (both musl
//!   triples) or a mounted `.so` (every other build).
//!
//! # Limits
//!
//! - **`NUMERIC` is read exactly** (`numeric`): scale-zero text that fits an `i64` is an integer,
//!   the rest exact text - except a domain over it, which the driver tags with the domain's name and
//!   so stays text. `tests/types.rs` holds each mapped type against the tier through the real driver.
//! - **The cells here are a fake connection**; the integration tests are what reach a server through
//!   a real driver (mounted on a host, linked in `nix/shipped.nix`'s musl test build). The server
//!   refusing a multi-statement string at `Parse` is held there; the driver's `BEGIN` on
//!   autocommit-off is read off its source and observed only through `SET LOCAL` taking effect.
//!   `tests/kerberos.rs`'s Kerberos sign-in and its refused negative control (a declared service the
//!   KDC does not know) run through the linked `x86_64` musl driver, in its CI venue alone.
//! - **Loading and connecting are outside the deadline**: the driver is loaded and a connection
//!   opened per call, and only the statement runs under `SET LOCAL`.
//! - **Every port method.** `session`'s header says what each sends.
//! - **One declared identity.** A source signs in only as its declared shared service account: with
//!   a password or a client certificate, or as the one Kerberos principal the process's named
//!   credential cache holds, when [`Conninfo::kerberos`](crate::adbc::Conninfo::kerberos) declares it
//!   (the linked libpq through a static MIT krb5, `nix/postgres-adbc.nix`). No settings key selects
//!   Kerberos yet. OAuth and per-caller sign-in are not supported: [`Conninfo`](crate::adbc::Conninfo)
//!   refuses SSPI and OAuth on either driver, and the linked libpq is built without libcurl.

mod numeric;
mod session;
mod split;
mod uuid;

use std::collections::BTreeSet;

use adbc_driver_manager::ManagedConnection;
pub use session::MOST_RESULT_ROWS;
pub use split::{InvalidDescriptor, Partition, PartitionDescriptor, Planned, SplitLeg};
use sutura_adbc::parameter_batch;
pub use sutura_adbc_postgres::{
    AdbcError, Channel, Conninfo, GssEncryption, InvalidKerberosService, Kerberos, KerberosService, MOUNTED_DRIVER, NoDriver,
    PostgresDriver, UnusableChannel, UnusableDriverPath,
};
use sutura_domain::identity::Presented;
use sutura_domain::model::SourceName;
use sutura_domain::plan::{AnchorPlan, Executable};
use sutura_domain::raw::RawStatement;
use sutura_domain::source::{ImpersonationCapability, SourcePosture};
use sutura_domain::warehouse::cardinality::{DeclaredKey, KeyUniqueness};
use sutura_domain::warehouse::deadline::Deadline;
use sutura_domain::warehouse::schema::TypeDialect;
use sutura_domain::warehouse::{AnchorRows, PreFlight, RawExecution, RawRows, ResultBatches, ResultBudget, RowSet, Warehouse};
use sutura_sql::generate::{generate, generate_key_probe, generate_leg, generate_stacked};
use sutura_sql::{Dialect, GeneratedQuery};

use crate::PostgresError;
use crate::deadline::refuse_if_spent;

/// A PostgreSQL source reached through its ADBC driver, behind the [`Warehouse`] port.
#[derive(Debug)]
pub struct AdbcPostgres {
    source: SourceName,
    posture: SourcePosture,
    driver: PostgresDriver,
    conninfo: Conninfo,
    statement_timeout_ceiling_ms: u32,
    result_budget: ResultBudget,
    unbounded_number: Option<sutura_domain::warehouse::schema::UnboundedNumber>,
}

impl AdbcPostgres {
    /// Takes the source, the driver, the connection string it connects with and the byte budget a
    /// result stream is held to - the deployment's configured working set.
    ///
    /// Reads the statement-timeout ceiling a request's own budget may only narrow:
    /// `SUTURA_DEV_STATEMENT_TIMEOUT_MS` in a `fixtures` build, a fixed 15 s in every other.
    ///
    /// # Errors
    ///
    /// [`PostgresError::InvalidStatementTimeout`] where that tuning value is not a millisecond count.
    pub fn new(
        source: SourceName,
        posture: SourcePosture,
        driver: PostgresDriver,
        conninfo: Conninfo,
        result_budget: ResultBudget,
    ) -> Result<Self, PostgresError> {
        Ok(Self {
            source,
            posture,
            driver,
            conninfo,
            statement_timeout_ceiling_ms: crate::statement_timeout_ms()?,
            result_budget,
            unbounded_number: None,
        })
    }

    /// Selects exact text for unbounded PostgreSQL NUMERIC columns in planned schemas.
    #[must_use]
    pub const fn with_unbounded_number(mut self, policy: Option<sutura_domain::warehouse::schema::UnboundedNumber>) -> Self {
        self.unbounded_number = policy;
        self
    }

    /// `leg` as at most `partitions` ranges of its root table, under one exported snapshot -
    /// fewer when the table has fewer pages, and one for any root `split`'s header reads whole.
    ///
    /// # Errors
    ///
    /// What `Warehouse::execute` refuses before it sends a statement - a presented identity this
    /// source does not serve, a spent deadline, a leg that does not render - and the exporting
    /// connection's driver or server failure.
    pub fn split_leg(
        &self,
        leg: &sutura_domain::plan::LegPlan,
        partitions: core::num::NonZeroUsize,
        presented: &Presented,
        deadline: Deadline,
    ) -> Result<SplitLeg<'_>, PostgresError> {
        split::open(self, leg, partitions, presented, deadline)
    }

    /// Whether `leg`'s root should be read whole or split, and into how many partitions - the
    /// catalog's own `relpages`/`reltuples` and the session's page size, decided by
    /// `sutura_domain::plan::decide` against `above_bytes`, over the one export a
    /// [`split::Planned::Split`] then cuts under directly - never a second one from
    /// [`Self::split_leg`].
    ///
    /// # Errors
    ///
    /// What `Warehouse::execute` refuses before it sends a statement - a presented identity this
    /// source does not serve, a spent deadline, a leg whose root does not quote - and the exporting
    /// connection's driver or server failure.
    pub fn split_by_estimate(
        &self,
        leg: &sutura_domain::plan::LegPlan,
        presented: &Presented,
        deadline: Deadline,
        above_bytes: core::num::NonZeroU64,
        per_stream_bound: core::num::NonZeroUsize,
        ready_workers: core::num::NonZeroUsize,
    ) -> Result<split::Planned<'_>, PostgresError> {
        split::split_by_estimate(self, leg, presented, deadline, above_bytes, per_stream_bound, ready_workers)
    }

    /// The one range of `leg` that `descriptor` - bytes [`Partition::descriptor`] minted - names,
    /// on a fresh connection that imports the descriptor's snapshot first, under the same per-stream
    /// bound as [`Partition::read`]. The statement is generated from `leg` here; the descriptor
    /// carries none.
    ///
    /// **The limits**: its one production caller is a reading worker's partition reader in
    /// `sutura-cli`, after the worker admitted the task's grant and re-certified the leg against its
    /// own catalog; a planning node routes it a split leaf only for a leg granted through
    /// [`SplitLeg::schema`] and [`Partition::descriptor`], `github.com/telekom/sutura#828`. It takes no presented identity and does not authenticate
    /// `descriptor`, so it reads as the adapter's service user for whoever holds the bytes - a source
    /// declared `shared-service-user` because startup refuses any other posture for Postgres, not
    /// because this reads one. Deciding who may ask, and keeping the bytes intact on the wire, is the
    /// task grant's. A forged but well-formed descriptor names at most a page range of `leg` - up to
    /// all of it, never another statement - under any snapshot still exported in this database,
    /// whichever session or role exported it, possibly an older one than the split's. `clippy.toml`
    /// bans the call, so each caller is an `#[expect]` a reviewer sees.
    ///
    /// # Errors
    ///
    /// [`PostgresError::MalformedDescriptor`] for bytes that do not parse, before any connection
    /// opens; a leg that does not render; a spent deadline; a stream past the per-stream bound; and
    /// the driver's or the server's failure - among them a snapshot whose exporting transaction has
    /// ended, which no longer imports, and whose message from the server quotes the snapshot id.
    pub fn read_partition(
        &self,
        leg: &sutura_domain::plan::LegPlan,
        descriptor: &[u8],
        deadline: Deadline,
    ) -> Result<ResultBatches, PostgresError> {
        split::read_partition(self, leg, descriptor, deadline)
    }

    fn connection(&self) -> Result<ManagedConnection, AdbcError> {
        self.driver.connect(&self.conninfo)
    }

    /// Connects, and runs `step` on the connection.
    fn connected<T>(&self, step: impl FnOnce(&mut ManagedConnection) -> Result<T, AdbcError>) -> Result<T, PostgresError> {
        let mut connection = self.connection()?;
        Ok(step(&mut connection)?)
    }

    /// The raw tool's one statement, `READ ONLY` - `docs/adr/0013`'s three properties, `session::raw`.
    fn raw(&self, statement: &RawStatement, presented: &Presented, deadline: Deadline) -> Result<RawRows, PostgresError> {
        crate::deliverable(&self.source, &self.posture, presented)?;
        refuse_if_spent(deadline)?;
        let ceiling = self.statement_timeout_ceiling_ms;
        raw_rows(
            &self.connected(|connection| session::raw(connection, statement.as_str(), ceiling, self.result_budget, deadline))?,
        )
    }

    /// A boot-path statement's rows: no deadline, the connect-time ceiling alone.
    fn boot(&self, query: &GeneratedQuery) -> Result<RowSet, PostgresError> {
        let bound = parameter_batch(query.params()).map_err(AdbcError::Parameters)?;
        let batches = self.connected(|connection| {
            session::boot(
                connection,
                query.sql(),
                bound,
                self.statement_timeout_ceiling_ms,
                self.result_budget,
            )
        })?;
        numeric::rows(&batches)
    }

    /// Creates `schema` if it is not there - the per-cell isolation a fixture opens with
    /// [`Conninfo::in_schema`].
    ///
    /// # Errors
    ///
    /// [`PostgresError::Fixture`] where the server refused it, and the driver's load or connect.
    #[cfg(feature = "fixtures")]
    pub fn create_schema(&self, schema: &str) -> Result<(), PostgresError> {
        let statement = format!("CREATE SCHEMA IF NOT EXISTS \"{}\"", schema.replace('"', "\"\""));
        self.loaded(schema, "<schema>", &statement)
    }

    /// Exposes a CSV as a table: infers column types, recreates the table, then inserts the rows -
    /// re-inferred from the committed file on every run, so it cannot drift from it.
    ///
    /// # Errors
    ///
    /// [`PostgresError::FixtureRead`], [`PostgresError::InvalidColumnName`], or
    /// [`PostgresError::Fixture`] where the server refused the load.
    #[cfg(feature = "fixtures")]
    pub fn load_csv(&self, table: &sutura_domain::model::TableName, path: &std::path::Path) -> Result<(), PostgresError> {
        let schema =
            crate::importer::infer_schema(&read_fixture(path)?).map_err(|cause| PostgresError::InvalidColumnName { cause })?;
        self.loaded(table.as_str(), &path.display().to_string(), &schema.load_statement(table))
    }

    /// Exposes a conformance fixture with the same exact types as the other adapter bindings.
    ///
    /// # Errors
    ///
    /// [`PostgresError::FixtureRead`], [`PostgresError::FixtureSchema`], or
    /// [`PostgresError::Fixture`] where the server refused the load.
    #[cfg(feature = "fixtures")]
    pub fn load_fixture_csv(&self, table: &sutura_domain::model::TableName, path: &std::path::Path) -> Result<(), PostgresError> {
        let schema = crate::importer::infer_fixture_schema(&read_fixture(path)?)
            .map_err(|cause| PostgresError::FixtureSchema { cause })?;
        self.loaded(table.as_str(), &path.display().to_string(), &schema.load_statement(table))
    }

    /// Runs fixture statements in this adapter's private schema: what a CSV cannot declare, such as a
    /// column collation.
    ///
    /// # Errors
    ///
    /// [`PostgresError::Fixture`] where the server refused them, and the driver's load or connect.
    #[cfg(feature = "fixtures")]
    pub fn load_statements(&self, table: &sutura_domain::model::TableName, statements: &str) -> Result<(), PostgresError> {
        self.loaded(table.as_str(), "<inline statements>", statements)
    }

    #[cfg(feature = "fixtures")]
    fn loaded(&self, table: &str, path: &str, statement: &str) -> Result<(), PostgresError> {
        let fixture = |cause| PostgresError::Fixture {
            table: String::from(table),
            path: String::from(path),
            cause,
        };
        let mut connection = self.connection().map_err(fixture)?;
        session::load(&mut connection, statement).map_err(fixture)
    }
}

/// A plain second connection to the fixture tier, for what no port method may do.
///
/// It creates a view, or holds a lock inside a transaction it leaves open until it is dropped. It
/// runs whatever it is handed, through the simple protocol - which is why it exists only under the
/// `fixtures` feature.
#[cfg(feature = "fixtures")]
pub struct FixtureAdmin(ManagedConnection);

#[cfg(feature = "fixtures")]
impl FixtureAdmin {
    /// One connection over `conninfo`.
    ///
    /// # Errors
    ///
    /// The driver's load or connect.
    pub fn open(driver: &PostgresDriver, conninfo: &Conninfo) -> Result<Self, AdbcError> {
        driver.connect(conninfo).map(Self)
    }

    /// Runs `sql`, every statement in it, on this connection.
    ///
    /// # Errors
    ///
    /// [`AdbcError::Adbc`] where the server refused it.
    pub fn run(&mut self, sql: &str) -> Result<(), AdbcError> {
        session::load(&mut self.0, sql)
    }
}

/// A fixture file's text.
#[cfg(feature = "fixtures")]
fn read_fixture(path: &std::path::Path) -> Result<String, PostgresError> {
    std::fs::read_to_string(path).map_err(|cause| PostgresError::FixtureRead {
        path: path.display().to_string(),
        cause,
    })
}

impl From<AdbcError> for PostgresError {
    /// The deadline spent locally is one variant wherever it is noticed, and the server's
    /// `division by zero` keeps its own; every other failure is carried whole.
    fn from(cause: AdbcError) -> Self {
        match cause {
            AdbcError::DeadlineSpent => Self::DeadlineSpent,
            cause if session::division_by_zero(&cause) => Self::DivisionByZero { cause },
            cause => Self::Adbc { cause },
        }
    }
}

/// The plan, or a federated leg of one, as one Postgres statement.
fn render(executable: Executable<'_>) -> Result<GeneratedQuery, PostgresError> {
    match executable {
        Executable::Query(plan) => generate(plan, Dialect::Postgres),
        Executable::Leg(leg) => generate_leg(leg, Dialect::Postgres),
        Executable::Stacked(plan) => generate_stacked(plan, Dialect::Postgres),
    }
    .map_err(|cause| PostgresError::Render { cause })
}

/// A raw statement's rows, `NUMERIC` read exactly and cut to one past the cap, which the stream
/// already stopped near.
fn raw_rows(batches: &ResultBatches) -> Result<RawRows, PostgresError> {
    Ok(cap_raw_rows(numeric::rows(batches)?))
}

fn planned_raw_rows(batches: ResultBatches, exact_numeric: &[usize], budget: ResultBudget) -> Result<RawRows, PostgresError> {
    let batches = uuid::batches(batches, budget)?;
    Ok(cap_raw_rows(numeric::planned_rows(&batches, exact_numeric)?))
}

fn cap_raw_rows(rows: RowSet) -> RawRows {
    let (columns, mut rows) = rows.into_parts();
    rows.truncate(session::RAW_ROWS);
    RawRows::of(columns, rows)
}

impl Warehouse for AdbcPostgres {
    type Error = PostgresError;

    /// One connection string under the deployment's declared identity, so nowhere for a subject's
    /// own credential to arrive - the static-credential half. A source configured
    /// `impersonation-at-source` on this adapter does not start.
    const IMPERSONATION: ImpersonationCapability = ImpersonationCapability::NoPlaceForASubject;

    /// The one adapter this build links that may accept a raw statement at all - `docs/adr/0013`'s
    /// showcase source. The statement is handed to the server unexamined; Postgres's own parser and
    /// its own `GRANT`/`REVOKE` model are what authorize or refuse it, inside `READ ONLY`.
    const ACCEPTS_RAW_STATEMENTS: bool = true;

    /// A [`LegPlan`](sutura_domain::plan::LegPlan) renders through `generate_leg` at
    /// [`Dialect::Postgres`] and runs as any other statement; `tests/conformance.rs` binds the packs
    /// `executes_legs`. Identity is unchanged - two Postgres legs are both `shared-service-user`.
    const EXECUTES_LEGS: bool = true;

    fn source(&self) -> &SourceName {
        &self.source
    }

    fn posture(&self) -> &SourcePosture {
        &self.posture
    }

    fn unbounded_number(&self) -> Option<sutura_domain::warehouse::schema::UnboundedNumber> {
        self.unbounded_number
    }

    /// Parsed and described by the server inside the deadline, never run - `session::described`.
    ///
    /// `estimated_bytes` is `None`: Postgres plans in rows and a cost unit, not bytes, and folding
    /// that into a byte-denominated budget would need a conversion this adapter does not attempt
    /// (`docs/adr/0030`).
    fn dry_run(&self, executable: Executable<'_>, presented: &Presented, deadline: Deadline) -> Result<PreFlight, Self::Error> {
        crate::deliverable(&self.source, &self.posture, presented)?;
        let query = render(executable)?;
        refuse_if_spent(deadline)?;
        let ceiling = self.statement_timeout_ceiling_ms;
        self.connected(|connection| session::described(connection, query.sql(), ceiling, deadline))?;
        Ok(PreFlight::Accepted { estimated_bytes: None })
    }

    fn execute(
        &self,
        executable: Executable<'_>,
        presented: &Presented,
        deadline: Deadline,
    ) -> Result<ResultBatches, Self::Error> {
        crate::deliverable(&self.source, &self.posture, presented)?;
        let query = render(executable)?;
        refuse_if_spent(deadline)?;
        let bound = parameter_batch(query.params()).map_err(AdbcError::Parameters)?;
        let ceiling = self.statement_timeout_ceiling_ms;
        let batches =
            self.connected(|connection| session::answer(connection, query.sql(), bound, ceiling, self.result_budget, deadline))?;
        numeric::batches(batches, self.result_budget).map(|rows| {
            rows.with_execution(sutura_domain::warehouse::execution::Execution::sql(
                self.source.clone(),
                TypeDialect::Postgres,
                query.sql().to_owned(),
                query.params(),
            ))
        })
    }

    fn verify_anchor(&self, plan: AnchorPlan<'_>) -> Result<AnchorRows, Self::Error> {
        let query = generate(plan.plan(), Dialect::Postgres).map_err(|cause| PostgresError::Render { cause })?;
        self.boot(&query).map(AnchorRows::of)
    }

    fn declared_key(&self, key: DeclaredKey<'_>) -> Result<KeyUniqueness, Self::Error> {
        let query = generate_key_probe(&key, Dialect::Postgres).map_err(|cause| PostgresError::Render { cause })?;
        KeyUniqueness::read(&self.boot(&query)?).map_err(|cause| PostgresError::KeyCounts { cause })
    }

    fn type_dialect(&self) -> Option<TypeDialect> {
        Some(TypeDialect::Postgres)
    }

    fn execute_raw(&self, statement: &RawStatement, presented: &Presented, deadline: Deadline) -> RawExecution<Self::Error> {
        Some(self.raw(statement, presented, deadline))
    }

    fn execute_planned_statement(
        &self,
        statement: &RawStatement,
        _tables: &BTreeSet<sutura_domain::model::QualifiedTable>,
        presented: &Presented,
        deadline: Deadline,
    ) -> RawExecution<Self::Error> {
        Some((|| {
            crate::deliverable(&self.source, &self.posture, presented)?;
            refuse_if_spent(deadline)?;
            let ceiling = self.statement_timeout_ceiling_ms;
            let batches =
                self.connected(|connection| session::raw(connection, statement.as_str(), ceiling, self.result_budget, deadline))?;
            let exact = if self.unbounded_number.is_some() {
                statement.exact_numeric()
            } else {
                &[]
            };
            planned_raw_rows(batches, exact, self.result_budget)
        })())
    }

    fn source_refused(&self, error: &Self::Error) -> bool {
        matches!(*error, PostgresError::Adbc { ref cause } if session::source_refused(cause))
    }

    fn deadline_exceeded(&self, error: &Self::Error) -> bool {
        match *error {
            PostgresError::DeadlineSpent => true,
            PostgresError::Adbc { ref cause } => session::deadline_exceeded(cause),
            _ => false,
        }
    }

    /// `true` for a stream refused at this transport's row ceiling or byte budget, which a federation
    /// leg without a `LIMIT` reaches on a large source: the port's default `false` answered it as a
    /// retryable `503` that returns the same stream. A stream refused for its shape stays `false`.
    ///
    /// The limit: both ceilings are read as the stream arrives, so a result refused here was never
    /// measured whole - the caller learns it did not fit, not by how much.
    fn result_did_not_fit(&self, error: &Self::Error) -> bool {
        self.result_limit(error).is_some()
    }

    fn result_limit(&self, error: &Self::Error) -> Option<sutura_domain::warehouse::ResultLimit> {
        error.result_limit()
    }
}

impl PostgresError {
    /// Whether this is a stream refused at this transport's row ceiling or byte budget - what
    /// [`Warehouse::result_did_not_fit`] answers, readable without an adapter by a reading worker,
    /// whose granted partition is read under the same bound.
    #[must_use]
    pub const fn did_not_fit(&self) -> bool {
        self.result_limit().is_some()
    }

    /// The known source-stream limit, without mistaking the rejected threshold for total size.
    #[must_use]
    pub const fn result_limit(&self) -> Option<sutura_domain::warehouse::ResultLimit> {
        if let Self::Adbc { ref cause } = *self {
            session::result_limit(cause)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod budget_tests;
#[cfg(test)]
mod tests;
