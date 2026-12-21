//! What every handler is handed.
//!
//! Each field is cheap to clone, so cloning the state per connection is a few pointer bumps: the
//! [`Surface`] the question goes to, the [`Settings`] the token gate and assembled router were built
//! from, the [`Admission`] bound the query handler takes a slot from, the metrics registry with the
//! transport handles that write it, and an optional inbound identity gate. See
//! [`ServiceState::new`] for why the registry is built here and frozen at construction.
//!
//! The settings are kept rather than read once at assembly time because the token gate needs them
//! per request. Nothing else does - the layers were all decided at startup - and that is
//! deliberate: a value a handler can read is a value a handler can branch on, and the posture
//! decisions in this service are supposed to be settled before the first request arrives.
//!
//! # The admission bound is TAKEN, and it used to be built here
//!
//! **`telekom/sutura#340`, and the sentence this section replaced is the defect.** It read *the
//! only place that can be true without a second constructor argument is beside the settings it is
//! derived from*, and it was wrong in the way that matters: `Admission::from_settings` inside
//! [`ServiceState::new`] made a second `ServiceState` a second permit set, and a process serving
//! this transport beside another would have held two semaphores each reporting a limit the other
//! can exceed. `sutura_runtime::admission`'s own module documentation calls that shape not-a-bound
//! and says the composition root builds one - and nothing held it.
//!
//! So the bound arrives as an argument. Three consequences worth naming, because the argument for
//! deriving it was that a caller can forget a bound:
//!
//! * **It cannot be forgotten**: the parameter has no default and no `Option`, so a state built
//!   without one does not compile - the same shape `sutura_app::surface::LocalService::start`
//!   gives its audit sink.
//! * **It can be SHARED**: one `Admission` handed to two states is one permit set, which is what
//!   makes the number a bound on the process rather than on a router.
//! * **A composition root builds exactly one**, held by `cargo xtask check-one-bound` in
//!   `just hygiene` rather than by this comment. That gate would fail this crate for building one
//!   at all.
//!
//! `Clone` on this type shares that bound rather than duplicating it, because the field is an
//! `Admission` whose own `Clone` shares one permit set. That is the property the whole control
//! rests on, and it is the one a future field here must not break.

use std::sync::Arc;

use sutura_config::Settings;
use sutura_runtime::{Admission, Counter, Gauge, Registry, RegistryBuilder};

#[cfg(any(feature = "agent", feature = "flight", feature = "worker"))]
use crate::router::Ungoverned;
use crate::surface::Surface;

/// The request state.
#[derive(Clone)]
pub struct ServiceState {
    surface: Arc<dyn Surface>,
    settings: Arc<Settings>,
    admission: Admission,
    /// This state's metrics registry and the transport handles that write it.
    ///
    /// Built once per state by [`ServiceState::new`], which is the one place that has both the
    /// settings and the served bundle; the `/metrics` route renders it and every handler observes
    /// through the handles. The series set is frozen at construction, so a scrape reads atomics and
    /// fixed strings and takes no lock.
    registry: Arc<Registry>,
    metrics: crate::metrics::Metrics,
    /// `sutura_catalog_metrics`: set from the served bundle at construction and again by whoever
    /// swaps that bundle ([`Self::catalog_coverage`]), so the series follows what is served.
    catalog_coverage: Gauge,
    /// `sutura_catalog_skips_total`: the total entry count of [`Surface::catalog_status`] at
    /// construction, and again by whoever re-reads the catalog ([`Self::catalog_skips`]) -
    /// `github.com/telekom/sutura#2138` part d. One unlabeled gauge rather than a series keyed by
    /// `SkipReason::code()`: ADR 0015 Decision 3 requires a CLOSED `&'static [Label]` set, and a
    /// skip reason is an adapter-internal detail, not a stable label set this crate could declare
    /// closed on every adapter's behalf.
    catalog_skips: Gauge,
    /// `sutura_spend_headroom_bytes` and `sutura_spend_bytes_total` - registered only when this
    /// deployment's surface reports a headroom value at all, i.e. only when
    /// `governance.per_replica_spend_ceiling` is configured; both series exist under the one
    /// condition, so the field carries them as one pair.
    ///
    /// **`None` here means the series do not exist**, not that they read zero - the same "absent
    /// rather than zero" discipline `docs/adr/0015` already applies to the engine memory pool
    /// series: a spend ceiling nobody configured is unlimited, and a zero-forever gauge would read
    /// as a deployment permanently one byte from refusing everything. Updated from the `POST
    /// /v1/query` route after every call it answers, never from `/metrics` itself - Decision 1 of
    /// that record is why the scrape handler's own state carries no [`crate::surface::Surface`] to
    /// poll.
    ///
    /// **Pushed from the served agent surface via the mount the composition root attaches.**
    /// `sutura-mcp` answers through the same `Surface::answer` and charges the same ledger, but it
    /// carries no dependency on this crate - and must not, since a transport does not link another
    /// transport - so nothing on that path can reach this field directly, and the agent surface
    /// pushes through its own `SpendHeadroomPush` handle rather than through
    /// [`Self::record_spend_headroom`]. `docs/adr/0015`'s
    /// amendment records that constraint as the reason the push had to be done this way: the
    /// composition root (`sutura-cli/src/serve::agent_mount`) hands a handle to this gauge across
    /// that boundary into the `Serving` wrapper it builds around the agent transport, so both
    /// surfaces drive one `sutura_spend_headroom_bytes` series rather than two that disagree.
    ///
    /// **The handoff is required by a type, not by the composition root remembering it.** The only
    /// route to the handle is [`SpendHeadroomPush::of`], and [`AgentMount::new`] cannot be called
    /// without a [`SpendHeadroomPush`] - so a mount attached with no handle is a mount whose caller
    /// wrote [`SpendHeadroomPush::NoCeilingConfigured`] on purpose, and
    /// `crate::router::agent_subtree` refuses to assemble that against a state which registered
    /// the series.
    ///
    /// The pair is the gauge and the `sutura_spend_bytes_total` counter, registered under the SAME
    /// condition - only when `governance.per_replica_spend_ceiling` is configured, and for the
    /// same "absent rather than zero" reason: a deployment that configured no ceiling is
    /// unlimited, and a spend total forever pinned at zero would read as a budget that had been
    /// spent to its own ceiling and never moved again. A **counter, not a second gauge**, and that
    /// is the whole point of it existing beside the headroom gauge: the gauge returns to its full
    /// value on every window reset and every restart, so `sum()` over N replicas is
    /// `N × ceiling − total_spend` and moves whenever the replica count does - a restart is
    /// indistinguishable from spend being refunded. The counter only ever grows, so
    /// `sum(rate(...))` is correct across restarts and across a changing replica count -
    /// `docs/adr/0030`'s first amendment records the 2026-09-18 owner decision the global view
    /// comes from: aggregation in the monitoring system, never enforcement - enforcement stays
    /// per-replica, unchanged by this series.
    ///
    /// **Limit both series share: on every deployment that can boot with a ceiling today, the
    /// counter reads 0 forever.** A ledger charges a `None` estimate nothing, and the adapters
    /// that can boot under the ceiling cannot price a dry run - a `bigquery` source beside it is
    /// refused at boot (`NotFitToServe::UnpricedSourceUnderSpendCeiling`), `DuckDB` and Postgres
    /// answer `PreFlight::Accepted { estimated_bytes: None }`, `ClickHouse` and Oracle take the
    /// port's default `PreFlight::NotAsked` - so `sum(rate(sutura_spend_bytes_total[5m]))` is 0
    /// and a dashboard cannot tell that from "nothing was spent". `docs/adr/0030`'s amendment
    /// states the same sentence.
    spend_headroom: Option<(Gauge, Counter)>,
    ///
    /// **Attached by a builder rather than taken by [`ServiceState::new`]**, and the reason is that
    /// building it reads a file: a `new` that could not fail would have to swallow an unreadable key
    /// set or read it lazily on the first request, and both turn a refusal to start into a deployment
    /// that authenticates nobody. What keeps the builder from being forgettable is not discipline -
    /// `crate::router::assemble` refuses to build a router whose settings declare an inbound identity
    /// and whose state carries no gate.
    inbound: Option<Arc<crate::inbound::InboundGate>>,
    ///
    /// **The mounted agent transport, attached by a builder like [`ServiceState::with_inbound_identity`].**
    /// Only present when the composition root both compiled the `agent` feature and read
    /// `server.agent_surface.enabled: true`. It is carried OPAQUELY - this crate must not name
    /// `sutura_mcp`'s types (a transport never links another transport), so the transport arrives
    /// already boxed into [`AgentMount`] and this crate only has to nest it behind the same
    /// `establish_asked`/`inbound_layered` layers the versioned surface runs behind. `crate::router`
    /// refuses to assemble when this is `Some` and no `security.inbound` gateway was attached.
    #[cfg(feature = "agent")]
    agent: Vec<AgentMount>,
    /// The mounted Flight transport, attached by a builder the same way the agent one is.
    ///
    /// Unlike the agent surface, this crate IS permitted to name `sutura_flight`'s types directly -
    /// `FlightMount` wraps a concrete `tower::Service` rather than boxing it, because the mount
    /// still only runs behind the ordinary `nest_service`-plus-layers shape every other ungoverned
    /// mount does.
    #[cfg(feature = "flight")]
    flight: Option<FlightMount>,
    /// The mounted worker transport, attached the same way.
    #[cfg(feature = "worker")]
    worker: Option<WorkerMount>,
    /// Where each request's job-label id is drawn from: the OS source, except in a test of a host
    /// that will not supply one.
    entropy: crate::correlation::Draw,
}

/// The mounted agent transport, boxed so `sutura-http` can hold and nest it without naming the
/// `sutura-mcp` type a transport crate composes.
///
/// Built by the composition root from `sutura_mcp::http::service`. It is kept as an [`Ungoverned`]
/// value rather than a bare `axum::Router` (the transport nested at the router's own root, `Router`
/// rather than tower's `BoxCloneService` for the reason [`Self::new`] states) so the path
/// [`Ungoverned::mount`] was given travels with the router end to end - this type never unfuses the
/// two, so `crate::router::agent_subtree` cannot re-record the mount under a different literal path
/// than the one the transport actually answers on.
#[cfg(feature = "agent")]
#[derive(Clone)]
pub struct AgentMount {
    mount: Ungoverned,
    path: sutura_config::McpPath,
    /// Which `sutura_spend_headroom_bytes` gauge and `sutura_spend_bytes_total` counter the
    /// mounted transport pushes onto.
    ///
    /// Taken by [`Self::new`] and read by `crate::router::agent_subtree`, which refuses to
    /// assemble a mount whose declaration disagrees with the state it is attached to. The
    /// transport itself never reads this - the push happens in the composition root's own wrapper
    /// around the service, one crate out - so what rides here is the DECLARATION, and its whole job
    /// is to be checked against [`ServiceState`]'s own registration.
    spend: SpendHeadroomPush,
}

/// Where the served agent surface pushes this replica's spend headroom.
///
/// **A two-variant declaration rather than an `Option<Gauge>`, because at a call site an `Option`
/// makes forgetting and deciding look identical.** The same shape
/// `sutura_domain::source::ImpersonationCapability` uses for the same reason: the absence is a
/// variant with a name, so a deployment that genuinely has no ceiling says so and a caller that
/// simply did not think about it cannot compile.
///
/// **And the gauge is the state's own, held by the type rather than by the caller's care.**
/// [`Self::ThisReplicasGauge`] carries a [`ReplicaSpendGauge`], whose only constructor is
/// [`Self::of`] - so "this is the series `POST /v1/query` writes" is what an instance means, not
/// merely "someone chose a gauge". [`Self::gauge`] hands an `Option` back out, which is not the
/// `Option` this type replaces: the push site must branch, and that is the one place that should.
#[cfg(feature = "agent")]
#[derive(Debug, Clone)]
pub enum SpendHeadroomPush {
    /// The `sutura_spend_headroom_bytes` gauge and the `sutura_spend_bytes_total` counter
    /// [`ServiceState::new`] registered for this replica - one declaration carrying both, since
    /// the two series exist under one registration condition and the agent surface pushes both.
    ThisReplicasGauge(ReplicaSpendGauge),
    /// There is no such series, because `governance.per_replica_spend_ceiling` is not configured.
    ///
    /// Saying so explicitly is the point of the declaration - an unconfigured ceiling is unlimited
    /// rather than zero (see [`ServiceState`]'s `spend_headroom` field), so "nobody pushed
    /// anything" and "there is nothing to push" have to be different values or the second one is
    /// indistinguishable from the first.
    NoCeilingConfigured,
}

/// This replica's `sutura_spend_headroom_bytes` gauge and its `sutura_spend_bytes_total` counter,
/// obtainable only from the [`ServiceState`] that registered them.
///
/// **Only [`SpendHeadroomPush::of`] can make one, which is the whole point of the type existing.**
/// A [`Gauge`] cannot be constructed outside `sutura_runtime`'s registry, but any caller holding a
/// `RegistryBuilder` can mint an unrelated one - and a declaration carrying that would typecheck
/// while pushing onto a series no scrape of this deployment renders. A private field closes it.
/// It carries the gauge and this replica's `sutura_spend_bytes_total` counter together: the two
/// series are registered under one condition by [`ServiceState::new`], so one declaration carries
/// both handles and the agent surface pushes both through the one `SpendHeadroomPush`.
///
/// The fence names the error code (`E0423`, a tuple struct with private fields) rather than a bare
/// `compile_fail`, so a change that made this fail for the WRONG reason - a rename, an unrelated
/// syntax error - would itself fail to compile:
///
/// ```compile_fail,E0423
/// fn _unrelated(gauge: sutura_runtime::Gauge, counter: sutura_runtime::Counter) -> sutura_http::ReplicaSpendGauge {
///     sutura_http::ReplicaSpendGauge(gauge, counter)
/// }
/// ```
///
/// Both arguments are correctly typed - the fence's only defect is that the fields are private, so
/// the E0423 it names is the error it fails for and not an ill-typed construction a code pin was
/// holding up.
///
/// The compiling twin, so the failure above is the privacy error it claims to be and not an
/// unresolved path: the same path, in the same crate, named rather than constructed.
///
/// ```
/// fn _reachable(_: sutura_http::ReplicaSpendGauge) {}
/// ```
///
/// The limit: this holds that the gauge came from *a* [`ServiceState`], not from the one the mount
/// is attached to. Two states in one process could cross their gauges, and what catches that is the
/// assembly refusal `crate::router::agent_subtree` raises on a declaration whose presence
/// disagrees with the attaching state's own registration - a presence check, not gauge identity.
#[cfg(feature = "agent")]
#[derive(Debug, Clone)]
pub struct ReplicaSpendGauge(Gauge, Counter);

#[cfg(feature = "agent")]
impl SpendHeadroomPush {
    /// This state's own declaration, whichever of the two it is.
    ///
    /// The only route to [`Self::ThisReplicasGauge`]. `Gauge` shares its storage by `Arc`, so the
    /// state and every holder of the returned declaration observe one series.
    #[must_use]
    pub fn of(state: &ServiceState) -> Self {
        state
            .spend_headroom
            .as_ref()
            .map_or(Self::NoCeilingConfigured, |(gauge, counter)| {
                Self::ThisReplicasGauge(ReplicaSpendGauge(gauge.clone(), counter.clone()))
            })
    }

    /// The gauge to push onto, or `None` where this deployment has no ceiling at all.
    ///
    /// For the push site, which has to branch: a `None` reading leaves the gauge untouched rather
    /// than fabricating zero, and where there is no gauge there is nothing to leave untouched.
    /// The counter does not need its own getter - the push site reads the total off the surface
    /// and hands it to [`Self::push_spend_total`].
    #[inline]
    #[must_use]
    pub const fn gauge(&self) -> Option<&Gauge> {
        match self {
            Self::ThisReplicasGauge(ReplicaSpendGauge(gauge, _)) => Some(gauge),
            Self::NoCeilingConfigured => None,
        }
    }

    /// Raises this replica's `sutura_spend_bytes_total` counter to `total`, where the deployment
    /// registered one.
    ///
    /// For the agent push site, after the same answered call: `/mcp` answers through the same
    /// [`crate::surface::Surface`] and charges the same ledger as `POST /v1/query`, so the counter
    /// the HTTP route writes has to move from here too or it freezes at its boot reading while the
    /// agent surface drains the ledger - the exact stale-series lie `AgentMount::new`'s required
    /// declaration exists to close for the gauge. `None` (no ceiling configured) is not a
    /// fabrication site: the unconfigured total is absent rather than zero, the same discipline
    /// the gauge's own push follows.
    pub fn push_spend_total(&self, total: u64) {
        if let Self::ThisReplicasGauge(ReplicaSpendGauge(_, counter)) = self {
            counter.raise_to(total);
        }
    }
}

#[cfg(feature = "agent")]
impl AgentMount {
    /// Wraps any service `nest_service` can mount, so `sutura-http` never names its concrete type.
    ///
    /// **`spend` is required, and that is the mechanism rather than a parameter.** The mounted
    /// transport answers through the same `Surface` and charges the same ledger as `POST /v1/query`,
    /// so a mount attached with no handle to this replica's `sutura_spend_headroom_bytes` gauge
    /// leaves that series frozen while the ledger drains. [`ServiceState::with_agent_surface`]
    /// cannot ask for it - it takes a mount that is already built - so the requirement sits here,
    /// where the mount is made, and rides inside it from there. Build it with
    /// [`SpendHeadroomPush::of`]; [`SpendHeadroomPush::NoCeilingConfigured`] is the deployment
    /// declaring it genuinely has no ceiling, and `crate::router::agent_subtree` refuses to
    /// assemble that against a state which registered the series.
    ///
    /// The transport is nested at this crate's own `AGENT_MOUNT_PATH` (this builder lives in
    /// `sutura-http`, so it may name it) - `axum::Router::nest_service` panics on the root path and
    /// requires `T::Response: IntoResponse` rather than `Response<Body>`, and the
    /// `StreamableHttpService` a transport crate hands over yields `Response<BoxBody<…>>`, so the
    /// wrapper must not pin the response body. `crate::router` applies the leg 1 and `establish_asked`
    /// layers around this router with [`Ungoverned::layered`]/[`Ungoverned::try_layered`], then
    /// `assemble` merges and records it in one call. Cloning the router shares one underlying
    /// transport the way `sutura_mcp`'s own `StreamableHttpService::clone` does.
    #[must_use]
    pub fn new<S>(service: S, spend: SpendHeadroomPush) -> Self
    where
        S: tower::Service<axum::http::Request<axum::body::Body>, Error = std::convert::Infallible>
            + Clone
            + Send
            + Sync
            + 'static,
        S::Response: axum::response::IntoResponse,
        S::Future: Send + 'static,
    {
        Self::at(service, spend, sutura_config::McpPath::conventional())
    }

    /// Mounts a transport at a parsed literal MCP path.
    #[must_use]
    pub fn at<S>(service: S, spend: SpendHeadroomPush, path: sutura_config::McpPath) -> Self
    where
        S: tower::Service<axum::http::Request<axum::body::Body>, Error = std::convert::Infallible>
            + Clone
            + Send
            + Sync
            + 'static,
        S::Response: axum::response::IntoResponse,
        S::Future: Send + 'static,
    {
        Self {
            mount: Ungoverned::mount(crate::router::ungoverned::MountPath::Agent(path.clone()), service),
            path,
            spend,
        }
    }

    pub(crate) const fn path(&self) -> &sutura_config::McpPath {
        &self.path
    }

    /// What this mount declared about the spend-headroom series, for the assembly check.
    ///
    /// `pub(crate)`: only `crate::router::agent_subtree` reads it, to refuse a declaration that
    /// disagrees with the state the mount is being attached to.
    #[inline]
    pub(crate) const fn spend(&self) -> &SpendHeadroomPush {
        &self.spend
    }

    /// A clone of the fused mount, for `crate::router::agent_subtree` to layer and merge into the
    /// assembly.
    ///
    /// Hands back the whole [`Ungoverned`] value rather than its router, so a caller can only
    /// transform it via [`Ungoverned::layered`]/[`Ungoverned::try_layered`] (which carry `path`
    /// forward untouched) or extract it via [`Ungoverned::merge_into`] (which merges and records in
    /// one call) - there is no accessor here that hands back a bare, re-fusable `Router`.
    /// `axum::Router` clones share one underlying transport, so nesting several routers over one
    /// mount are one mounted transport - the same property `sutura_mcp::http::service`'s own clone
    /// carries.
    pub(crate) fn ungoverned(&self) -> Ungoverned {
        self.mount.clone()
    }
}

/// The mounted Flight transport.
///
/// Unlike [`AgentMount`], carries no spend declaration: the Flight surface charges leg 2's own
/// ledger at the source, not the ledger `POST /v1/query` and `/mcp` share, so there is no gauge
/// mismatch for this mount to disagree with the attaching state about.
#[cfg(feature = "flight")]
#[derive(Clone)]
pub struct FlightMount {
    mount: Ungoverned,
}

#[cfg(feature = "flight")]
impl FlightMount {
    /// Wraps any service `nest_service` can mount, nested at this crate's own `FLIGHT_MOUNT_PATH`.
    ///
    /// Unlike [`AgentMount::new`], this crate may name the wrapped type directly -
    /// `sutura_flight::RemoteLegService` is reached through tonic's own generated
    /// `FlightServiceServer`, which sees its full method path through
    /// `crate::original_uri::RestoreOriginalUri`.
    #[must_use]
    pub fn new<S>(service: S) -> Self
    where
        S: tower::Service<axum::http::Request<axum::body::Body>, Error = std::convert::Infallible>
            + Clone
            + Send
            + Sync
            + 'static,
        S::Response: axum::response::IntoResponse,
        S::Future: Send + 'static,
    {
        Self {
            mount: Ungoverned::mount(
                crate::router::ungoverned::MountPath::Flight,
                crate::original_uri::RestoreOriginalUri::new(service),
            ),
        }
    }

    /// A clone of the fused mount, for `crate::router::flight_subtree` to layer and merge into the
    /// assembly. See [`AgentMount::ungoverned`] for why this hands back the whole [`Ungoverned`]
    /// value rather than a bare router.
    pub(crate) fn ungoverned(&self) -> Ungoverned {
        self.mount.clone()
    }
}

/// The mounted worker transport: the query engine's worker service, opaque to this crate.
///
/// Like [`FlightMount`], no spend declaration: what a worker computes was charged to the caller's
/// ledger on the node that planned the query.
#[cfg(feature = "worker")]
#[derive(Clone)]
pub struct WorkerMount {
    mount: Ungoverned,
}

#[cfg(feature = "worker")]
impl WorkerMount {
    /// Wraps any service `nest_service` can mount, nested at this crate's own `WORKER_MOUNT_PATH`.
    ///
    /// The service sees its full method path through `crate::original_uri::RestoreOriginalUri`, as
    /// [`FlightMount::new`]'s does: a nested gRPC service otherwise sees it with the service name
    /// stripped and answers no method.
    #[must_use]
    pub fn new<S>(service: S) -> Self
    where
        S: tower::Service<axum::http::Request<axum::body::Body>, Error = std::convert::Infallible>
            + Clone
            + Send
            + Sync
            + 'static,
        S::Response: axum::response::IntoResponse,
        S::Future: Send + 'static,
    {
        Self {
            mount: Ungoverned::mount(
                crate::router::ungoverned::MountPath::Worker,
                crate::original_uri::RestoreOriginalUri::new(service),
            ),
        }
    }

    /// A clone of the fused mount, for `crate::router::worker_subtree` to layer and merge.
    pub(crate) fn ungoverned(&self) -> Ungoverned {
        self.mount.clone()
    }
}

impl ServiceState {
    /// Builds the state from a started service and the settings it was started under, which outside
    /// a test fixture only [`crate::ServableSettings::check`] hands out.
    ///
    /// Takes the surface already behind an `Arc`, because the composition root owns it: the same
    /// service may be handed to a second transport later, and this crate must not be the one that
    /// decides there is only ever one.
    ///
    /// **The admission bound is taken and not derived, which is `telekom/sutura#340`.** It is the
    /// same argument as the surface one line above it, one bound further: the permit set belongs to
    /// the process, so the only component that may decide there is one of it is the composition
    /// root. See the module documentation for what deriving it cost.
    ///
    /// **The registry is built here, and it is the one place that can see both halves of it.** The
    /// transport series come from [`crate::metrics::Metrics::install`]; the two deployment-wide
    /// numbers - the engine width and the catalog's governed coverage - come from the settings this
    /// state serves under and the pinned bundle its surface already holds. Registering them together
    /// is what makes `/metrics` show the deployment rather than only its requests, and the builder is
    /// consumed here so no later caller can add a series to a registry a scrape is already reading.
    #[must_use]
    pub fn new(surface: Arc<dyn Surface>, settings: impl Into<crate::ServableSettings>, admission: Admission) -> Self {
        let settings = settings.into().into_shared();
        let mut builder = RegistryBuilder::default();
        let metrics = crate::metrics::Metrics::install(&mut builder);
        // The capacity denominator is a property of this state's bound, not of a question, so it is
        // reported once here rather than on the request path. `sutura_execution_slots_in_use` is the
        // number that moves; this is the number an operator divides it by.
        metrics.set_capacity(admission.bound());
        // `sutura_engine_worker_threads` is the width the engine was opened with - the same value
        // `sutura_serve::open_engine` passed to `with_worker_threads`, read from the settings rather
        // than guessed, because under a CPU quota the machine's own answer is the wrong one.
        let workers = builder.gauge("sutura_engine_worker_threads");
        workers.set(settings.runtime().engine_workers().count() as u64);
        // `sutura_catalog_metrics` is the governed coverage the SERVED bundle carries: the first
        // sample is read here from the bundle the surface already holds - no load, no I/O - and a
        // refresh that swaps the bundle pushes the next through `catalog_coverage`. It is the
        // number a coverage ramp is measured against.
        let catalog_coverage = builder.gauge("sutura_catalog_metrics");
        catalog_coverage.set(surface.definitions().definitions().metrics().len() as u64);
        // `sutura_catalog_skips_total` - the same first-sample discipline as the gauge above: read
        // from the surface's already-held status, no re-load, `github.com/telekom/sutura#2138`
        // part d. A catalog kind that has not overridden `Surface::catalog_status`'s default reads
        // zero here, which is the honest answer for one that tracks no skip at all.
        let catalog_skips = builder.gauge("sutura_catalog_skips_total");
        catalog_skips.set(surface.catalog_status().total() as u64);
        // Registered only when the surface reports SOME headroom right now - which it does
        // exactly when a ceiling is configured, since an unconfigured ledger's own accessor
        // returns `None` unconditionally. A fresh ledger's initial reading is its own ceiling, so
        // this is also the correct first sample rather than a placeholder zero.
        let spend_headroom = surface.spend_headroom_bytes().map(|initial| {
            let gauge = builder.gauge("sutura_spend_headroom_bytes");
            gauge.set(initial);
            gauge
        });
        // Same condition, same first-sample discipline as the gauge above: registered only where a
        // ceiling is configured, and `0` is the correct initial reading here - the untouched
        // total genuinely is zero, unlike the untouched headroom. Kept as one `Option` pair with
        // the gauge rather than a second field: the two series exist under one condition, so a
        // state that has one always has both, and `SpendHeadroomPush::of` hands the pair out as
        // one declaration the agent surface pushes both series through.
        let spend_bytes_total = surface.spent_bytes_total().map(|initial| {
            let counter = builder.counter("sutura_spend_bytes_total");
            counter.raise_to(initial);
            counter
        });
        let spend_headroom = spend_headroom.zip(spend_bytes_total);
        // Registered only where the combiner goes across: the demand the worker pool is sized from.
        if let Some(wanted) = surface.worker_slots_wanted() {
            builder.slots_wanted("sutura_worker_slots_wanted", wanted.clone());
        }
        let registry = Arc::new(builder.build());
        Self {
            surface,
            settings,
            admission,
            registry,
            metrics,
            catalog_coverage,
            catalog_skips,
            spend_headroom,
            inbound: None,
            #[cfg(feature = "agent")]
            agent: Vec::new(),
            #[cfg(feature = "flight")]
            flight: None,
            #[cfg(feature = "worker")]
            worker: None,
            entropy: crate::correlation::from_the_os,
        }
    }

    /// The same state, drawing each request's job-label id from `draw`.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn drawing_from(mut self, draw: crate::correlation::Draw) -> Self {
        self.entropy = draw;
        self
    }

    /// Where each request's job-label id is drawn from; read by `crate::router` alone.
    pub(crate) const fn entropy(&self) -> crate::correlation::Draw {
        self.entropy
    }

    /// The same state, with leg 1 attached.
    ///
    /// Called by the composition root, after it has read the key set the declaration names. A state
    /// whose settings declare an inbound identity and which has not been through this is a state
    /// `crate::router::assemble` refuses.
    #[must_use]
    pub fn with_inbound_identity(mut self, gate: Arc<crate::inbound::InboundGate>) -> Self {
        self.inbound = Some(gate);
        self
    }

    /// The same state, with the agent surface's transport attached.
    ///
    /// Called by the composition root, under the `agent` feature, when the deployment set
    /// `server.agent_surface.enabled: true`. A state carrying a mount on settings whose
    /// `Settings::agent_surface_refusals` is not empty is a state `crate::router::assemble` refuses
    /// (`AgentSurfaceNotFitToServe`), whether or not that switch was set.
    #[cfg(feature = "agent")]
    #[must_use]
    pub fn with_agent_surface(mut self, mount: AgentMount) -> Self {
        self.agent.push(mount);
        self
    }

    /// The mounted agent transport, if this build and deployment carry one.
    ///
    /// Read by `crate::router` to nest it behind the same `establish_asked`/`inbound_layered`
    /// layers the versioned surface runs behind, and to refuse assembly when it is present with no
    /// inbound identity attached. Nothing else may reach the transport.
    #[cfg(feature = "agent")]
    #[inline]
    #[must_use]
    pub fn agent_surface(&self) -> &[AgentMount] {
        &self.agent
    }

    /// The same state, with the Flight surface's transport attached.
    ///
    /// Called by the composition root, under the `flight` feature, when the deployment set
    /// `server.flight_surface.enabled: true`. A state carrying a mount on settings whose
    /// `Settings::flight_surface_refusals` is not empty is a state `crate::router::assemble` refuses
    /// (`FlightSurfaceNotFitToServe`), whether or not that switch was set.
    #[cfg(feature = "flight")]
    #[must_use]
    pub fn with_flight_surface(mut self, mount: FlightMount) -> Self {
        self.flight = Some(mount);
        self
    }

    /// The mounted Flight transport, if this build and deployment carry one.
    ///
    /// Read by `crate::router` to nest it behind the same `establish_asked`/`inbound_layered`
    /// layers the versioned surface runs behind, and to refuse assembly when it is present with no
    /// inbound identity attached.
    #[cfg(feature = "flight")]
    #[inline]
    #[must_use]
    pub const fn flight_surface(&self) -> Option<&FlightMount> {
        self.flight.as_ref()
    }

    /// The same state, with the worker transport attached.
    #[cfg(feature = "worker")]
    #[must_use]
    pub fn with_worker_surface(mut self, mount: WorkerMount) -> Self {
        self.worker = Some(mount);
        self
    }

    /// The mounted worker transport, if this build and deployment carry one.
    #[cfg(feature = "worker")]
    #[inline]
    #[must_use]
    pub const fn worker_surface(&self) -> Option<&WorkerMount> {
        self.worker.as_ref()
    }

    /// Leg 1, if this deployment has it.
    ///
    /// Read by `crate::router` to install the layer, and by nothing else. The accessor is public, so
    /// review rather than the type keeps a handler off the validator; the middleware takes the gate
    /// as its own state rather than reading it back out of this one.
    #[inline]
    #[must_use]
    pub const fn inbound_identity(&self) -> Option<&Arc<crate::inbound::InboundGate>> {
        self.inbound.as_ref()
    }

    /// The service, for a handler that is about to move the call onto the blocking pool.
    #[must_use]
    pub fn surface(&self) -> Arc<dyn Surface> {
        Arc::clone(&self.surface)
    }

    /// The bundle the service is serving at this call, for a handler that only reads it. A handler
    /// that needs one bundle for the whole request calls this once.
    #[must_use]
    pub fn definitions(&self) -> Arc<sutura_domain::pinned::PinnedDefinitions> {
        self.surface.definitions()
    }

    #[inline]
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// This state's metrics registry, shared with its `/metrics` route.
    ///
    /// Handlers observe question outcomes through it; the metrics route renders it. Neither can
    /// mutate the series set at request time. The shipped composition root builds one service state,
    /// but this type does not enforce process-wide ownership: separately constructed states have
    /// separate registries.
    #[inline]
    #[must_use]
    pub fn registry(&self) -> Arc<Registry> {
        Arc::clone(&self.registry)
    }
    /// The `sutura_catalog_metrics` gauge, for the one caller that swaps the served bundle: it sets
    /// the gauge to the new bundle's governed coverage so the series never describes a bundle that is
    /// no longer served. A clone shares the series.
    #[inline]
    #[must_use]
    pub fn catalog_coverage(&self) -> Gauge {
        self.catalog_coverage.clone()
    }

    /// The `sutura_catalog_skips_total` gauge, for the one caller that re-reads the catalog: it sets
    /// the gauge to the re-read's own [`sutura_domain::pinned::CatalogLoadStatus::total`] so the
    /// series follows the status the surface now holds. A clone shares the series.
    #[inline]
    #[must_use]
    pub fn catalog_skips(&self) -> Gauge {
        self.catalog_skips.clone()
    }

    /// The served catalog's current load status - `GET /v1/catalog/status`'s own source,
    /// `github.com/telekom/sutura#2138` part d. Delegates to [`Surface::catalog_status`], so it
    /// reads whatever the composition root or the refresh poll last pushed, never a second load.
    #[must_use]
    pub fn catalog_status(&self) -> sutura_domain::pinned::CatalogLoadStatus {
        self.surface.catalog_status()
    }

    /// Each catalog's own load status, for a `Mixed` deployment - `GET /v1/catalog/status`'s
    /// per-catalog detail, `github.com/telekom/sutura#2147`. Delegates to
    /// [`Surface::per_catalog_status`], empty for any deployment that never overrides it.
    #[must_use]
    pub fn per_catalog_status(&self) -> Vec<sutura_domain::pinned::PerCatalogStatus> {
        self.surface.per_catalog_status()
    }

    /// The transport's metrics observer: records question outcomes, admission and rate-limit
    /// events against the shared registry.
    #[inline]
    #[must_use]
    pub const fn metrics(&self) -> &crate::metrics::Metrics {
        &self.metrics
    }

    /// The bound on how many questions execute at once.
    #[inline]
    #[must_use]
    pub const fn admission(&self) -> &Admission {
        &self.admission
    }

    /// Whether this state registered `sutura_spend_headroom_bytes` at all.
    ///
    /// `pub(crate)`: `crate::router::agent_subtree` compares it against what an [`AgentMount`]
    /// declared, so a mount claiming there is no ceiling cannot be assembled onto a state that
    /// registered the series. Deliberately NOT a public accessor handing the [`Gauge`] out - the
    /// one route to the handle is [`SpendHeadroomPush::of`], which is what makes the declaration
    /// mean "this state's own gauge" rather than "a gauge".
    #[cfg(feature = "agent")]
    #[inline]
    pub(crate) const fn spend_headroom_registered(&self) -> bool {
        self.spend_headroom.is_some()
    }

    /// Pushes this replica's current spend headroom onto the gauge, if this deployment has a
    /// ceiling configured at all.
    ///
    /// Called by the `POST /v1/query` route after a call to [`crate::surface::Surface::answer`],
    /// never by the metrics route: a scrape must not poll the ledger itself, only read what a
    /// request already pushed. **No agent-surface route calls this** - see [`ServiceState`]'s
    /// `spend_headroom` field doc for the limit that leaves. A `None` reading - either no ceiling
    /// configured, or this deployment's own composition never attached one - leaves the gauge
    /// untouched rather than fabricating zero.
    pub(crate) fn record_spend_headroom(&self, headroom_bytes: Option<u64>) {
        if let (Some((gauge, counter)), Some(bytes)) = (&self.spend_headroom, headroom_bytes) {
            gauge.set(bytes);
            // `raise_to`, not `add`: the running total is read fresh off the surface, in a SECOND
            // read on this async task after the blocking join - the headroom above was read on
            // the blocking thread before the slot was released, so the two readings are not one
            // poll and nothing couples them. `add` would double-count a number that already
            // carries every byte admitted so far; `raise_to` makes that read gap harmless, since
            // the total never decreases between the two reads. `fetch_max` keeps the
            // counter monotonic across concurrent pushes; a counter's reset handling remains the
            // monitoring system's job. Limit the counter's own doc and the `docs/adr/0030`
            // amendment state: on every deployment that can boot with a ceiling today the series
            // reads 0 forever, because no adapter that can boot under the ceiling prices a dry
            // run.
            if let Some(total) = self.surface.spent_bytes_total() {
                counter.raise_to(total);
            }
        }
    }
}

impl core::fmt::Debug for ServiceState {
    /// Hand-written because a `Surface` is not `Debug` and because the settings are printed once at
    /// startup rather than on every line that happens to include the state.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ServiceState")
            .field("environment", &self.settings.environment())
            // The bound and how much of it is free, because those are the two numbers worth having
            // on a line that happened to include the state.
            .field("max_concurrent_queries", &self.admission.bound())
            .field("slots_free", &self.admission.free())
            .finish_non_exhaustive()
    }
}
