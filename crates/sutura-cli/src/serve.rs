//! `sutura serve`: the HTTP surface's composition root, and nothing else.
//!
//! # The order, and why it is this order
//!
//! 1. **The environment.** It decides the log format, which configuration file is layered and how
//!    strict the startup refusals are, so it has to be known before any of those.
//! 2. **The banner**, to standard output, before any subscriber exists. It answers "what is this and
//!    which build" for somebody looking at a terminal or the top of a container log.
//! 3. **The configuration.** A refusal here is a process that does not start - which is the whole
//!    posture: an unsafe deployment fails loudly rather than serving behind a warning nobody read.
//! 4. **The log**, then the panic hook. In that order, so a panic during the rest of startup is
//!    traced rather than being the one that gets lost.
//! 5. **What was resolved**, including the line saying there is no per-caller identity.
//! 6. **The adapters**, then the service. The catalog is loaded through its port and every anchor is
//!    re-executed against the data system; a bundle whose anchors do not hold starts nothing.
//! 7. **The router**, the signal listener, and then serving.
//!
//! # Why a subcommand rather than a second binary
//!
//! It used to be a second binary, `sutura-serve`, on the argument that a shipped artifact holds
//! one executable and folding the HTTP surface into `sutura` would put a multi-threaded runtime,
//! an I/O driver, a web framework and a browser asset bundle into every invocation of
//! `sutura compile`. `github.com/telekom/sutura#685` step 2 folded it in anyway: the owner
//! ruling was that a deployment installing `sutura` should never need a second binary's name to
//! serve one, and the cost that argument priced - every `sutura` invocation now links `axum` and
//! the HTTP surface's runtime dependencies, whether or not `serve` is the command run - is paid
//! once, in the closure a `cargo build` produces, not per invocation: `doctor`, `compile` and
//! `query` still run one process each and start no listener.
//!
//! **This surface IS published**, which is unchanged by the fold: `nix/shipped.nix` lists one
//! binary now rather than two; `checks.one-binary` and `checks.shipped-features` are what assert
//! what the artefact holds - one executable of the expected name, and no `tls`, `bigquery`,
//! `postgres` or `datahub`, all being default-off features that cost a rustls closure across two
//! musl triples and refuse at startup by name.
//!
//! # `Result<_, String>` below the surface
//!
//! Used freely, and the boundary gate exempts a binary on purpose: the audience for these messages
//! is a person reading standard error, not code matching on a variant. Every typed error from a
//! library crate is flattened with its whole `#[source]` chain on the way out, because the outermost
//! message is the one that says least.

use std::sync::Arc;

use sutura_app::surface::Surface;
use sutura_config::{Settings, Sources, TlsMaterial};
use sutura_domain::model::SourceName;
use sutura_domain::pinned::PinnedDefinitions;
use sutura_http::ServiceState;
use sutura_runtime::{Admission, Shutdown, banner, shutdown, telemetry};

/// The refusals this root makes by reading the bundle. `main.rs` keeps the ORDER they run in.
mod boot;

/// The service each arm builds, moved out by the thousand-line limit.
mod compose;
use compose::shared_identity_service;

/// The combiner each arm serves through, across declared nodes or on this one.
mod nodes;

/// A `server.role: worker` node's boot, or its refusal on a build that cannot serve one.
#[cfg(feature = "distributed")]
mod worker;
#[cfg(not(feature = "distributed"))]
use not_linked::worker_refused as run_worker;
#[cfg(feature = "distributed")]
use worker::run as run_worker;

/// The broker a deployment with an impersonating source is served under. `cfg`-gated on the four
/// adapters that can impersonate: a build that links none has no `DeclaredPrincipalBroker`.
#[cfg(any(
    feature = "bigquery",
    feature = "clickhouse",
    feature = "oracle",
    feature = "cube",
    feature = "node"
))]
mod broker;

/// One kind's open-and-build pair, so the composition root keeps the dispatch and the refusals.
mod bigquery;

/// The same, for the `Postgres` connection this root opens and secures.
mod postgres;

/// The same, for the `ClickHouse` HTTP endpoint this root opens and secures.
mod clickhouse;

/// The same, for the Oracle listener this root opens.
mod oracle;

/// The same, for the Cube deployment this root opens.
mod cube;
/// The same, for the Foundry Ontology SQL source this root opens.
mod foundry;
/// The `node` half: another sutura node running a source's legs, inside the mix only.
mod node;

/// The same, for the `DuckDB` file this root opens read-only.
mod duckdb;

/// The FILES half: the in-process engine over declared directories, and what it attached.
///
/// **Its own file for the reason `bigquery`'s and `postgres`' are** - `cargo xtask max-lines` fails
/// at 1000 lines rather than warning, and this file crossed it when a fourth kind arrived. It is the
/// module that was missing rather than a new seam: the other openable kinds each had one already,
/// and the engine's attach loop is the largest of the three.
mod files;

/// The closed enum over the shipped warehouse KINDS - `github.com/telekom/sutura#112` - so this
/// root can hold more than one at once. Unconditional, like [`OpenedSources`] itself: a build with
/// neither optional adapter feature still has to REFUSE a mixed catalog by naming the missing
/// feature, not by never reaching that code.
mod kind;

/// The agent-surface transport, under the `agent` feature. `cfg`-gated like `broker`: a build that
/// links none of `sutura_mcp` has no `sutura_mcp::http::service` to attach.
#[cfg(feature = "agent")]
mod agent;

/// The feature-off refusals for `agent`, `flight` and `distributed`, moved out by the thousand-line
/// limit.
#[cfg(any(not(feature = "agent"), not(feature = "flight"), not(feature = "distributed")))]
mod not_linked;
// `tests::agent` names it at its old path.
#[cfg(not(feature = "agent"))]
use not_linked::agent_refused_if_enabled;

/// `security.outbound`, resolved once at boot - `github.com/telekom/sutura#125`/`#911`. `pub(crate)`
/// since issue #970: `sutura mcp` reads the same declaration to open its own catalog and source
/// wire, through `crate::serve::outbound::resolve`.
pub(crate) mod outbound;

/// Re-reading a declared catalog on `catalogs[].refresh_seconds` and re-pinning it - `#975`.
mod refresh;

/// The alias the example deployment and this crate's tests use for their one source.
///
/// **No longer a check, and that is the change worth reading.** It used to be the only source name
/// this build would open: a catalog naming anything else got no engine rather than one wearing that
/// data system's name over local files. That argument held while the catalog was the only signal, and
/// it stops holding once the DEPLOYMENT declares each source - an operator who writes
/// `sources.warehouse.kind: files` with a directory beside it has said what the name comparison was
/// standing in for, and under the old rule that legitimate deployment could not be served at all.
///
/// What carries the fact instead is `sutura_config::SourceKind`: the vocabulary of kinds is the
/// vocabulary of adapters, an unknown word is a parse refusal, and which adapter opens a declared kind
/// is an exhaustive match in `kind::group_by_kind` - so a second kind is a compile error there
/// rather than an arm that falls through.
///
/// `#[cfg(test)]`, which is the honest consequence: nothing in the serving path reads it any more, and
/// `dead_code` is `deny` here - so leaving it compiled would have been a constant that looks like a
/// rule and is a string.
#[cfg(test)]
const ENGINE_SOURCE: &str = "local";

/// Startup, synchronously, and then one `block_on` for the server.
///
/// **`#[tokio::main]` is deliberately NOT used here, and this was found by running it rather than
/// by reading.** The in-process engine holds its own current-thread runtime and `block_on`s it for
/// every attach and every statement. `Runtime::block_on` panics when the calling thread is already
/// inside a runtime, so with `#[tokio::main]` the whole of this function was inside one and
/// registering the first CSV aborted the process before it ever listened:
///
/// ```text
/// Cannot start a runtime from within a runtime. This happens because a function (like `block_on`)
/// attempted to block the current thread while the thread is being used to drive asynchronous tasks.
/// ```
///
/// So the shape below is not a style choice: everything that touches a port runs with no runtime
/// entered, and the runtime is built afterwards, for serving and nothing else. The request path has
/// the same constraint and answers it differently - see the query handler, which moves the call
/// onto the blocking pool.
///
/// **`pub(crate)`, called from [`crate::COMMANDS`]'s `serve` entry.** Takes no arguments: this
/// command reads its whole configuration from the settings tree, the same posture
/// `handled_immediately`/`usage` used to enforce for the standalone binary's `--version`/`--help`,
/// dropped at the fold because `crate::vet` and `crate::usage` already answer both uniformly for
/// every command in the table, including this one. What that trades away is documented in
/// `docs/serving.md` rather than repeated here: the settings tree's layering order, its
/// environment variables and the identity caveat were all in `sutura-serve --help`'s own text and
/// are in that page's, in more detail and kept in step with the settings crate rather than with
/// this file's own copy.
pub(crate) fn run() -> Result<(), String> {
    // 1. The environment.
    let environment = sutura_config::environment_from_process().map_err(flatten)?;

    // 2. The banner, before any subscriber.
    banner::print(env!("CARGO_PKG_VERSION"), environment);

    // 3. The configuration. A posture refusal lands here.
    let settings = Settings::load(&Sources::from_process_environment(
        environment,
        sutura_config::config_dir_from_process(),
    ))
    .map_err(flatten)?;
    // Neither worker role runs the boot below: a `worker` opens nothing, having declared neither a
    // catalog nor a source, and a `reading-worker` opens its own declared catalog and sources from
    // inside `run_worker`, through the same constructors this root's own boot uses.
    match settings.server().role() {
        sutura_config::ServerRole::Serving => {}
        sutura_config::ServerRole::Worker | sutura_config::ServerRole::ReadingWorker => return run_worker(&settings),
    }
    // A deployment that asked for the agent surface on a build without the transport must refuse
    // rather than silently serve no `/mcp` - the same "configured for a build it does not have"
    // refusal `serve_as_configured` gives for TLS. `agent_refused_if_enabled` is the feature-off
    // twin of `agent::mount`: under the `agent` feature the same switch just builds the mount; on
    // the default build it is this refusal. `check-default-feature-tests` runs the cell that holds
    // it.
    #[cfg(not(feature = "agent"))]
    agent_refused_if_enabled(&settings)?;

    // The same, for the Flight transport.
    #[cfg(not(feature = "flight"))]
    not_linked::flight_refused_if_enabled(&settings)?;

    // Bound HERE, synchronously and before anything else, ONLY when `server.nodes.own` names the
    // literal port `0` and so needs a real one resolved before `combiner` below runs - every other
    // deployment keeps the original late bind, inside `serve_as_configured`, unchanged: binding
    // early leaves a socket in `LISTEN` (handshakes complete into the backlog, a probe sees "up")
    // while the refusals below - node identity, telemetry, outbound anchors, an adapter - may still
    // fail, and that exposure is not handed to a deployment that never asked for it. See
    // `nodes::socket_for`.
    let (socket, bound_port) = nodes::socket_for(&settings)?;

    // Before any adapter opens, so an unusable node identity, or nodes declared on a build that
    // cannot reach them, is refused before the process does anything else.
    let (combiner, worker) = nodes::combiner(settings.server().tls(), settings.runtime(), bound_port)?;
    #[cfg(feature = "distributed")]
    let combiner = combiner.row_ceiling(settings.federated_row_ceiling());

    // 4. The log, then the panic hook.
    install_telemetry(&settings)?;

    // 5. What was resolved, and what this service does not do.
    banner::announce(&settings);
    boot::warn_missing_datahub_audience(&settings);

    // `security.outbound.transport_anchors`, before any adapter is opened - the same order leg 1's
    // key set is read in, for the same reason: an unreadable declaration stops the process rather
    // than becoming a deployment that answers every question while its startup log says it verifies
    // a trust set nobody can name.
    let outbound = outbound::resolve(&settings)?;

    // 6. The adapters, then the service. Both ports are named exactly here.
    // The ONE boot-time `outbound` value flows to BOTH the catalog adapter and the source wire: a
    // deployment that declares `security.outbound.transport_anchors` verifies its `datahub` catalog
    // reader against the same CA set its `bigquery` wire is verified against - never a second read
    // of the bundle (`outbound::resolve` resolved it once, above).
    let catalogs = crate::catalog::open_catalog(settings.catalogs(), outbound.as_ref())?;
    let pinned = crate::catalog::load(&catalogs)?;
    // Read here, before `settings` moves into the state below: all `refresh::drive` needs of the
    // declared catalogs is their shortest `refresh_seconds`, and it runs from inside
    // `serve_until_stopped`, where a runtime is already running - `#975`.
    let refresh_every = refresh::shortest_declared_interval(settings.catalogs());
    // The `sources:` tree rather than `catalog.data_dir`: a deployment declares each data system, its
    // location and which identity a query reaches it as, and the engine is opened per declaration.
    // `catalog.data_dir` stays what it always was - the catalog's own directory - and is no longer
    // where a source's files are found.
    let opened = open_engine(
        &pinned,
        settings.sources(),
        settings.runtime(),
        settings.server().request_timeout(),
        outbound.as_ref(),
    )
    .or_else(|cause| kind::discovery_engine(&pinned, &settings).ok_or(cause))?;
    // `LocalService::start_composed` loads the declared catalogs a SECOND time - and composes them -
    // rather than being handed the bundle above, and that is deliberate: the bundle it validates has
    // to be the bundle it serves, and the only way to guarantee that is for the same call to do
    // both. The load above exists so the engine can be opened for the sources the catalog actually
    // names, which has to happen first. For N catalogs the assembler is what makes the two bundles
    //
    // The audit sink is named here too, and it is the third port this root attaches. A deployment
    // that wants records somewhere else replaces this one argument; a deployment that attaches
    // nothing gets the structured writer over the subscriber installed at step 4, which is the sink
    // this crate can promise exists. What that log pipeline retains is the deployment's - sutura
    // writes a record per outcome and keeps nothing.
    // The credential broker is the fourth port and the one that decides what a question executes
    // as, and which one this root attaches is decided per ARM below: an impersonating source can
    // only be served by `sutura_config::DeclaredPrincipalBroker`, which presents the asking
    // subject's own verified assertion for the adapter to exchange at the pool, and only a `bigquery` build links
    // one. **The EXCHANGING broker this line used to name is deleted** (`docs/adr/0018`, eighth
    // amendment): its HTTP hops went with the `wire` transport. Every other shape goes through `shared_identity_service`, whose doc carries the
    // argument once rather than four times - **and in every arm, a subject with no credential at a
    // source is refused as `credential_unavailable` rather than answered under the deployment's own
    // identity**, the fallback the port exists to make unrepresentable.
    //
    // **One `Arc<dyn Surface>` out of up to five adapter shapes, and the erasure is where it always
    // was.** `sutura_app::Warehouses<W>` is generic in ONE adapter, so a single-kind arm still
    // monomorphises `started` over its own concrete type - and `ServiceState` takes
    // `Arc<dyn Surface>`, so every shape meets one line later either way. `telekom/sutura#112`
    // added the last: `kind::AnyWarehouse` IS the closed enum `sutura_app::warehouses` names as the
    // remedy for a heterogeneous set, and it is `W` for the `Mixed` arm alone.
    let (service, attached) = match opened {
        OpenedSources::Files(files) => {
            // The same table set the boot check below compares against, held by the service so a
            // refreshed bundle is held to it too. Cloned once, at boot: two owners, the service for
            // its lifetime and the check below for this statement.
            let gate = adoption_gate(Some(files.attached.clone()), false);
            (
                shared_identity_service(&catalogs, files.engines, combiner, gate, &settings)?,
                Some(files.attached),
            )
        }
        #[cfg(feature = "bigquery")]
        OpenedSources::BigQuery(engines) => {
            // **The pre-flight, and this line is where its ORDER is decided.** It runs after
            // `open_engine` - which read the credential for every declared source, so an operator
            // whose credential file is wrong is told about the credential file and not about a table
            // they would then go and not fix - and before the listener opens, several statements
            // below.
            //
            // This comment used to add *and only `open_engine` produces a registry, which is what
            // makes the first half of that order a type rather than a convention*, and review
            // disproved it twice: `Warehouses::of` and `::and` are both `pub`, and this very file
            // calls `of` further down, in `open_bigquery`. **And the replacement claim - that the
            // `BigQuerySource` alias's `BigQueryWire<Credential>` transport held it, because
            // `Credential::read` was its one public constructor - died with the `wire` half: there
            // is no credential to read, and `AdbcBigQuery::new` takes a `DriverLocation`. So the
            // first half of the order is held by NOTHING today.** What `open_bigquery` still reads
            // at boot is the driver this artefact carries (or the one a source build mounted) and
            // the declared pool audience, so an unusable one of either is a startup failure; that
            // is a smaller claim than the one this comment used to make.
            //
            // **The second half is held by `check-boot-order`**, which `just hygiene` runs, and it
            // is there because this comment used to close by calling the order *a convention this
            // line keeps* - which is a rule with no mechanism, and `AGENTS.md` does not accept one.
            // The gate reads the order of three call sites in this file; its own header states what
            // that is worth and what it cannot see. **It is also why this match stayed in `run`**
            // when `clippy::too_many_lines` asked for a split: moving it to a function below
            // `serve_until_stopped(` put this call after the transport's in the text and the gate
            // went red, correctly - the order it reads is an order a person reads too. What was
            // extracted instead is the per-shape broker choice.
            boot::refuse_absent_tables(&pinned, &engines)?;
            // **The broker that makes an impersonating source answerable, and it is the only one
            // this crate can attach.** The exchanging broker's HTTP hops went with the `wire` half
            // and the broker itself is deleted, but the ADBC driver DOES take a subject's own
            // bearer now - `crate::adbc::identity::authenticate` federates it against the declared
            // pool. This attaches `DeclaredPrincipalBroker`: the declared subject-to-account map,
            // presenting each subject's OWN verified assertion - or, for a source declaring a
            // delegation, the token that assertion is exchanged for - rather than a principal to become.
            // `crate::serve::broker` carries what that does not cover, and refuses at boot every
            // declaration this build cannot honour.
            let broker = broker::build_broker(settings.sources(), outbound.as_ref())?;
            (
                compose::started(&catalogs, engines, broker, combiner, adoption_gate(None, true), &settings)?,
                None,
            )
        }
        #[cfg(feature = "postgres")]
        OpenedSources::Postgres(engines) => {
            // No pre-flight, and that is not an omission: a `postgres` source attaches nothing, so
            // its `preflight` is `NotReported` by construction - which `refuse_absent_tables` treats
            // as a WARN rather than a refusal, so the call would add a misleading permission
            // sentence and nothing else. A mistyped `table:` is caught on the first question against
            // it, as the port itself documents. A source a declared peer reads is split as a mix's is.
            (postgres::served(&catalogs, engines, combiner, &settings)?, None)
        }
        #[cfg(feature = "clickhouse")]
        OpenedSources::ClickHouse(engines) => {
            // No pre-flight, for the `Postgres` arm's reason exactly: `AdbcClickHouseWarehouse`
            // takes the port's default `preflight`, so there is nothing for the table check to read. The
            // declared-map broker, because an `impersonation-at-source` source switches per subject.
            let broker = broker::build_broker(settings.sources(), outbound.as_ref())?;
            (clickhouse::served(&catalogs, engines, broker, combiner, &settings)?, None)
        }
        #[cfg(feature = "oracle")]
        OpenedSources::Oracle(engines) => {
            // No pre-flight, for the `Postgres` arm's reason exactly: `OracleWarehouse` takes the
            // port's default `preflight`, so there is nothing for the table check to read. The
            // declared-subject broker, because an `impersonation-at-source` source opens each
            // question's session with the asker's own token. A source a declared peer reads is split as
            // a mix's is.
            let broker = broker::build_broker(settings.sources(), outbound.as_ref())?;
            (oracle::served(&catalogs, engines, broker, combiner, &settings)?, None)
        }
        #[cfg(feature = "cube")]
        OpenedSources::Cube(engines) => {
            // No pre-flight, for the `Postgres` arm's reason: `CubeWarehouse` takes the port's
            // default `preflight`.
            (
                cube::served(&catalogs, engines, combiner, &settings, outbound.as_ref())?,
                None,
            )
        }
        #[cfg(feature = "duckdb")]
        OpenedSources::Duckdb(engines) => {
            // No pre-flight, for the `Postgres` arm's reason: `DuckDbWarehouse` takes the port's
            // default `preflight`. The file's tables are checked by the first anchor or question.
            (shared_identity_service(&catalogs, engines, combiner, None, &settings)?, None)
        }
        #[cfg(feature = "foundry")]
        OpenedSources::Foundry(engines) => (shared_identity_service(&catalogs, engines, combiner, None, &settings)?, None),
        OpenedSources::Mixed(mixed) => {
            // One registry, so one pre-flight - generic in the adapter, so it runs the same way
            // over whichever kinds this mix opened. A `files` entry answers `NotReported` here for
            // the first time (its `preflight` takes the port's default), which `boot.rs`'s own doc
            // says is informational rather than a defect.
            boot::refuse_absent_tables(&pinned, &mixed.engines)?;
            let engines = nodes::splitting(mixed.engines, settings.server().tls(), settings.runtime());
            // **One broker per ANSWER, so the choice is per BUILD and not per kind.** A mix may
            // read a shared source of one kind and an impersonating one of another, and
            // `build_broker` scans the whole registry rather than the `bigquery` entries - so "does
            // this mix need the principal broker" is exactly "does this build link the adapter that
            // can deliver one". With no impersonating source declared it holds the same shared map
            // the static broker would, and refuses the same sources.
            let gate = adoption_gate(mixed.attached.clone(), true);
            #[cfg(any(
                feature = "bigquery",
                feature = "clickhouse",
                feature = "oracle",
                feature = "cube",
                feature = "node"
            ))]
            let served = compose::started(
                &catalogs,
                engines,
                broker::build_broker(settings.sources(), outbound.as_ref())?,
                combiner,
                gate,
                &settings,
            )?;
            // Neither impersonating adapter linked, so no adapter in this build declares
            // `PerSubjectCredential` and every impersonating entry is already refused at its own
            // posture cross-check. The static broker is then the whole truth: every declared shared
            // source served as itself, and nothing else mintable.
            #[cfg(not(any(
                feature = "bigquery",
                feature = "clickhouse",
                feature = "oracle",
                feature = "cube",
                feature = "node"
            )))]
            let served = shared_identity_service(&catalogs, engines, combiner, gate, &settings)?;
            (served, mixed.attached)
        }
    };
    // And this closes the gap between the two loads. `attached` is what the FIRST bundle's models
    // needed; the service serves the SECOND. A model added to the catalog directory between the two
    // calls is therefore served with no table registered behind it, and `answer` cannot see that -
    // its only check on the engine is that the source NAME matches. The failure would arrive as a
    // query-time error for whoever asked first, which is precisely the trade this startup sequence
    // exists to avoid: a bundle that does not hold together must stop the process, not one question.
    //
    // **`None` for a data system this process attached nothing to, and what that costs has CHANGED
    // rather than gone away - which is the whole of issue 120.** The check compares the served
    // bundle's tables against the tables the engine holds, and the engine holds them because `attach`
    // put them there. A `BigQuery` source has no attach step: the tables live in the dataset. That
    // used to mean a `bigquery` deployment whose catalog names a table the dataset does not hold
    // STARTED, and the first question against that model failed - where a `files` deployment in the
    // same state did not start at all. `boot::refuse_absent_tables`, in the `BigQuery` arm above
    // (and, since `telekom/sutura#112`, in the mixed one too), is that asymmetry closed: one
    // metadata read per dataset, and a refusal naming the model and the table.
    //
    // **What is still narrower here than on the files path, stated because it is the whole remaining
    // gap:** the pre-flight reads the bundle loaded FIRST, so a model added to the catalog directory
    // between this root's two loads is caught below on `files` and is not caught at all on
    // `bigquery`.
    log_catalog_ready(&service, attached, &pinned, &settings)?;

    // 7. The router, then the runtime, then serving. In that order: see the note on this function.
    // `socket` was already decided, above - bound early only for an `own: 0` deployment, otherwise
    // still the address `serve_as_configured` binds at its original, late timing.
    // Read out before the settings are moved into the state. The first two are about the LISTENER
    // rather than about a request, and the third is about stopping, so this is the last place any of
    // them is looked at.
    let material = settings.server().tls().cloned();
    let grace = settings.runtime().shutdown_grace().duration();
    // Leg 1, and it is built HERE rather than inside the state for one reason: building it reads the
    // key set the declaration names, so it can fail - and an unreadable key set has to stop the process
    // rather than become a deployment that answers `401` to everybody while its startup log says it
    // establishes a caller identity. `sutura_http::router` refuses to assemble when a declaration has
    // no gate, so this cannot be forgotten in a later edit; the `?` here is what makes it a refusal to
    // start rather than that refusal firing at assembly.
    let inbound = inbound_gate(&settings)?;
    // **THE process's one execution bound, built here because this is the only place that can say
    // there is one of it** - `telekom/sutura#340`. It used to be derived inside `ServiceState::new`,
    // which made a second state a second permit set; the state takes one now, so this line is what
    // decides the number and `cargo xtask check-one-bound` is what holds *once per root*. Read
    // beside `grace` above it and for the same reason: both are numbers about the process rather
    // than about a request, and this is the last place the settings are looked at before they move.
    let admission = Admission::from_settings(settings.runtime());
    // Built first: the state owns this replica's spend gauge (#892), and the agent surface is handed a handle to it, so both surfaces drive one spend series.
    // The poll and the transports are two owners of one service: this is the Arc that earns its
    // place, not a clone to satisfy the borrow checker.
    let refreshing = Arc::clone(&service);
    let servable = sutura_http::ServableSettings::check(settings).map_err(flatten)?;
    let mut state = ServiceState::new(service, servable, admission);
    let coverage = state.catalog_coverage();
    let skips = state.catalog_skips();
    #[cfg(feature = "agent")]
    let agent_mounts = agent_mounts(&state)?;
    // Off unless the deployment set `server.flight_surface.enabled`; where the mount may run is
    // `Settings::flight_surface_refusals`, asked again by `sutura_http::router` for the mount itself.
    #[cfg(feature = "flight")]
    let flight_mount = state
        .settings()
        .server()
        .flight_surface_enabled()
        .then(|| sutura_http::flight::mount(&state));
    // Kept beside the state so the key-set watch, reached over the same `Arc`, can be armed once the runtime exists.
    let mut watching: Option<Arc<sutura_http::InboundGate>> = None;
    if let Some(gate) = inbound {
        let gate = Arc::new(gate);
        watching = Some(Arc::clone(&gate));
        state = state.with_inbound_identity(gate);
    }
    #[cfg(feature = "agent")]
    for mount in agent_mounts {
        state = state.with_agent_surface(mount);
    }
    #[cfg(feature = "flight")]
    if let Some(mount) = flight_mount {
        state = state.with_flight_surface(mount);
    }
    state = nodes::mounted(state, worker);
    let router = sutura_http::router(&state).map_err(flatten)?;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|cause| format!("the async runtime could not be built: {cause}"))?;
    // Built out here rather than inside the served future, because what happens AFTER serving
    // returns needs to know how much of the grace period the drain spent. `tokio::sync` needs no
    // runtime entered, so this is safe on this side of `block_on`.
    let stopping = Shutdown::with_grace(grace);
    let served = runtime.block_on(serve_until_stopped(
        router,
        socket,
        material,
        watching,
        stopping.clone(),
        catalogs,
        refreshing,
        coverage,
        skips,
        refresh_every,
    ));
    stop(runtime, &stopping);
    served
}

/// Closes the gap between the two loads, then logs that the catalog is ready - moved out by the
/// thousand-line limit. `attached` is what the FIRST bundle's models needed; `service` serves the
/// SECOND, so a model added to the catalog directory between the two calls is caught here rather
/// than surfacing as a query-time error later. `None` for a data system this process attached
/// nothing to (e.g. `BigQuery`, where `boot::refuse_absent_tables` already closed the same gap by
/// reading the dataset's own metadata) - narrower than the `files` path, which this call still
/// catches for: a model added between the two loads is caught here only on `files`.
fn log_catalog_ready(
    service: &Serving,
    attached: Option<std::collections::BTreeSet<sutura_domain::model::TableName>>,
    pinned: &PinnedDefinitions,
    settings: &Settings,
) -> Result<(), String> {
    let served = service.definitions();
    files::refuse_changed_object_bindings(&files::object_bindings(pinned.definitions()), served.definitions())?;
    if let Some(attached) = attached {
        sutura_app::preflight::refuse_unattached(&sutura_app::preflight::served_tables(&served), &attached)
            .map_err(|changed| changed.to_string())?;
    }
    tracing::info!(google_endpoints = ?settings.google_endpoints(), "Google API destinations");
    tracing::info!(
        definition_version = %pinned.version(),
        metrics = pinned.definitions().metrics().len(),
        "catalog loaded and every anchor reproduced its number"
    );
    Ok(())
}

fn install_telemetry(settings: &Settings) -> Result<(), String> {
    telemetry::install(settings.telemetry()).map_err(flatten)?;
    sutura_runtime::install_panic_hook();
    Ok(())
}

/// The agent surface's transport, built AFTER the state exists - `github.com/telekom/sutura#892`.
///
/// **Why after, when `main`'s pre-#892 order built it before.** The state owns this replica's spend
/// gauge, and the agent surface is handed a handle to the same one, so both surfaces drive ONE spend
/// series rather than two that disagree. That handle only exists once the state does, which is what
/// moves this call below `ServiceState::new` and costs the `settings`-still-owned convenience the
/// previous order had. `sutura_http::SpendHeadroomPush::of` is the only route to it, and
/// `AgentMount::new` will not build without one - so the ordering is a consequence of the types
/// rather than of this comment.
///
/// `None` is the deployment having left the surface off: a build carrying the `agent` feature is
/// still off by default. Where `/mcp` may run without leg 1 is `Settings::agent_surface_refusals`,
/// asked by `Settings::load` for the switch and by `sutura_http::router` again for the mount, so a
/// later edit that attaches a mount without the switch is refused by the same rule.
#[cfg(feature = "agent")]
fn agent_mounts(state: &ServiceState) -> Result<Vec<sutura_http::AgentMount>, String> {
    if !state.settings().server().agent_surface_enabled() {
        return Ok(Vec::new());
    }
    // A `behind-gateway` entry some `direct` verifier's `requires_gateway` names is reachable only
    // through that pairing - `InboundGate::from_verifiers_with_outbound` never routes it on its own
    // issuer. Mounting its path here anyway would advertise a live `/mcp` route the gate refuses
    // everything sent to, which is the "dead mount" `github.com/telekom/sutura#2089` review flagged.
    let required_targets = state
        .settings()
        .security()
        .inbound()
        .iter()
        .filter_map(sutura_config::InboundVerifier::requires_gateway)
        .collect::<std::collections::BTreeSet<_>>();
    let mut paths = state
        .settings()
        .security()
        .inbound()
        .iter()
        .filter(|verifier| !required_targets.contains(verifier.id()))
        .map(|verifier| verifier.path().clone())
        .collect::<std::collections::BTreeSet<_>>();
    if paths.is_empty() {
        paths.insert(sutura_config::McpPath::conventional());
    }
    paths
        .into_iter()
        .map(|path| {
            agent::mount_at(
                state.surface(),
                state.settings(),
                state.admission().clone(),
                sutura_http::SpendHeadroomPush::of(state),
                path,
            )
        })
        .collect()
}

/// Leg 1, for a deployment that declared one.
///
/// **`None` is a posture and not a gap, but only on a `single-user` deployment over no impersonating
/// source.** That is the single-player shape `docs/adr/0008` part 5a calls first-class; any other
/// deployment with no `security.inbound` block is refused here by
/// `Settings::query_surface_refusals`, before the listener opens. `sutura_config` refuses a block
/// that does not say which mode, so there is no third answer here.
///
/// The key set is read on this line, before the listener opens. What that buys is the difference
/// between a process that does not start and a process that starts and authenticates nobody.
fn inbound_gate(settings: &Settings) -> Result<Option<sutura_http::InboundGate>, String> {
    if settings.security().inbound().is_empty() {
        let refusals = settings.query_surface_refusals();
        return if refusals.is_empty() {
            Ok(None)
        } else {
            Err(flatten(sutura_config::SettingsError::NotFitToServe { refusals }))
        };
    }
    let outbound = crate::sources::resolve_outbound_anchors(settings)?;
    let gate = sutura_http::InboundGate::from_verifiers_with_outbound(settings.security().inbound(), outbound.as_ref())
        .map_err(flatten)?;
    if gate.is_some() {
        tracing::info!(
            verifiers = settings.security().inbound().len(),
            "leg 1 is armed: JWT key sets were read; Google access tokens use bounded tokeninfo requests"
        );
    }
    Ok(gate)
}

/// Gives the blocking pool what is left of the grace period, and then stops waiting.
///
/// **Dropping a `tokio` runtime waits for every blocking task, without a bound.** That is the hole
/// this closes, and it is the same hole the query handler's slot is about from the other side: a
/// started `spawn_blocking` task cannot be aborted, so a question still running when the process is
/// asked to stop keeps the runtime's `Drop` waiting for it - however long it takes, and whatever the
/// connection drain already spent. So a process with a fifteen second grace period could be killed
/// by its orchestrator mid-answer while looking, in its own log, like it had drained cleanly.
///
/// `shutdown_timeout` is the bound. What it guarantees is the *wait*: a blocking task still running
/// when it expires is left running and the runtime stops waiting, which means the process gets to
/// exit on its own terms - it does not mean the query was cancelled, because nothing can cancel it.
///
/// The budget is what the drain did not spend, not another full grace period. See
/// `Shutdown::remaining_grace`: the number an operator wrote was chosen against their
/// orchestrator's kill timer, and spending it twice is being killed anyway.
fn stop(runtime: tokio::runtime::Runtime, stopping: &Shutdown) {
    let left = stopping.remaining_grace();
    tracing::info!(
        // Milliseconds, and not seconds like every other bound in this process: this one is a
        // REMAINDER, so whole seconds truncate a four second budget that a fast drain barely
        // touched to "3" and read like a second went missing.
        blocking_wait_ms = left.as_millis(),
        grace_seconds = stopping.grace_period().as_secs(),
        "waiting out what is left of the grace period for questions already executing"
    );
    runtime.shutdown_timeout(left);
    tracing::info!("stopped");
}

/// Spawns the signal listener and serves until it fires.
///
/// `catalogs`/`refreshing`/`coverage`/`skips`/`refresh_every` are here rather than read from
/// `serve.rs`'s own boot section for `#975`'s reason: `refresh::drive` starts a `tokio::spawn`
/// poll, which needs the runtime `run` has not yet built at that point in the sync boot code -
/// this function is the first place one is running.
async fn serve_until_stopped(
    router: axum::Router,
    socket: nodes::Socket,
    material: Option<TlsMaterial>,
    inbound: Option<Arc<sutura_http::InboundGate>>,
    stopping: Shutdown,
    catalogs: crate::catalog::OpenedCatalogs,
    refreshing: Serving,
    coverage: sutura_runtime::Gauge,
    skips: sutura_runtime::Gauge,
    refresh_every: Option<std::time::Duration>,
) -> Result<(), String> {
    refresh::drive(catalogs, refreshing, coverage, skips, refresh_every);
    // Detached on purpose: the task's only job is to translate the first signal into the shared
    // flag, and `serve` below is what waits on it. Joining it would mean waiting for a signal that
    // may never arrive. `listen` registers the handlers as it is called, so before the listener
    // below opens - `github.com/telekom/sutura#1706` is what registering on the task's first poll
    // cost.
    drop(tokio::spawn(shutdown::listen(stopping.clone())));
    // Armed HERE and not where the gate was built, for the reason the TLS renewal watch is: the gate
    // is built before the runtime exists, and a `tokio::spawn` on that side would panic. What it buys
    // is a bound on how long a REVOKED key keeps verifying while nothing is being asked - the gate's
    // own age check covers the case where requests are arriving.
    if let Some(gate) = inbound {
        gate.watch_keys_until_shutdown(&stopping);
    }
    nodes::serve_as_configured(router, socket, stopping, material).await
}

/// The adapter(s) this process opened its sources with, and everything the next step needs from
/// them.
///
/// **One variant per LINKED adapter, and the enum is here rather than in `sutura-app` for the reason
/// that crate's `warehouses` module states: which adapters a process holds is a property of the
/// BUILD.** `sutura_app::Warehouses<W>` is generic in one `W`, so the single-kind variants are each
/// a single-kind registry - the choice of which one got built, made once, at the one place that can
/// see both the declarations and the link.
///
/// **[`Self::Mixed`] is `telekom/sutura#112`'s closed enum, and it is what makes the single-kind
/// variants a fast path rather than the whole decision.** `open_engine` still takes them when every
/// declared source shares a kind - no erasure, no `crate::serve::kind::AnyWarehouse` in the type -
/// and reaches for [`Self::Mixed`] the moment more than one of `kind::group_by_kind`'s groups
/// is non-empty. A catalog whose models sit on a `files` source AND a `bigquery` source now opens
/// both, instead of the startup refusal this comment used to describe.
pub(crate) enum OpenedSources {
    /// The in-process engine over directories of files.
    Files(files::Opened),
    /// A `BigQuery` dataset per source, reached through the ADBC driver.
    ///
    /// Nothing is attached, so there is no table set beside it - see the note at the call site of
    /// [`sutura_app::preflight::refuse_unattached`], which states what that costs.
    #[cfg(feature = "bigquery")]
    BigQuery(sutura_app::Warehouses<BigQuerySource>),
    /// A `PostgreSQL` connection per source, reached over the declared channel.
    ///
    /// Nothing is attached - the tables live in the database - so like `BigQuery` there is no table
    /// set beside it. The channel (plaintext on a local host, or TLS over the declared anchors) is
    /// resolved when the engine opens, so a TLS refusal stops the process before the listener binds.
    #[cfg(feature = "postgres")]
    Postgres(sutura_app::Warehouses<PostgresSource>),
    /// A `ClickHouse` database per source, reached over its HTTP interface.
    ///
    /// Nothing is attached - the tables live in the database - so like `Postgres` there is no table
    /// set beside it. The channel is resolved when the engine opens, so a TLS refusal stops the
    /// process before the listener binds.
    #[cfg(feature = "clickhouse")]
    ClickHouse(sutura_app::Warehouses<ClickHouseSource>),
    /// An Oracle database per source, dialled over TLS verified against the declared anchors, with
    /// a listener redirect refused (see `crate::oracle`). Nothing is attached.
    #[cfg(feature = "oracle")]
    Oracle(sutura_app::Warehouses<OracleSource>),
    /// A local `DuckDB` database file per source, opened read-only. Nothing is attached.
    #[cfg(feature = "duckdb")]
    Duckdb(sutura_app::Warehouses<DuckdbSource>),
    /// A Cube deployment per source, reached over its REST API with the declared token. Nothing is
    /// attached.
    #[cfg(feature = "cube")]
    Cube(sutura_app::Warehouses<CubeSource>),
    /// A Foundry ontology SQL connection per source, reached over its synchronous Arrow API.
    #[cfg(feature = "foundry")]
    Foundry(sutura_app::Warehouses<FoundrySource>),
    /// More than one kind, erased behind [`kind::AnyWarehouse`] - unconditional, so a build with
    /// neither optional feature still refuses a genuinely mixed catalog by naming the missing
    /// feature rather than never reaching that arm.
    Mixed(kind::Mixed),
}

/// A `ClickHouse` source as this binary composes it, re-exported from the ONE place it is named.
///
/// `crate::clickhouse` holds the alias and the build, shared with `crate::sources`' own composition
/// root - so `super::ClickHouseSource` reads the same in this module tree as `PostgresSource` does
/// while there is still exactly one definition. See that module's header for why the adapter stays
/// generic over its transport and only this alias pins one.
#[cfg(feature = "clickhouse")]
pub(crate) use crate::clickhouse::ClickHouseSource;

/// An Oracle source as this binary composes it: the adapter itself, which carries no transport
/// generic to pin. Named for `ClickHouseSource`'s reason - it appears in a registry type, a
/// `Warehouse` bound and a constructor's return.
#[cfg(feature = "oracle")]
pub(crate) type OracleSource = sutura_exec_oracle::OracleWarehouse;

/// A Cube source as this binary composes it, re-exported from the ONE place it is named - `crate::cube`.
#[cfg(feature = "cube")]
pub(crate) use crate::cube::CubeSource;

/// A Foundry source as this binary composes it, named once for registry and dispatch types.
#[cfg(feature = "foundry")]
pub(crate) use crate::foundry::FoundrySource;

/// A `DuckDB` source as this binary composes it, named for `OracleSource`'s reason.
#[cfg(feature = "duckdb")]
pub(crate) type DuckdbSource = sutura_exec_duckdb::DuckDbWarehouse;

/// A `Postgres` source as this binary composes it - `crate::postgres`'s, named here for this
/// root's registry types.
#[cfg(feature = "postgres")]
pub(crate) type PostgresSource = crate::postgres::PostgresSource;

/// A `BigQuery` source as this binary composes it: the adapter, over the ADBC driver.
///
/// Named once because it appears in a registry type, a `Warehouse` bound and a constructor's return.
/// TWO layers now and not three: the credential layer the `wire` half carried is gone - the driver
/// authenticates itself - so the composition is the adapter over the one reachable transport.
#[cfg(feature = "bigquery")]
pub(crate) type BigQuerySource = sutura_exec_bigquery::BigQueryWarehouse<sutura_exec_bigquery::adbc::AdbcBigQuery>;

/// The started service, with the adapter it was built over erased.///
/// Named because `Result<Arc<dyn Surface>, String>` is over the `type_complexity` threshold this
/// workspace tightened - the same reason `sutura_exec_bigquery`'s `Mapped` exists - and because the
/// erasure is the thing worth naming: what the transport takes is a trait object, so which adapter
/// answered stops being visible in a type exactly here.
type Serving = Arc<dyn Surface>;

/// The pre-flight a refreshed bundle must pass before it is served: the checks boot ran over the
/// first one, run again over the next, with the same functions and the same refusal text.
///
/// **A service started with this refuses a bundle that would answer from a table this process does
/// not hold**, instead of storing it and failing the first question against the new model. Which
/// checks apply is what boot decided per arm: `attached` is the table set a `files` engine was
/// opened with ([`sutura_app::preflight::refuse_unattached`]), `asks_data_systems` is the table
/// listing a `bigquery` registry or a mix is asked ([`boot::refuse_absent_tables`]). `None` for an arm
/// boot ran neither for.
///
/// **A new model on a `files` source is therefore refused until restart**: its table was not
/// attached when the engine opened.
fn adoption_gate<W>(
    attached: Option<std::collections::BTreeSet<sutura_domain::model::TableName>>,
    asks_data_systems: bool,
) -> Option<sutura_app::surface::AdoptionGate<W>>
where
    W: sutura_domain::warehouse::Warehouse + 'static,
{
    if attached.is_none() && !asks_data_systems {
        return None;
    }
    Some(Box::new(move |next, engines| {
        if asks_data_systems {
            boot::refuse_absent_tables(next, engines)?;
        }
        if let Some(attached) = &attached {
            sutura_app::preflight::refuse_unattached(&sutura_app::preflight::served_tables(next), attached)?;
        }
        Ok(())
    }))
}

/// Starts the engine and registers one file per model, returning what it attached.
///
/// The engine reads the files itself, so there is no database to create and nothing to keep in step
/// with them. Parquet is preferred over CSV where both are present, because it carries its own types
/// and a CSV has to be sniffed.
///
/// The set of tables comes back with the engine because it is evidence rather than bookkeeping: it is
/// what [`sutura_app::preflight::refuse_unattached`] compares the SERVED bundle against, and the two bundles are two loads.
///
/// **`with_worker_threads` and not `new`, and that is the whole of what `runtime.engine_worker_threads`
/// does.** The engine drives its own runtime and every request `block_on`s it from a blocking-pool
/// thread, so a single-threaded one is a ceiling every concurrent question shares - measured flat at
/// one caller's throughput however many are asking. The command-line tool keeps `new`: it answers one
/// question and exits. See `DataFusionWarehouse::with_worker_threads` for the numbers.
///
/// **It also hands over `runtime.working_set_max_bytes`**, which is what stops the engine installing
/// its unbounded memory pool - and under `panic = "abort"` an unbounded pool makes a large enough join
/// process death for every caller in flight rather than a refusal for the one who asked. The whole
/// group is taken rather than two of its values, because a third bound would otherwise mean a third
/// parameter here.
fn open_engine(
    pinned: &PinnedDefinitions,
    registry: &sutura_config::SourceRegistry,
    runtime: sutura_config::RuntimeSettings,
    request_timeout: sutura_config::RequestTimeout,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<OpenedSources, String> {
    let declared = sutura_app::sources(pinned);
    if declared.is_empty() {
        return Err(String::from("this catalog declares no models, so there is nothing to open"));
    }
    open_named(&declared, pinned, registry, runtime, request_timeout, outbound)
}

/// [`open_engine`] over `declared`, the sources of `pinned` to open, which is not empty.
fn open_named(
    declared: &[&SourceName],
    pinned: &PinnedDefinitions,
    registry: &sutura_config::SourceRegistry,
    runtime: sutura_config::RuntimeSettings,
    request_timeout: sutura_config::RequestTimeout,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<OpenedSources, String> {
    // Before the engines are built, and the order is the classic one: the cheap check that reads the
    // parsed tree runs before the expensive one that starts a runtime and a memory pool. It also puts
    // the more actionable message first - an anchor with no identity to run it as names the metric.
    boot::refuse_unverifiable_anchors(pinned, registry)?;
    // **Sorted into its kind, and then a fast path or the mix.** `sutura_config::SourceKind`'s
    // vocabulary is separate from the set of adapters a given binary LINKED - the vocabulary is
    // the repository's and the link is this file's - so `kind::group_by_kind` is exhaustive with
    // no wildcard arm, and a third kind is a compile error there rather than a case that falls
    // through. Every declared source sharing one kind takes the ORIGINAL single-registry path -
    // no erasure, no `kind::AnyWarehouse` anywhere in the type - and [`kind::open_mixed`] is
    // reached only once more than one group is non-empty.
    let grouped = kind::group_by_kind(declared, registry)?;
    files::refuse_object_store_models(pinned, &grouped)?;
    match (
        grouped.files.is_empty(),
        grouped.bigquery.is_empty(),
        grouped.postgres.is_empty(),
        grouped.clickhouse.is_empty(),
        grouped.oracle.is_empty(),
        grouped.duckdb.is_empty(),
        grouped.cube.is_empty(),
        grouped.node.is_empty(),
        grouped.foundry.is_empty(),
    ) {
        (false, true, true, true, true, true, true, true, true) => {
            files::open_files(pinned, &grouped.files, registry, runtime).map(OpenedSources::Files)
        }
        (true, false, true, true, true, true, true, true, true) => {
            bigquery::open_bigquery(&grouped.bigquery, registry, request_timeout, outbound)
        }
        (true, true, false, true, true, true, true, true, true) => postgres::open_postgres(&grouped.postgres, registry),
        (true, true, true, false, true, true, true, true, true) => {
            clickhouse::open_clickhouse(&grouped.clickhouse, registry, runtime)
        }
        (true, true, true, true, false, true, true, true, true) => {
            oracle::open_oracle(&grouped.oracle, pinned, registry, runtime)
        }
        (true, true, true, true, true, false, true, true, true) => duckdb::open_duckdb(&grouped.duckdb, registry, runtime),
        (true, true, true, true, true, true, false, true, true) => cube::open_cube(&grouped.cube, registry, outbound),
        (true, true, true, true, true, true, true, true, false) => {
            foundry::open_foundry(&grouped.foundry, registry, outbound, runtime)
        }
        // A `node` group always opens in the mix: it runs legs of a federated answer only.
        // Unreachable: `declared` is non-empty (checked above) and every entry falls into exactly
        // one of the groups, so this arm can only be reached if nothing ran - which cannot happen.
        // Written as a fallback rather than an unwrap the workspace denies.
        (true, true, true, true, true, true, true, true, true) => {
            Err(String::from("this catalog declares no models, so there is nothing to open"))
        }
        _ => kind::open_mixed(&grouped, pinned, registry, runtime, request_timeout, outbound).map(OpenedSources::Mixed),
    }
}

/// The declaration for one source the catalog names, or a refusal saying what is missing.
///
/// Two refusals, and they are two facts rather than one: a source with no entry is a deployment that
/// never said where that data system is, and a source declared shared with nobody's acknowledgement is
/// a deployment `Settings::refusals` already refused. The second is unreachable through
/// `Settings::load` and is written out anyway - `sutura_config::ConfiguredSource::identity` returns an
/// `Option` precisely so a root cannot read the absence as permission, and treating it as such here
/// would be the hole that accessor exists to keep open to review.
fn configured_source<'registry>(
    source: &SourceName,
    registry: &'registry sutura_config::SourceRegistry,
) -> Result<&'registry sutura_config::ConfiguredSource, String> {
    let configured = registry.get(source).ok_or_else(|| {
        format!(
            "this catalog reads from {source}, and no `sources.{source}` entry declares where that \
             data system is or which identity a query reaches it as. Declare it, or remove the models \
             that name it"
        )
    })?;
    if configured.identity().is_none() {
        return Err(format!(
            "`sources.{source}` is `shared-service-user` in a multi-user deployment and carries no \
             acknowledgement, so there is no declared identity to serve it under"
        ));
    }
    Ok(configured)
}

/// A typed error and every cause beneath it, one per line.
///
/// Written out rather than relying on `Display`, which prints the outermost message and stops. The
/// causes are where the useful part is: "the configuration sources could not be read" is a category,
/// and its source is the key.
fn flatten(error: impl core::error::Error) -> String {
    let mut out = error.to_string();
    let mut cursor = error.source();
    while let Some(cause) = cursor {
        out.push_str("\n  caused by: ");
        out.push_str(&cause.to_string());
        cursor = cause.source();
    }
    out
}

/// The startup refusals, in their own file.
///
/// **Moved here by the file-length gate**, not by a change of mind about where a composition root's
/// tests live: this file crossed 1000 lines when the source registry landed, and `cargo xtask
/// max-lines` fails rather than warning. `devco/max-lines-ignore` cannot exempt anything under
/// `crates/`, which is the rule working as intended - the answer to a long file is to split it, not to
/// shorten the fix that made it long.
#[cfg(test)]
mod tests;
