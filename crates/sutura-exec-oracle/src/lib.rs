#![forbid(unsafe_code)]
//! A [`Warehouse`] adapter over Oracle Database. `github.com/telekom/sutura#127` PR 2, over PR 1's
//! `Dialect::Oracle` rendering.
//!
//! **Two postures.** A `shared-service-user` source answers every question on one connection under
//! the deployment's declared user. An `impersonation-at-source` source opens a session of its own
//! for each question, with the asker's own verified token ([`TokenSessions`]), for the database to
//! authenticate the asker and run the statement as the user it maps that token to. The boot
//! connection under the declared user stays, for the boot path's own probes only
//! ([`Warehouse::verify_anchor`], [`Warehouse::declared_key`]); a question never runs on it.
//!
//! **Only the first posture is supported for now.** No run has shown a database honouring the
//! token: `crates/sutura-exec-oracle/tests/dial.rs` records it at a fake listener, and no venue
//! provisions an Oracle that accepts one (`docs/where-identity-is-proven.md`). The settings still
//! accept the second.
//!
//! **Synchronous.** `oracledb::Connection`'s own
//! methods (`execute`, `query`, `set_call_timeout`) are plain blocking `fn`s over a
//! `std::net::TcpStream` - measured by reading `oracle/rust-oracledb`'s own source, not assumed -
//! so this adapter owns no `tokio` runtime and calls the driver directly. `oracledb` is
//! `#![forbid(unsafe_code)]` with no `build.rs` and no `links` key: nothing here can `dlopen` an
//! Instant Client the way an ODPI-C wrapper would, which was `#127`'s original blocker.
//!
//! SQL renders through `sutura-sql` (`Dialect::Oracle`); nothing here is compiled or translated.
//!
//! ## The one caveat this crate exists to hold, per the spike behind `#127`
//!
//! `Connection::set_call_timeout` applies an idle timeout to socket reads and writes. It is not a
//! total-call budget, and there is no cancellation API - a slow statement that keeps the socket
//! busy is not stopped by it. Worse, [`sutura_domain::warehouse::deadline::Deadline::remaining_at`]
//! returns `None` when the deadline is EXPIRED, and `set_call_timeout(None)` means *wait forever* -
//! so naively forwarding `deadline.remaining_at(now)` into `set_call_timeout` turns an expired
//! deadline into an unbounded wait, the opposite of a refusal. [`refuse_if_spent`] is the guard:
//! every call site asks it FIRST and never calls the driver, let alone `set_call_timeout`, once it
//! answers `None`. This module's own `#[cfg(test)]` cell,
//! `an_expired_deadline_refuses_before_reaching_the_connection`, is the refusal;
//! `a_live_deadline_answers_the_remaining_duration` is its predicate half.
//!
//! ## Limits
//!
//! - **TLS verifies against the declared anchors only.** [`Channel::Verified`] hands the driver
//!   PEM certificates that REPLACE its bundled public certificate authorities, so a server is
//!   admitted only under a certificate those anchors issue. The driver still builds its own
//!   `rustls::ClientConfig`, so ADR 0010's host store (`transport_anchors: system`) and a client
//!   certificate (`mutual`) have nothing here to reach, and `sutura-config` refuses both on a
//!   `kind: oracle` source.
//! - **A listener's redirect is refused before authentication**, as
//!   [`OracleError::RedirectRefused`]: the driver is told not to follow one, so the connection
//!   stays on the address the source declared. A clustered listener that redirects every client is
//!   therefore refused too; declare the address that answers.
//! - **One [`parking_lot::Mutex`] serializes the boot and token-session paths.** The driver's
//!   `&self` methods do not prove overlapping calls on one session work; none are measured here.
//!   Raw calls own separate sessions and do not take that lock: their cleanup cannot block the
//!   certified session, but this adapter does not cap the number of concurrent raw sessions.
//! - **The session lifecycle, and the bound on sessions.** A question at an impersonating source
//!   opens its session under that lock, runs on it, and closes it before the lock is released, so a
//!   source holds at most one asker's session at a time beside its boot connection, and no session
//!   outlives the question or serves a second asker. The dial bound covers each session's TCP
//!   connect; the handshake and the close after it are not bounded, so a database that stops
//!   answering there holds the source.
//! - **The token is copied once, into the driver's configuration**, as an ordinary `String` the
//!   driver keeps masked; nothing here zeroes that copy.

use arrow_schema::SchemaRef;
use parking_lot::Mutex;
use sutura_domain::identity::{Presented, PresentedDisagreesWithPosture, Secret};
use sutura_domain::plan::{Executable, LegPlan};
use sutura_domain::warehouse::arrow::of_row_set;
use sutura_domain::warehouse::cardinality::{CountsNotRead, DeclaredKey, KeyUniqueness};
use sutura_domain::warehouse::deadline::Deadline;
use sutura_domain::warehouse::schema::TypeDialect;
use sutura_domain::warehouse::{AnchorRows, MalformedRowSet, ParamValue, ResultBatches, RowSet, Warehouse};
use sutura_sql::generate::{generate, generate_key_probe, generate_leg, generate_stacked};
use sutura_sql::{Dialect, GenerateError, GeneratedQuery};

#[cfg(feature = "fixtures")]
use crate::fixture::FixtureError;
use crate::parameters::OracleParam;

mod batches;
mod datetime;
mod parameters;
mod raw;
/// A lookup leg read in partitions, each at one snapshot - `github.com/telekom/sutura#828`.
mod split;

pub use split::{InvalidDescriptor, MOST_PARTITION_ROWS, PartitionDescriptor, Planned, SplitLeg};

/// The fixture tier's credential - a value that cannot exist unconfigured.
///
/// Behind the default-off `fixtures` feature - see that module's own header for why.
#[cfg(feature = "fixtures")]
pub mod fixture;

/// Why this data system could not answer.
#[derive(Debug, thiserror::Error)]
pub enum OracleError {
    /// The declared trust anchors are not PEM certificates the driver can verify a server against.
    #[error("the declared trust anchors are not usable certificates")]
    TrustAnchors {
        #[source]
        cause: DriverError,
    },
    #[error("could not connect to Oracle")]
    Connect {
        #[source]
        cause: DriverError,
    },
    /// The listener answered with a redirect. Every redirect is refused before authentication: the
    /// address it names is one no source declared, so no declared transport governs it.
    #[error("the listener redirected the connection to an address this source does not declare")]
    RedirectRefused {
        #[source]
        cause: DriverError,
    },
    #[error("the statement failed while running")]
    Execute {
        #[source]
        cause: DriverError,
    },
    /// The server refused a statement as `ORA-01476: divisor is equal to zero`. The generated
    /// ratio divides a `BINARY_DOUBLE`, which Oracle documents as not raising it, so no ratio this
    /// generator emits is expected to reach this variant.
    #[error("the statement was refused by the server as a division by zero")]
    DivisionByZero {
        #[source]
        cause: DriverError,
    },
    /// A column came back as a type this adapter does not map. An error, not a stringified value.
    #[error("column {column} came back as {oracle_type}, which this adapter does not map")]
    UnsupportedType { column: String, oracle_type: &'static str },
    /// A value this adapter asked the driver to decode did not decode.
    #[error("column {column} could not be read as the type this adapter expected for it")]
    ValueDecode {
        column: String,
        #[source]
        cause: DriverError,
    },
    /// The driver refused to encode a bound parameter, so the statement was never sent.
    #[error("a bound date could not be encoded for Oracle")]
    BindRefused {
        #[source]
        cause: DriverError,
    },
    /// A `BINARY_DOUBLE` column came back as a value that is not a number.
    #[error("column {column} came back as a value that is not a finite number")]
    NotFinite {
        column: String,
        #[source]
        cause: sutura_domain::warehouse::NotFinite,
    },
    #[error("the result set was not rectangular")]
    Shape {
        #[source]
        cause: MalformedRowSet,
    },
    /// The collected result would cost more than this adapter's materialisation budget to hold.
    #[error("a result would cost more than the {most_bytes}-byte materialisation budget to hold")]
    OverBudget { most_bytes: usize },
    /// A partition's fetched and decoded rows exceed the limit, before its final typed output.
    #[error("a partition returned more than the {most_rows}-row limit")]
    PartitionTooManyRows { most_rows: usize },
    /// The driver's batches did not match the schema it announced - a driver defect.
    #[error("the driver's answer did not match the schema it announced")]
    Unannounced {
        #[source]
        cause: sutura_domain::warehouse::UnannouncedBatch,
    },
    /// A column of the driver's batches did not read as its own schema's type - a driver defect.
    #[error("the driver's answer did not read as its own schema")]
    Unreadable {
        #[source]
        cause: sutura_domain::warehouse::UnreadableCell,
    },
    /// A batch could not be rebuilt with its dates read as days - a defect in this adapter.
    #[error("a result batch could not be rebuilt with its dates read as days")]
    Batch {
        #[source]
        cause: arrow_schema::ArrowError,
    },
    /// A key probe's result was not the pair of counts its statement projects.
    ///
    /// A defect in the rendering or in this adapter's value mapping, never anything about the data:
    /// the probe projects two aggregates over no group, so one row of two integers is the only
    /// shape it can have. It travels as an `Err` from the port, which the boot path reads as *this
    /// declaration went unchecked* rather than as a violated one.
    #[error("the key probe did not come back as two counts")]
    KeyCounts {
        #[source]
        cause: CountsNotRead,
    },
    #[error("the plan could not be rendered for Oracle")]
    Render {
        #[source]
        cause: GenerateError,
    },
    /// The credential broker handed this adapter a leg it cannot open a session for.
    #[error(
        "source `{at}` was handed {presented}, and this adapter opens a session only with the \
         asker's own token at an impersonating source, and names no principal to become. This is a \
         wiring defect between the credential broker and the source declaration"
    )]
    Undeliverable { at: String, presented: &'static str },
    #[error("the credential broker presented a leg that disagrees with how this source is declared")]
    PresentedDisagreesWithPosture {
        #[source]
        cause: PresentedDisagreesWithPosture,
    },
    /// The deadline was already spent before this call ever reached the driver - see
    /// [`refuse_if_spent`] for why this is checked rather than forwarded.
    #[error("the deadline was already spent before the call reached the connection")]
    DeadlineSpent,
    #[error("this source accepts one SELECT or WITH query without statement delimiters")]
    RawNotQuery,
    /// [`Connection::set_call_timeout`](oracledb::Connection::set_call_timeout) itself refused the value.
    #[error("the call timeout could not be set on the connection")]
    CallTimeout {
        #[source]
        cause: DriverError,
    },
    /// The driver's packet trace is switched on - see [`sutura_oracle_connect::oracle_trace::refuse`].
    #[error(transparent)]
    PacketTraceOn(#[from] sutura_oracle_connect::oracle_trace::PacketTraceOn),
    /// A partition was asked of a source whose flashback split was not declared and probed.
    #[error("source `{at}` reads no partition: it did not declare `split: flashback`")]
    FlashbackNotDeclared { at: String },
    /// A flashback split was declared on a source that opens each caller's own session.
    #[error("source `{at}` reads as each caller, and a partition is read as the shared service user")]
    FlashbackAtImpersonatingSource { at: String },
    /// The service user holds the system privilege, where each table it reads is granted alone.
    #[error(
        "the service user holds `FLASHBACK ANY TABLE`; revoke it and grant `FLASHBACK` on each table \
         this source reads instead"
    )]
    FlashbackAnyTable,
    /// The service user holds a system privilege that grants it privileges or roles.
    #[error(
        "the service user holds `{privilege}`; revoke it, and grant the service user only the \
         per-table `FLASHBACK` it needs"
    )]
    FlashbackPrivilegeHeld { privilege: &'static str },
    /// A role granted to the service user is not enabled when it signs in.
    #[error(
        "a role granted to the service user is not enabled when it signs in; grant the service user \
         only the per-table `FLASHBACK` it needs, and no role it does not enable at sign-in"
    )]
    FlashbackRoleNotEnabled,
    /// The service user could not read `table` at a snapshot.
    #[error("the service user could not read {table} at a snapshot; grant it `FLASHBACK` and `READ` on that table")]
    FlashbackRefused {
        table: String,
        #[source]
        cause: Box<Self>,
    },
    /// The database answered something other than one positive system change number, or than the
    /// one-row answer a dictionary probe projects - a defect in this adapter, never anything about
    /// the data.
    #[error("the database's answer to `{asked}` was not the one row of numbers it projects")]
    Unanswered { asked: &'static str },
    /// The bytes are not a partition descriptor this build reads.
    #[error("the partition descriptor is not usable")]
    MalformedDescriptor {
        #[source]
        cause: InvalidDescriptor,
    },
    /// A partition could not be rendered at its snapshot.
    #[error("the partition could not be rendered for Oracle")]
    PartitionRender {
        #[source]
        cause: sutura_sql::AsOfRefused,
    },
    /// The database can no longer read the partition's snapshot: `ORA-01555` (snapshot too old),
    /// `ORA-08181` (not a valid system change number) or `ORA-01466` (the table's definition changed).
    ///
    /// Only the top error of the server's stack is read: one of these codes nested under another
    /// stays [`Self::Execute`], refused but not as this variant.
    #[error("the partition's snapshot can no longer be read")]
    SnapshotGone {
        #[source]
        cause: DriverError,
    },
    /// The partition's snapshot was taken longer ago than the reading request's budget.
    #[error("the partition's snapshot is older than the {most_seconds}-second request budget")]
    SnapshotStale { most_seconds: u64 },
    /// A partition's cell is not of the type its column's declaration fixes, so the partition cannot
    /// answer the schema its split was described with.
    #[error("a partition's column `{column}` holds a value its declared type does not")]
    NotOfItsColumnType { column: String },
}

/// An Oracle connection, behind the [`Warehouse`] port.
pub struct OracleWarehouse {
    unbounded_number: Option<sutura_domain::warehouse::schema::UnboundedNumber>,
    routing: Routing,
    /// The materialisation budget this adapter bounds every collected result with, derived by the
    /// composition root from the same working-set ceiling that sizes the in-process engine. There
    /// is no unset state: every constructor requires one, so a call site with no budget does not
    /// compile.
    result_budget: sutura_domain::warehouse::ResultBudget,
    /// The boot connection, under the declared user. A question runs on it only at a shared source.
    connection: oracledb::Connection,
    /// The shared identity's config; raw calls open and discard their own session.
    raw_config: Option<oracledb::Config>,
    /// Serializes the boot and token-session paths - see the module header for why.
    execution_lock: Mutex<()>,
    /// Whether this source's lookup legs split by flashback query: set only by
    /// [`Self::with_flashback`], after its probe passed.
    flashback: bool,
}

/// The source, how it was declared, and where each question's own session is opened - for an
/// `impersonation-at-source` source alone.
struct Routing {
    source: sutura_domain::model::SourceName,
    posture: sutura_domain::source::SourcePosture,
    per_caller: Option<TokenSessions>,
}

impl Routing {
    /// Picks the session a leg can be answered on, then checks the presented leg against how this
    /// source was DECLARED - `docs/adr/0008` part 4's two questions, the same split
    /// `sutura_exec_postgres::deliverable` draws.
    fn deliverable<'leg>(&'leg self, presented: &'leg Presented) -> Result<Session<'leg>, OracleError> {
        let session = session_for(&self.source, self.per_caller.as_ref(), presented)?;
        presented
            .agrees_with(&self.posture, &self.source)
            .map_err(|cause| OracleError::PresentedDisagreesWithPosture { cause })?;
        Ok(session)
    }
}

impl core::fmt::Debug for OracleWarehouse {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("OracleWarehouse")
            .field("source", &self.routing.source)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
use sutura_oracle_connect::ezconnect;
pub use sutura_oracle_connect::{Channel, DIAL_DEADLINE, Dial, oracle_trace};

/// The declared dial with no user or password: where each question's own session is opened, with
/// the asker's own token, at an `impersonation-at-source` source.
///
/// The driver refuses a token over anything but TLS, so a [`Channel::Plaintext`] dial opens no
/// session; the settings parse refuses that declaration before a dial exists.
#[derive(Clone)]
pub struct TokenSessions(oracledb::Config);

impl core::fmt::Debug for TokenSessions {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TokenSessions").finish_non_exhaustive()
    }
}

/// Which session a question runs on.
#[derive(Debug, Clone, Copy)]
enum Session<'leg> {
    /// The boot connection, under the declared user.
    Boot,
    /// A session of its own, opened with the asker's token.
    Caller {
        sessions: &'leg TokenSessions,
        token: &'leg Secret,
    },
}

/// Which session `presented` is answered on: the boot connection for a shared leg, or a session
/// of its own for the asker's own token - and only where the source opens one.
///
/// Whether the leg agrees with the source's declared posture is the next question, and
/// [`Presented::agrees_with`]'s: a shared leg at an impersonating source passes here and is refused
/// there.
fn session_for<'leg>(
    at: &sutura_domain::model::SourceName,
    per_caller: Option<&'leg TokenSessions>,
    presented: &'leg Presented,
) -> Result<Session<'leg>, OracleError> {
    match (presented, per_caller) {
        (&Presented::SharedServiceUser { .. }, _) => Ok(Session::Boot),
        (Presented::SubjectToken { material }, Some(sessions)) => Ok(Session::Caller {
            sessions,
            token: material,
        }),
        _ => Err(OracleError::Undeliverable {
            at: String::from(at.as_str()),
            presented: presented.as_str(),
        }),
    }
}

impl OracleWarehouse {
    /// Declares the catalog's representation; the driver always fetches NUMBER without a float conversion.
    #[must_use]
    pub const fn with_unbounded_number(mut self, policy: Option<sutura_domain::warehouse::schema::UnboundedNumber>) -> Self {
        self.unbounded_number = policy;
        self
    }

    /// Opens one connection to the listener `dial` names, under the declared user.
    ///
    /// A redirect from the listener is refused before authentication as
    /// [`OracleError::RedirectRefused`], so the connection stays on the declared address. For an
    /// `impersonation-at-source` `posture` the same dial, with no user or password, is kept to open
    /// each question's own session.
    pub fn connect(
        source: sutura_domain::model::SourceName,
        posture: sutura_domain::source::SourcePosture,
        dial: Dial<'_>,
        user: &str,
        password: &str,
        result_budget: sutura_domain::warehouse::ResultBudget,
    ) -> Result<Self, OracleError> {
        let dialled = TokenSessions::new(dial)?;
        let config = dialled.0.clone().set_credentials(user, password);
        #[expect(clippy::disallowed_methods, reason = "`TokenSessions::new` asked the packet-trace refusal")]
        let connection = oracledb::connect(config.clone()).map_err(connect_err)?;
        datetime::pin_utc(&connection, None)?;
        let raw_config = matches!(posture, sutura_domain::source::SourcePosture::SharedServiceUser { .. }).then_some(config);
        let per_caller = matches!(posture, sutura_domain::source::SourcePosture::ImpersonationAtSource).then_some(dialled);
        Ok(Self {
            unbounded_number: None,
            routing: Routing {
                source,
                posture,
                per_caller,
            },
            result_budget,
            connection,
            raw_config,
            execution_lock: Mutex::new(()),
            flashback: false,
        })
    }

    /// A connection config's host/port/credential for the fixture tier - the counterpart of
    /// `sutura_exec_postgres::adbc::Conninfo` - over the credential's channel: verified TLS by
    /// default, native encryption only for an explicitly native fixture. `service_name` is fixed at
    /// `FREEPDB1`, the community image's own pluggable database, which is not a secret the tier
    /// publishes - it is the image's name for itself.
    #[cfg(feature = "fixtures")]
    #[expect(
        clippy::disallowed_methods,
        reason = "the credential's destination is a connection handshake, which is the one place the \
                  value itself is the payload"
    )]
    pub fn connect_fixture(
        source: sutura_domain::model::SourceName,
        posture: sutura_domain::source::SourcePosture,
        host: &str,
        port: u16,
        credential: &fixture::FixtureCredential,
        result_budget: sutura_domain::warehouse::ResultBudget,
    ) -> Result<Self, OracleError> {
        Self::connect(
            source,
            posture,
            Dial::new(host, port, fixture::SERVICE_NAME, credential.channel()),
            credential.user(),
            credential.password().expose_secret(),
            result_budget,
        )
    }

    /// A real CLOB/NCLOB past the first SQL window, beside ordinary text and an exact NUMBER.
    /// Fixed fixture rows keep the policy-expression venue independent of the CSV type inference.
    #[cfg(feature = "fixtures")]
    pub fn load_text_policy_fixture(&self) -> Result<(), FixtureError> {
        let guard = fixture::snapshot::lock(self);
        fixture::bound_load(&self.connection, "the text-policy fixture")?;
        for sql in [
            r#"DROP TABLE IF EXISTS "policy_text" PURGE"#,
            r#"CREATE TABLE "policy_text" ("id" NUMBER(19,0), "label" VARCHAR2(4000), "script" CLOB, "national" NCLOB, "native_number" NUMBER)"#,
            r#"INSERT INTO "policy_text" VALUES (1, RPAD('public', 300, 'x'), TO_CLOB(RPAD('x', 4000, 'x')) || TO_CLOB(' secret END tail'), TO_NCLOB(RPAD('x', 4000, 'x')) || TO_NCLOB(' secret END tail'), 123456789012345678901234567890)"#,
            r#"INSERT INTO "policy_text" VALUES (2, 'short', TO_CLOB('secret END'), TO_NCLOB('secret END'), 2)"#,
        ] {
            self.connection.execute(sql, &[]).map_err(|cause| FixtureError::Statement {
                subject: String::from("creating the text-policy fixture"),
                cause: DriverError::from(cause),
            })?;
        }
        self.connection.commit().map_err(|cause| FixtureError::Statement {
            subject: String::from("committing the text-policy fixture"),
            cause: DriverError::from(cause),
        })?;
        // ponytail: use the CSV fixture's DDL settling delay before the read-only probe.
        std::thread::sleep(std::time::Duration::from_secs(8));
        fixture::snapshot::await_read_only(&guard, "policy_text")
    }

    /// This adapter, its lookup legs split by flashback query (`split: flashback`), once its boot
    /// probe passed over `tables`. The probe reads the privileges granted to the service user when it
    /// runs: directly, through `PUBLIC`, and through roles granted to the service user. It passes
    /// where none of them is `FLASHBACK ANY TABLE`, `GRANT ANY PRIVILEGE` or `GRANT ANY ROLE`, every
    /// role granted to the service user is enabled when it signs in, the database answers a
    /// snapshot, and each of `tables` reads at it.
    ///
    /// That Oracle refuses that zero-row read without a `FLASHBACK` grant on the table is read from
    /// its documentation, not measured here; the Oracle tier's probe cell measures it.
    ///
    /// No deadline: the boot path has no caller's budget to spend, as [`Warehouse::verify_anchor`]
    /// has none.
    ///
    /// # Errors
    ///
    /// [`OracleError::FlashbackAtImpersonatingSource`], [`OracleError::FlashbackAnyTable`],
    /// [`OracleError::FlashbackPrivilegeHeld`], [`OracleError::FlashbackRoleNotEnabled`], and
    /// [`OracleError::FlashbackRefused`] naming the
    /// first table that does not read at a snapshot; a probe the database fails otherwise is its own
    /// error.
    pub fn with_flashback(
        self,
        tables: &std::collections::BTreeSet<sutura_domain::model::QualifiedTable>,
    ) -> Result<Self, OracleError> {
        split::with_flashback(self, tables)
    }

    /// `leg` read whole, split into buckets at one snapshot, or refused -
    /// [`sutura_domain::plan::decide`] over the dictionary's estimate of its root, against
    /// `above_bytes`, `per_stream_bound` rows a stream and at most `ready_workers` partitions.
    ///
    /// # Errors
    ///
    /// What [`Warehouse::execute`] refuses before it sends a statement, a spent deadline, and the
    /// dictionary's or the database's failure.
    pub fn split_by_estimate(
        &self,
        leg: &sutura_domain::plan::LegPlan,
        presented: &Presented,
        deadline: Deadline,
        above_bytes: core::num::NonZeroU64,
        per_stream_bound: core::num::NonZeroUsize,
        ready_workers: core::num::NonZeroUsize,
    ) -> Result<Planned, OracleError> {
        split::split_by_estimate(self, leg, presented, deadline, above_bytes, per_stream_bound, ready_workers)
    }

    /// The columns every partition of `split` answers, off the database's declaration of its first
    /// partition, or `None` where a column's cells decide its type (`split::columns`).
    ///
    /// # Errors
    ///
    /// What [`Self::read_partition`] refuses before it reads a row.
    pub fn describe_split(&self, leg: &LegPlan, split: &SplitLeg, deadline: Deadline) -> Result<Option<SchemaRef>, OracleError> {
        split::describe(self, leg, split, deadline)
    }

    /// The rows of the partition `descriptor` names of `leg`, at its snapshot as the service user,
    /// once the database answered that the snapshot is no older than `deadline`'s budget. Takes no
    /// presented identity and does not authenticate the descriptor: the task grant does both.
    /// Collects at most [`MOST_PARTITION_ROWS`] plus one, refusing the extra row after fetch and
    /// decode, before the final typed output. A fetched batch can be larger; this is no prefetch
    /// or process-memory bound.
    ///
    /// # Errors
    ///
    /// [`OracleError::FlashbackNotDeclared`], [`OracleError::MalformedDescriptor`] and
    /// [`OracleError::PartitionRender`] before any round trip; then [`OracleError::SnapshotStale`],
    /// [`OracleError::SnapshotGone`], [`OracleError::PartitionTooManyRows`],
    /// [`OracleError::OverBudget`], [`OracleError::NotOfItsColumnType`], a spent deadline, and the
    /// database's failure.
    pub fn read_partition(&self, leg: &LegPlan, descriptor: &[u8], deadline: Deadline) -> Result<ResultBatches, OracleError> {
        split::read_partition(self, leg, descriptor, deadline)
    }

    /// Loads a fixture CSV as the table `table`, in the schema this warehouse's user owns, replacing
    /// a table of the same name. Columns are typed as `fixture::importer`'s header declares; an
    /// empty cell is `NULL`.
    #[cfg(feature = "fixtures")]
    pub fn load_csv(&self, table: &sutura_domain::model::TableName, path: &std::path::Path) -> Result<(), fixture::FixtureError> {
        fixture::importer::load(self, table, path)
    }

    fn render(executable: Executable<'_>) -> Result<GeneratedQuery, OracleError> {
        match executable {
            Executable::Query(plan) => generate(plan, Dialect::Oracle).map_err(|cause| OracleError::Render { cause }),
            Executable::Leg(leg) => generate_leg(leg, Dialect::Oracle).map_err(|cause| OracleError::Render { cause }),
            Executable::Stacked(plan) => generate_stacked(plan, Dialect::Oracle).map_err(|cause| OracleError::Render { cause }),
        }
    }

    /// One round trip on `session`: set the connection's call timeout to what `deadline` has left
    /// (never forwarding an expired one - see [`refuse_if_spent`]) before the statement and before
    /// each further round trip, run the statement, and read its batches through [`batches`]. An
    /// asker's session is opened first and closed on return, both under the lock.
    fn run_with_deadline(
        &self,
        session: Session<'_>,
        statement: (&str, &[ParamValue]),
        deadline: Deadline,
        most_rows: Option<usize>,
    ) -> Result<RowSet, OracleError> {
        self.run_declared(session, statement, deadline, most_rows)
            .map(|(rows, _)| rows)
    }

    /// [`Self::run_with_deadline`], with the schema the database declares the answer's columns
    /// fixed as, where it declares one (`split::columns`).
    fn run_declared(
        &self,
        session: Session<'_>,
        (sql, params): (&str, &[ParamValue]),
        deadline: Deadline,
        most_rows: Option<usize>,
    ) -> Result<batches::Declared, OracleError> {
        let _guard = self.execution_lock.lock();
        refuse_if_spent(deadline)?;
        let opened;
        let connection = match session {
            Session::Boot => &self.connection,
            Session::Caller { sessions, token } => {
                opened = sessions.open_before(token, Some(deadline))?;
                &opened
            }
        };
        let remaining = refuse_if_spent(deadline)?;
        connection
            .set_call_timeout(Some(remaining))
            .map_err(|cause| OracleError::CallTimeout { cause: cause.into() })?;
        let bound = parameters::bind(params)?;
        let refs: Vec<&dyn oracledb::ToDbValue> = bound.iter().map(OracleParam::as_dyn).collect();
        let stop = batches::Stop {
            budget: self.result_budget,
            most_rows,
        };
        batches::query_declared(connection, sql, &refs, stop, || {
            let remaining = refuse_if_spent(deadline)?;
            connection
                .set_call_timeout(Some(remaining))
                .map_err(|cause| OracleError::CallTimeout { cause: cause.into() })
        })
    }

    /// The boot path's own runner - no deadline, called only from [`Warehouse::verify_anchor`],
    /// [`Warehouse::declared_key`] and [`Self::with_flashback`], which have no caller's budget to
    /// spend (`docs/adr/0008` part 1).
    fn run(&self, (sql, params): (&str, &[ParamValue])) -> Result<RowSet, OracleError> {
        let _guard = self.execution_lock.lock();
        self.connection
            .set_call_timeout(None)
            .map_err(|cause| OracleError::CallTimeout { cause: cause.into() })?;
        let bound = parameters::bind(params)?;
        let refs: Vec<&dyn oracledb::ToDbValue> = bound.iter().map(OracleParam::as_dyn).collect();
        let stop = batches::Stop {
            budget: self.result_budget,
            most_rows: None,
        };
        batches::query(&self.connection, sql, &refs, stop, || Ok(()))
    }
}

/// The driver's typed error, wrapped for this adapter's classification methods.
///
/// The driver implements [`std::error::Error`]; this wrapper currently exposes no nested source.
#[derive(Debug)]
pub struct DriverError(oracledb::Error);

impl From<oracledb::Error> for DriverError {
    fn from(cause: oracledb::Error) -> Self {
        Self(cause)
    }
}

impl core::fmt::Display for DriverError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.0, f)
    }
}

impl std::error::Error for DriverError {}

impl DriverError {
    /// Whether the server refused with Oracle error number `code` (`1476` for `ORA-01476`, say).
    ///
    /// The driver's `DbError` carries the number the server sent as its own field, so this is a
    /// typed comparison rather than a substring match on the message. Limit: it is the TOP error
    /// of a stack - an `ORA-01476` the server nests under another code no longer matches, where
    /// the old substring match did. Not measured against a server.
    fn has_ora_code(&self, code: usize) -> bool {
        self.ora_code() == Some(code)
    }

    /// The Oracle error number the server refused with, where it refused - the TOP error of a
    /// stack, as [`Self::has_ora_code`] reads it.
    fn ora_code(&self) -> Option<usize> {
        match *self.0.kind() {
            oracledb::ErrorKind::DbError(ref db_error) => Some(db_error.code()),
            _ => None,
        }
    }

    /// Whether this is the driver's own `CallTimeoutExceeded` - a socket read or write idle timeout firing,
    /// which the module header's caveat distinguishes from a total budget.
    fn is_call_timeout(&self) -> bool {
        matches!(self.0.kind(), oracledb::ErrorKind::CallTimeoutExceeded)
    }
}

/// The error from opening the connection, with a refused redirect as its own variant.
fn connect_err(cause: oracledb::Error) -> OracleError {
    let cause = DriverError::from(cause);
    if matches!(cause.0.kind(), oracledb::ErrorKind::RedirectNotAllowed) {
        OracleError::RedirectRefused { cause }
    } else {
        OracleError::Connect { cause }
    }
}

/// The error from the RUN of a statement, with the one server refusal this adapter refuses to
/// re-render as a generic `Execute`: `ORA-01476: divisor is equal to zero`, the same split the
/// Postgres adapter's `DivisionByZero` draws for `22012`.
///
/// The generated ratio divides a `BINARY_DOUBLE`, whose documented IEEE behaviour is infinity or
/// NaN for a zero denominator rather than this error, so `zero_denominator: fails` is held by the
/// domain reader refusing the non-finite value (`UnreadableCell::NotFinite`), not by this mapping.
///
/// **Not measured against a live Oracle** - the module header's own limit; `1476` is Oracle's
/// documented error number for this condition, and the infinity/NaN behaviour is documented, not
/// observed.
pub(crate) fn execute_err_mapped(cause: oracledb::Error) -> OracleError {
    if let oracledb::ErrorKind::UnsupportedDbType(db_type) = *cause.kind() {
        return OracleError::UnsupportedType {
            column: String::from("<not named by the driver>"),
            oracle_type: db_type.name(),
        };
    }
    let cause = DriverError::from(cause);
    if cause.has_ora_code(1476) {
        OracleError::DivisionByZero { cause }
    } else {
        OracleError::Execute { cause }
    }
}

/// Refuses locally, no round trip, if `deadline` is already spent; otherwise answers what is left.
///
/// **This is the whole mechanism the module header's caveat is about.**
/// `deadline.remaining_at(now)` answers `None` exactly when the deadline is expired, and
/// `Connection::set_call_timeout(None)` means *wait forever* - so every call site asks this FIRST
/// and never reaches the driver once it answers `Err`. See this module's own
/// `an_expired_deadline_refuses_before_reaching_the_connection` test for the cell that fails if
/// this check is removed while [`Deadline::remaining_at`] is still read.
pub(crate) fn refuse_if_spent(deadline: Deadline) -> Result<std::time::Duration, OracleError> {
    deadline
        .remaining_at(std::time::Instant::now())
        .ok_or(OracleError::DeadlineSpent)
}

impl Warehouse for OracleWarehouse {
    type Error = OracleError;

    /// The built token-session path; raw SQL remains restricted to shared-service-user.
    const IMPERSONATION: sutura_domain::source::ImpersonationCapability =
        sutura_domain::source::ImpersonationCapability::PerSubjectCredential;

    /// Legs render at [`Dialect::Oracle`] and execute on the selected session.
    /// Live evidence belongs to `oracle-tier`'s two-fact differential, never `just validate`;
    /// the offline golden and this module's leg cell establish rendering only.
    const EXECUTES_LEGS: bool = true;

    const ACCEPTS_RAW_STATEMENTS: bool = true;

    fn accepts_raw_statements(&self) -> bool {
        self.raw_config.is_some()
    }

    fn execute_raw(
        &self,
        statement: &sutura_domain::raw::RawStatement,
        presented: &Presented,
        deadline: Deadline,
    ) -> sutura_domain::warehouse::RawExecution<Self::Error> {
        self.raw_config
            .as_ref()
            .map(|config| raw::run(self, config, statement, presented, deadline))
    }

    fn source(&self) -> &sutura_domain::model::SourceName {
        &self.routing.source
    }

    fn posture(&self) -> &sutura_domain::source::SourcePosture {
        &self.routing.posture
    }

    /// Certified preflight retains the trait's `NotAsked` default. The raw path's separate
    /// parse/describe is gated to driver-classified queries: the driver executes DDL on parse.
    fn execute(
        &self,
        executable: Executable<'_>,
        presented: &Presented,
        deadline: Deadline,
    ) -> Result<ResultBatches, Self::Error> {
        let session = self.routing.deliverable(presented)?;
        let query = Self::render(executable)?;
        let rows = self.run_with_deadline(session, (query.sql(), query.params()), deadline, executable.row_limit())?;
        // The Arrow port's conversion, in the adapter that owns the row-speaking driver - see
        // `sutura_exec_postgres`'s own `execute` and `sutura_domain::warehouse::arrow`.
        of_row_set(&rows)
            .map(|rows| {
                rows.with_execution(sutura_domain::warehouse::execution::Execution::sql(
                    self.routing.source.clone(),
                    TypeDialect::Oracle,
                    query.sql().to_owned(),
                    query.params(),
                ))
            })
            .map_err(|cause| OracleError::Shape { cause })
    }

    fn type_dialect(&self) -> Option<TypeDialect> {
        Some(TypeDialect::Oracle)
    }

    fn unbounded_number(&self) -> Option<sutura_domain::warehouse::schema::UnboundedNumber> {
        self.unbounded_number
    }

    fn verify_anchor(&self, plan: sutura_domain::plan::AnchorPlan<'_>) -> Result<AnchorRows, Self::Error> {
        let query = generate(plan.plan(), Dialect::Oracle).map_err(|cause| OracleError::Render { cause })?;
        self.run((query.sql(), query.params())).map(AnchorRows::of)
    }

    fn declared_key(&self, key: DeclaredKey<'_>) -> Result<KeyUniqueness, Self::Error> {
        let query = generate_key_probe(&key, Dialect::Oracle).map_err(|cause| OracleError::Render { cause })?;
        let rows = self.run((query.sql(), query.params()))?;
        KeyUniqueness::read(&rows).map_err(|cause| OracleError::KeyCounts { cause })
    }

    /// A local [`OracleError::DeadlineSpent`] - the caveat this crate exists to hold - or a driver
    /// `CallTimeoutExceeded` re-rendered as [`OracleError::Execute`].
    fn deadline_exceeded(&self, error: &Self::Error) -> bool {
        matches!(*error, OracleError::DeadlineSpent)
            || matches!(*error, OracleError::Execute { ref cause } if cause.is_call_timeout())
    }

    /// Admission, insufficient privileges, or an operation refused in a read-only transaction.
    fn source_refused(&self, error: &Self::Error) -> bool {
        matches!(*error, OracleError::RawNotQuery)
            || matches!(*error, OracleError::Execute { ref cause } if cause.has_ora_code(1031) || cause.has_ora_code(1456))
    }

    /// The materialisation budget and fixed partition row limit are result refusals; other failures retain their own mapping.
    fn result_did_not_fit(&self, error: &Self::Error) -> bool {
        self.result_limit(error).is_some()
    }

    fn result_limit(&self, error: &Self::Error) -> Option<sutura_domain::warehouse::ResultLimit> {
        match *error {
            OracleError::PartitionTooManyRows { most_rows } => {
                Some(sutura_domain::warehouse::ResultLimit::StreamRows { limit: most_rows })
            }
            OracleError::OverBudget { most_bytes } => {
                Some(sutura_domain::warehouse::ResultLimit::MaterializationBytes { limit_bytes: most_bytes })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use sutura_domain::plan::Executable;
    use sutura_domain::warehouse::deadline::{Budget, Deadline};

    use super::{Channel, Dial, OracleError, OracleWarehouse, Session, TokenSessions, ezconnect, refuse_if_spent, session_for};

    mod routing;

    /// **An IPv6 loopback literal is dialled, not looked up.** `sutura-config` accepts `::1` as a
    /// loopback host; unbracketed, the driver reads the whole string as a `tnsnames.ora` alias and
    /// `set_connect_string` fails. The driver's own parse of the result is the assertion, so no
    /// socket is opened.
    #[test]
    fn an_ipv6_literal_host_reaches_the_driver_as_that_address() {
        let config = oracledb::Config::default()
            .set_connect_string(&ezconnect("::1", 1521, "FREEPDB1"))
            .unwrap_or_else(|e| panic!("the driver did not parse the connect string: {e:?}"));
        let descriptor = config.get_connect_descriptor();
        // The driver re-brackets an address it parsed as IPv6 when it renders the descriptor, so
        // this is `::1` read as an address - a tnsnames alias would never reach here at all.
        assert!(descriptor.contains("(HOST=[::1])"), "{descriptor}");
        assert!(descriptor.contains("(PORT=1521)"), "{descriptor}");
        assert_eq!(ezconnect("127.0.0.1", 1521, "FREEPDB1"), "127.0.0.1:1521/FREEPDB1");
    }

    /// **The predicate half**: a deadline with time left answers the remaining duration rather than
    /// refusing.
    #[test]
    fn a_live_deadline_answers_the_remaining_duration() {
        let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(30)).expect("a budget"));
        let remaining = refuse_if_spent(deadline).expect("a live deadline has time left");
        assert!(remaining <= Duration::from_secs(30));
        assert!(remaining > Duration::ZERO);
    }

    /// **The refusal half, and the one the module header's caveat is about.** An EXPIRED deadline
    /// must refuse HERE, before any call reaches the connection - never fall through to a
    /// `set_call_timeout(None)`, which the driver reads as *wait forever*.
    ///
    /// Neutralising the refusal while keeping [`Deadline::remaining_at`] itself read - replacing
    /// `.ok_or(OracleError::DeadlineSpent)` with, say, `.unwrap_or(Duration::ZERO)` - turns this cell
    /// from `Err` to `Ok(Duration::ZERO)` and fails it: `dead_code` cannot catch that mutation
    /// because the field is still read, only the refusal is gone.
    #[test]
    fn an_expired_deadline_refuses_before_reaching_the_connection() {
        let opened_long_ago = Instant::now()
            .checked_sub(Duration::from_secs(3600))
            .expect("an hour before now does not underflow an Instant");
        let deadline = Deadline::opened_at(opened_long_ago, Budget::parse(Duration::from_millis(1)).expect("a budget"));
        let refusal = refuse_if_spent(deadline);
        assert!(
            matches!(refusal, Err(super::OracleError::DeadlineSpent)),
            "an expired deadline must refuse locally rather than answer a duration to forward: {refusal:?}"
        );
    }

    /// **One leg of a federated question renders here rather than being refused**, and it renders
    /// at THIS adapter's dialect.
    ///
    /// The plan is `sutura_conformance::corpus`'s own leg case rather than a hand-built one, so no
    /// expectation below is computed from `generate_leg`: the placeholder form is read off
    /// `Dialect::Oracle`'s declared [`sutura_sql::PlaceholderStyle::Colon`] - `:1`, which Postgres
    /// renders as `$1` and `DuckDB` as `?` - so rendering this leg at any other dialect fails the
    /// cell rather than passing it. That is the mutation `dead_code` cannot see and the reason the
    /// assertion is not simply `is_ok`.
    ///
    /// **What it does NOT establish: that any Oracle server accepts the statement.** The two-fact
    /// walk in the `oracle-tier` CI job runs a leg there, but no `just validate` leg provisions an
    /// Oracle - see this module's header - so this crate has no conformance binding and no
    /// counterpart to
    /// `conformance::postgres::a_leg_is_executed_because_the_adapter_declares_it_executes_legs`.
    #[test]
    fn a_leg_renders_through_the_oracle_dialect() {
        let case = sutura_conformance::corpus::leg_case();
        let query = OracleWarehouse::render(Executable::Leg(case.leg())).expect("a leg renders for Oracle");
        assert!(
            query.sql().contains(sutura_conformance::corpus::table().as_str()),
            "the leg must read the corpus table: {}",
            query.sql()
        );
        assert!(
            query.sql().contains(":1"),
            "a leg rendered for Oracle binds with a colon placeholder, not `$1` or `?`: {}",
            query.sql()
        );
        assert_eq!(
            query.params().len(),
            2,
            "the leg's range is two bound values: {:?}",
            query.params()
        );
    }

    /// The shipped connect bound, written out rather than read off `DIAL_DEADLINE`, so a change to
    /// the constant fails here.
    #[test]
    fn a_dial_is_bounded_by_ten_seconds() {
        let dial = Dial::new("127.0.0.1", 1521, "FREEPDB1", Channel::Plaintext);
        assert_eq!(dial.deadline(), Duration::from_secs(10));
    }

    /// **An asker's token selects a session of its own, and nothing else does.** Only a source that
    /// opens per-caller sessions takes the token, and it is the asker's own token the session gets;
    /// a shared leg runs on the boot connection, and a principal to become is refused.
    #[test]
    fn an_askers_token_selects_a_session_of_its_own_and_nothing_else_does() {
        use sutura_domain::identity::{Presented, PrincipalName, Secret};

        let at = sutura_conformance::corpus::source();
        let sessions =
            TokenSessions::new(Dial::new("127.0.0.1", 2484, "FREEPDB1", Channel::Plaintext)).expect("a dial is usable unopened");
        let token = Presented::SubjectToken {
            material: Secret::new("the-askers-token"),
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "a cell asserting WHOSE token a session gets needs its text"
        )]
        let selected = match session_for(&at, Some(&sessions), &token) {
            Ok(Session::Caller { token, .. }) => String::from(token.expose_secret()),
            other => panic!("the asker's token must select a session of its own: {other:?}"),
        };
        assert_eq!(selected, "the-askers-token");
        let name = PrincipalName::parse("analyst_a").expect("a test principal is a principal");
        for (per_caller, presented) in [(None, &token), (Some(&sessions), &Presented::SubjectPrincipal { name })] {
            let refused = session_for(&at, per_caller, presented);
            assert!(matches!(refused, Err(OracleError::Undeliverable { .. })), "{refused:?}");
        }
        let shared = sutura_conformance::corpus::presented();
        assert!(matches!(shared, Presented::SharedServiceUser { .. }), "{shared:?}");
        assert!(matches!(session_for(&at, Some(&sessions), &shared), Ok(Session::Boot)));
    }
}
