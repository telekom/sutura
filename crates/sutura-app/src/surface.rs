//! What a transport needs from this crate, with the ports' generic parameters erased.
//!
//! # Why this trait exists at all
//!
//! [`crate::answer`] is generic over a [`Warehouse`], and `Warehouse` has an associated error type.
//! A transport's request handler is a concrete function - an `axum` handler registered in a route
//! table by path, and named again by the macro that generates the interface description - so a
//! handler cannot be generic over the warehouse without the whole router becoming generic in it,
//! and the generated document becoming generic in it too.
//!
//! [`Surface`] is the seam: this crate's operations, with `W` gone - and with the audit sink's own
//! parameter gone for the same reason, since [`LocalService`] is generic in that too.
//!
//! # Why it is HERE and not in the transport that uses it
//!
//! **It used to be in `sutura-http`, and a review was right that that is the wrong crate.** The
//! module comment there said a second transport - an MCP one - would consume the same trait, which
//! is exactly the problem: it would have made one transport adapter depend on another, and the rule
//! this repository is built on is that nothing depends on an adapter. A driving port declared inside
//! an adapter is a port every other adapter has to reach through that one.
//!
//! **The tension with "a port arrives WITH its adapter", stated rather than dodged.** That rule
//! exists because a trait with no implementor is a guess at a signature, and `pub` hides the guess
//! from `dead_code`. [`LocalService`] moved with the trait, so the rule still holds: the port and
//! its only implementor are in one place, and neither is a guess. What the rule does not say is
//! *which* crate that place has to be.
//!
//! And there is a sharper reason it is not the transport's. A **driven** port - `Warehouse`,
//! `SemanticCatalog` - is dependency inversion: the interior declares what it needs, an adapter
//! outside implements it, and the trait has to sit inside the hexagon or the direction reverses. A
//! **driving** port inverts nothing. The caller is already outside and the implementation is already
//! the application, so there is no adapter for it to arrive with: [`LocalService`] is not an adapter
//! at all, it is this crate's own service with one generic parameter erased. It holds a
//! [`Validated`] bundle and a warehouse, and every method forwards. Putting that in a transport
//! crate made the application's interface the property of one of its callers.
//!
//! **Is the erasure an application concern or an HTTP one?** The *trigger* is an HTTP fact: a
//! handler is a concrete function. The *content* is not - `definitions`, `answer` and `run_sql` are
//! this crate's own operations, and [`LocalService::start`] is [`crate::verify_and_validate`] with
//! the catalog port consumed. Nothing in this file names a framework type, which is checkable
//! rather than asserted: `cargo xtask check-boundaries` fails on a framework anywhere in a tree it
//! governs, and this file added no dependency to this crate's manifest. A shape the application can
//! offer for free, that its callers all need, belongs with the application.
//!
//! **Why not delete the trait instead, under YAGNI?** That was the other option offered, and it does
//! not survive being tried. Deleting a one-implementation trait leaves the concrete
//! `LocalService<W>`, and then a transport either becomes generic in `W` - the router, its state and
//! the generated document with it, which is what this trait exists to prevent - or erases `W` inside
//! `LocalService`, which is the same trait under another name one crate lower. So the trait is not
//! speculative generality; it is the only shape that keeps a handler concrete with one transport,
//! let alone two. What WAS speculative is the sentence about MCP, and that sentence is what made the
//! location wrong rather than the trait. Deleting the trait would have answered a different finding.
//!
//! # Why the methods are synchronous
//!
//! Because [`Warehouse`] is. The port takes `&self` and returns a `Result`, and the engine behind
//! it drives its own single-threaded runtime and blocks on it. Calling that from inside an `async`
//! handler on a worker thread would panic - a runtime cannot be entered from within a runtime - so a
//! transport moves the call onto a blocking pool. Making this trait `async` would hide that
//! requirement behind a signature that looks like it had been dealt with.
//!
//! # Where the typed error goes
//!
//! Erasing the generic means the adapter's own error type cannot survive *as a named type*. It does
//! survive as an error: each variant of [`SurfaceFailure`] keeps the cause it was built from as an
//! owned `#[source]`, so `Error::source()` walks the whole chain and a caller that knows what
//! adapter is behind the port can still `downcast_ref` to it.
//!
//! **The previous shape was prose.** Both variants held a `String` message and a `Vec<String>` of
//! causes, walked to text at construction - so `source()` returned `None`, downcasting was
//! impossible, and the only thing a caller could do with the failure was print it. A vector of
//! display strings is a presentation of an error, not an error API. Flattening to text is still what
//! happens, but it happens at the *logging sink* - [`cause_chain`], called by whoever writes the
//! line - which is the one place where text is the point.
//!
//! `Box<dyn Error + Send + Sync>` and not `Box<dyn Error>`: a transport that answers on a blocking
//! pool sends the error back across a thread boundary. That is where the `W::Error: Send + Sync`
//! bound on the implementations below comes from. It is a bound on *this* type and not on the port,
//! so `sutura_domain::warehouse::Warehouse` is unchanged, and it is a `std` marker rather than a
//! framework type - a requirement a transport states, satisfied here.

use std::sync::{Arc, PoisonError};

use sutura_domain::audit::{AuditSink, CallRecord};
use sutura_domain::catalog::DefinitionsByteBound;
use sutura_domain::definitions::DefinitionDigest;
use sutura_domain::identity::{CredentialBroker, RequestContext};
use sutura_domain::pinned::{NotValidated, PinnedDefinitions, SemanticCatalog};
use sutura_domain::plan::{Ceilings, DrillAcrossCombiner, WorkerSlotsWanted};
use sutura_domain::query::{Query, ToolOutcome};
use sutura_domain::visibility::HiddenModels;
use sutura_domain::warehouse::Warehouse;
use sutura_domain::warehouse::deadline::Deadline;
use sutura_domain::warehouse::labels::JobLabels;

use crate::noting::NotingBroker;
use crate::proof::{pin_schemas, validate_with};
use crate::spend::SpendLedger;
use crate::warehouses::Warehouses;
use crate::{RunSqlScope, ServiceError, Validated, verify_and_validate};

/// The service, as a transport sees it.
///
/// `Send + Sync + 'static` because it is shared between connections and moved onto a blocking pool.
/// A transport holds it behind an `Arc` in its request state.
pub trait Surface: Send + Sync + 'static {
    /// The bundle this process is serving right now.
    ///
    /// **A snapshot, not a view into the service**: the service replaces its bundle when a refresh
    /// [adopts](Self::adopt) a newer one, so the value returned is the one that was current at this
    /// call and stays the same however long the caller holds it. A caller that reads more than once
    /// for one request may see two bundles; one that needs a single bundle takes this once and
    /// passes it down. [`Self::answer`] does exactly that for itself.
    ///
    /// It is the *validated* bundle: there is no accessor here for an unvalidated one, because a
    /// [`Surface`] cannot be built from one and [`Self::adopt`] stores only a validated one.
    fn definitions(&self) -> Arc<PinnedDefinitions>;

    /// Searches catalog providers over the caller's scoped snapshot.
    fn search_catalog(
        &self,
        _context: &RequestContext,
        _can_run_sql: bool,
        _request: &sutura_domain::catalog::CatalogSearchRequest,
        _order: crate::catalog_search_merge::MergeOrder,
        _catalogs: Option<&[String]>,
        _after: Option<&str>,
        _deadline: Deadline,
    ) -> Result<crate::catalog_search::FederatedPage, crate::catalog_search::SearchError> {
        Err(crate::catalog_search::SearchError::Unavailable)
    }

    /// Adopts definitions and their search registry together.
    fn adopt_with_catalog_search(
        &self,
        next: PinnedDefinitions,
        search: crate::catalog_search::SearchRegistry,
    ) -> Result<Adopted, NotAdopted> {
        drop(search);
        self.adopt(next)
    }

    /// Replaces the served bundle with a freshly loaded one, or says why it did not.
    ///
    /// A bundle with the digest already served, over the schema set already served, is
    /// [`Adopted::Unchanged`]. A bundle with a new digest is held to what
    /// boot holds the first one to - every anchor, every declared key, and the deployment's own
    /// pre-flight - and only a bundle that passed all of it is stored, **whole**. The served bundle
    /// over a new schema set is held to every anchor and every declared key, but not to the
    /// pre-flight: that gate runs only when the bundle digest changed.
    /// A refusal leaves the bundle already served in place: a question never sees a partial or an
    /// unvalidated one.
    ///
    /// A question that is already running keeps the bundle it started with; the next one reads the
    /// new bundle.
    ///
    /// # Errors
    ///
    /// [`NotAdopted`] names which check refused.
    fn adopt(&self, next: PinnedDefinitions) -> Result<Adopted, NotAdopted>;

    /// Answers one certified question, or says why it will not.
    ///
    /// A refusal comes back inside the `Ok` as [`ToolOutcome::Refusal`], never as an `Err`. That is
    /// the domain's invariant and this signature is where a transport inherits it: a caller cannot
    /// mistake "you may not ask that" for a transport hiccup and retry until something works.
    ///
    /// # The context, and why it is a second parameter rather than a field on the question
    ///
    /// `context` carries the principal chain the call is attributed to. It is separate from `query`
    /// because they come from different places and are trusted differently: the question is what the
    /// caller asked, and the chain is what the transport *established*. A caller that could state
    /// its own chain would be stating its own identity, so the two never share a shape - and
    /// `RequestContext` implements no `Deserialize`, which is what makes that structural rather than
    /// a rule somebody follows.
    ///
    /// The implementation writes one record per outcome, answer and refusal alike, **before this
    /// returns**. That ordering is the requirement rather than an optimisation: a record written
    /// after the response is the record a crash loses, and the call worth having a record of is the
    /// one that went wrong.
    ///
    /// # The deadline is opened by the transport, before this call
    ///
    /// `deadline` is one absolute [`Deadline`], opened at the instant the request arrived - before
    /// admission, so the wait for a concurrency slot sits inside the caller's own bound rather than
    /// adds to it. Taking it here, as a parameter rather than a field this trait's own state holds,
    /// is the same shape the working-set ceiling already uses: a transport cannot forget to open one
    /// because there is nowhere else for the value to come from. `docs/adr/0029` is the record; in
    /// this slice the deadline is carried through to the port and refused on when already spent, and
    /// nothing yet stops a data system mid-call with it.
    fn answer(&self, context: &RequestContext, query: &Query, deadline: Deadline) -> Result<ToolOutcome, SurfaceFailure>;

    /// Runs one statement over the sources `tools.run_sql.sources` lists, or says why it will
    /// not - the raw SQL tool, `docs/adr/0013`.
    ///
    /// Same shape as [`Self::answer`] in every way that matters: a refusal comes back inside the
    /// `Ok` as [`sutura_domain::raw::RawOutcome::Refusal`], never as an `Err`, and the implementation
    /// writes one record per outcome before this returns. What differs is the vocabulary - see
    /// [`sutura_domain::raw`] for why it is not [`ToolOutcome`] wearing a second name.
    ///
    /// `deadline` is opened by the transport the same instant [`Self::answer`]'s is, before
    /// admission (`docs/adr/0029`). `crate::run_sql` refuses a budget already spent before the port
    /// is called; what an adapter does with it past that check is the adapter's own business, for
    /// [`Self::answer`]'s reason.
    fn run_sql(
        &self,
        context: &RequestContext,
        statement: &sutura_domain::raw::RawStatement,
        deadline: Deadline,
    ) -> Result<sutura_domain::raw::RawOutcome, SurfaceFailure>;

    /// Runs one remote leg this node certifies, under the caller already established at this node,
    /// or says why it will not - the serving side of `docs/adr/20261017032054-leg-transport-between-sutura-nodes.md`'s node-to-node channel,
    /// `telekom/sutura#137` step 3.
    ///
    /// Same shape as [`Self::answer`] and [`Self::run_sql`] in every way that matters: a refusal
    /// comes back inside the `Ok` as [`sutura_domain::plan::remote::RemoteLegOutcome::Refusal`],
    /// never as an `Err`, and the implementation writes one record per outcome before this returns.
    /// `leg` arrives already typed rather than compiled from a [`Query`] - see
    /// [`crate::remote_leg`]'s own module documentation for why, and for what this slice does not
    /// yet certify (`kind: node`, `telekom/sutura#137` step 3's slice 4).
    ///
    /// `deadline` is opened by the transport the same instant [`Self::answer`]'s is, before
    /// admission (`docs/adr/0029`).
    fn run_remote_leg(
        &self,
        context: &RequestContext,
        leg: sutura_domain::plan::remote::LegWire,
        params: Vec<sutura_domain::warehouse::ParamValue>,
        deadline: Deadline,
    ) -> Result<sutura_domain::plan::remote::RemoteLegOutcome, SurfaceFailure>;

    /// This replica's current spend headroom, or `None` where no per-replica ceiling is
    /// configured.
    ///
    /// **A query method, not a field on [`ToolOutcome`].** A headroom value is state of the
    /// ledger itself - true whether or not a question just ran, and unaffected by which question
    /// it was - so putting it on the outcome would mean every constructor of a caller-facing
    /// answer or refusal had to carry a number that has nothing to do with what was asked, for no
    /// reader of the wire body. A transport that reads it after a call to poll the ledger it
    /// already touched may push it into a gauge, but nothing here reaches every transport this
    /// port has: `sutura-http` reads this after every call its `POST /v1/query` route answers and
    /// pushes what it reads, but a served agent surface (`sutura-mcp`) answers through this same
    /// method and this crate must not know it exists to push anything there - a transport does not
    /// depend on another transport. **Never to answer a scrape either way**: `docs/adr/0015`'s "a
    /// scrape must not make the service work" is why the metrics endpoint's own state never holds
    /// a [`Surface`] at all, so nothing here may be read from there.
    ///
    /// **Deployment-wide by construction, never per-subject** - see [`crate::spend::SpendLedger::headroom_bytes`]
    /// for why a value naming which subject is tight cannot exist on this port either: ADR-0015
    /// Decision 5 types a metric label as `&'static str`, so a `Subject` could not become one even
    /// if this trait tried to widen further.
    fn spend_headroom_bytes(&self) -> Option<u64>;

    /// Every byte this replica has admitted since it started, or `None` where no per-replica
    /// ceiling is configured - the same "absent rather than zero" [`Self::spend_headroom_bytes`]
    /// already applies.
    ///
    /// **Monotonic, and that is why this is a sibling to headroom rather than a third name for
    /// it.** `sutura_spend_headroom_bytes` is a gauge: it returns to the full ceiling on every
    /// window reset, and `sum()` over N replicas is `N × ceiling − total_spend`, a number that
    /// moves whenever the replica count does - a restart reads as budget being refunded. This
    /// total only grows, so `sum(rate(sutura_spend_bytes_total[5m]))` is correct across restarts
    /// and across a changing replica count - the 2026-09-18 owner decision `docs/adr/0030`'s
    /// amendment records: aggregation belongs to the monitoring system, never to enforcement,
    /// which stays per-replica either way. See [`crate::spend::SpendLedger::spent_bytes_total`].
    ///
    /// **Limit: on every deployment that can boot with a ceiling today, this series reads 0
    /// forever.** A ledger charges a `None` estimate nothing, and the adapters that can boot under
    /// `governance.per_replica_spend_ceiling` cannot price a dry run - a `bigquery` source beside
    /// the ceiling is refused at boot, `DuckDB` and Postgres answer
    /// `PreFlight::Accepted { estimated_bytes: None }`, `ClickHouse` and Oracle take the port's
    /// default `PreFlight::NotAsked` - so a dashboard cannot tell a zero series here from "nothing
    /// was spent". `docs/adr/0030`'s amendment states the same sentence.
    ///
    /// **Deployment-wide, never per-subject**, for the reason the headroom sibling states:
    /// ADR-0015 Decision 5 types a metric label as `&'static str`, so a `Subject`'s own
    /// identifier cannot become one here either.
    fn spent_bytes_total(&self) -> Option<u64>;

    /// The other nodes this service's questions that go across hold or wait for, if its combiner
    /// goes across. See [`sutura_domain::plan::FederationCombiner::worker_slots_wanted`].
    fn worker_slots_wanted(&self) -> Option<&WorkerSlotsWanted> {
        None
    }

    /// What the last catalog load dropped, by reason - `github.com/telekom/sutura#2138` part d.
    /// **Default: empty.** A `Surface` with nothing to report (no catalog read yet, or an adapter
    /// that never drops) answers [`sutura_domain::pinned::CatalogLoadStatus::default`]; [`LocalService`] is the one
    /// implementor that overrides this with a value set at boot and refreshed on every reload.
    fn catalog_status(&self) -> sutura_domain::pinned::CatalogLoadStatus {
        sutura_domain::pinned::CatalogLoadStatus::default()
    }

    /// Records what a catalog load just dropped, replacing whatever this `Surface` reported before.
    /// **Default: no-op** - the counterpart of [`Self::catalog_status`]'s empty default, for a
    /// `Surface` with no backing store for it.
    fn set_catalog_status(&self, status: sutura_domain::pinned::CatalogLoadStatus) {
        let _: sutura_domain::pinned::CatalogLoadStatus = status;
    }

    /// Each catalog's own model count and load status for a `Mixed` deployment - `#2142` follow-up.
    /// **Default: empty.**
    fn per_catalog_status(&self) -> Vec<sutura_domain::pinned::PerCatalogStatus> {
        Vec::new()
    }

    /// Records what [`Self::per_catalog_status`] now returns. **Default: no-op.**
    fn set_per_catalog_status(&self, status: Vec<sutura_domain::pinned::PerCatalogStatus>) {
        let _: Vec<sutura_domain::pinned::PerCatalogStatus> = status;
    }

    /// The models in `pinned` this caller is not shown, for a catalog or listing door to pass to
    /// [`sutura_domain::pinned::view::ScopedView::hiding`] -
    /// `docs/adr/20261125083027-catalog-visibility-per-caller.md`.
    ///
    /// **Required, with no default, on purpose**: a wrapper that forwards every other method and
    /// forgot this one would show every caller the whole catalog. A service that declared no
    /// per-caller visibility answers [`HiddenModels::none`] without dialling anything.
    ///
    /// **It narrows what is SEEN.** [`Self::answer`] does not read it; a question on a hidden model is
    /// refused, if at all, by the source under the caller's own credential.
    ///
    /// May dial a broker and a source, so a transport calls it on its blocking pool.
    ///
    /// # Errors
    ///
    /// A [`SurfaceFailure`] for every way the caller's listing could not be read - never the
    /// unfiltered set.
    fn hidden_models(
        &self,
        context: &RequestContext,
        pinned: &PinnedDefinitions,
        deadline: Deadline,
    ) -> Result<HiddenModels, SurfaceFailure>;
}

/// A typed error, owned, with its type erased and its `#[source]` chain intact.
///
/// `Send + Sync` because a transport may answer on a blocking pool, so a failure crosses a thread
/// boundary on the way back.
pub type ErasedCause = Box<dyn core::error::Error + Send + Sync + 'static>;

/// A broker failure, as [`SurfaceFailure::NotLinked`] when a cause in its chain is
/// [`sutura_domain::identity::DelegationFailed::NotLinked`] at any hop, and
/// [`SurfaceFailure::Broker`] otherwise.
pub(crate) fn broker_failure(cause: ErasedCause) -> SurfaceFailure {
    let not_linked =
        core::iter::successors(Some(&*cause as &(dyn core::error::Error + 'static)), |error| error.source()).any(|error| {
            error
                .downcast_ref::<sutura_domain::identity::DelegationFailed>()
                .is_some_and(sutura_domain::identity::DelegationFailed::is_not_linked)
        });
    if not_linked {
        SurfaceFailure::NotLinked { cause }
    } else {
        SurfaceFailure::Broker { cause }
    }
}

/// Something went wrong that is not a refusal.
///
/// Neither variant is something a caller can fix by asking differently, which is why neither is a
/// refusal: one is our own bundle or generator being wrong, and the other is the data system not
/// answering.
///
/// The variants are exhaustive and stay exhaustive - a transport chooses its status code from the
/// split - and each one carries the cause it was built from rather than a rendering of it.
///
/// **Each one is recorded as `failed`, by [`Self::as_str`] alone.** The audit record names the
/// variant and who the call was delegated as; the cause chain stays on the transport's own log line,
/// which is what [`cause_chain`] is for, because a cause can quote what a data system answered.
#[derive(Debug, thiserror::Error)]
pub enum SurfaceFailure {
    /// The pinned bundle would not compile this question, or the splitter built a two-source plan
    /// this workspace could not then assemble.
    ///
    /// **The message names neither, and that is deliberate since `telekom/sutura#338`.** The three
    /// sentences on this variant's path - this `Display`, the HTTP sink's log line and the MCP tool
    /// result a model reads - each blamed the bundle, which was true of the only cause this could
    /// carry and stopped being true when `sutura_semantic::CompileFailure` gained its second arm: an
    /// assembly failure is a defect in this workspace's own wiring, not a bundle that fails to hold
    /// what it names. The cause is kept as a `#[source]` and says which, so the sentence does not
    /// have to guess. **No sentence on this variant's path blames the pinned bundle**, and that is
    /// registered in `xtask`'s `ABSENCES` table rather than left to review - all three wordings are
    /// scanned for across every crate's library source.
    ///
    /// **The limit, next to the claim:** nothing drives this variant through either transport. No
    /// test builds a bundle that will not compile, or a plan that will not assemble, and asks for it
    /// over HTTP or MCP - so the `500` an assembly failure now gets and the sentence a caller reads
    /// with it are held by the code and by no cell. What IS measured is one layer in:
    /// `crates/sutura-app/tests/differential/federated.rs` sees an assembly failure as a failure
    /// rather than as a refusal.
    #[error("the question could not be compiled")]
    Compile {
        #[source]
        cause: ErasedCause,
    },
    #[error("the data system did not answer")]
    Warehouse {
        #[source]
        cause: ErasedCause,
    },
    /// The credential broker did not answer, so nothing could be executed as the asking subject.
    ///
    /// **Its own variant because the two outages are retried differently**, which `docs/adr/0014`
    /// states as a requirement rather than a preference: an authorization server that is down comes
    /// back, and a caller told the same sentence for both will retry a data-system outage the same
    /// way and learn nothing. A transport chooses a different code for it.
    #[error("the credential broker did not answer")]
    Broker {
        #[source]
        cause: ErasedCause,
    },
    /// The broker answered that the caller has no account linked at the identity provider a
    /// source runs them through ([`sutura_domain::identity::DelegationFailed::NotLinked`]).
    ///
    /// Apart from [`Self::Broker`] because retrying does not help and the caller can act on it.
    #[error("the caller has no linked account at the identity provider")]
    NotLinked {
        #[source]
        cause: ErasedCause,
    },
    /// Credentials came back that do not fit the request: a wiring defect on this side.
    ///
    /// Not a refusal - the question was fine - and not [`Self::Broker`] either, because a broker that
    /// answered and a broker that could not be reached are different things to whoever is paged. A
    /// caller can do nothing about it, so what it becomes on the wire is an internal failure.
    ///
    /// **What it covers grew, and the variant did not**, deliberately: the grant naming another
    /// subject, covering another source set, carrying a deadline that had passed, or a refusal naming
    /// a source nobody asked about are one thing to a transport - this deployment is wrong about its
    /// own identity wiring - and four things to whoever reads the log line, which is where the typed
    /// cause is. Splitting them here would ask each transport to pick a status code for a distinction
    /// that changes nothing a caller can do.
    #[error("the credentials that came back do not fit this request")]
    Miswired {
        #[source]
        cause: ErasedCause,
    },
}

mod failure;

/// What a refresh did to the served bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Adopted {
    /// The bundle read and its schema set have the digests already served; nothing changed.
    Unchanged,
    /// A different bundle, or the same one over a different schema set, passed every check and is
    /// what the next question reads. The two digests are equal where only the schema set changed.
    Rotated {
        /// The digest that was served until now.
        previous: DefinitionDigest,
        /// The digest served from now on.
        digest: DefinitionDigest,
    },
}

/// Why a refreshed bundle was not stored. The bundle already served is still the one served.
#[derive(Debug, thiserror::Error)]
pub enum NotAdopted {
    /// The deployment's own pre-flight refused it: a model names a table this process does not hold.
    #[error("the refreshed bundle names tables this deployment cannot serve")]
    Preflight {
        /// The deployment's own refusal, whatever type it is.
        #[source]
        cause: ErasedCause,
    },
    /// A declared key or an anchor did not hold, or could not be run.
    #[error("the refreshed bundle is not fit to serve")]
    NotValidated {
        #[source]
        cause: NotValidated,
    },
}

/// The deployment's pre-flight over a refreshed bundle: what boot ran over the first one, run again
/// over the next, with the same refusal.
///
/// Held by the service because it is handed the data systems the check asks, and a composition
/// root has already given those up by the time a refresh runs.
pub type AdoptionGate<W> = Box<dyn Fn(&PinnedDefinitions, &Warehouses<W>) -> Result<(), ErasedCause> + Send + Sync>;

/// Every cause beneath `error`, outermost first.
///
/// **A logging concern, and it lives here because this is where the erasure happens.** `Display` on
/// a `thiserror` enum prints the outermost message only, so a line that formatted the error would
/// say "the data system did not answer" and drop the driver's own complaint - which is the half that
/// names the table, the column or the file. This is called by whoever writes the line, not by
/// whoever builds the error, which is the difference between an error that can be inspected and one
/// that has already been turned into prose.
#[must_use]
pub fn cause_chain(error: &(dyn core::error::Error + 'static)) -> Vec<String> {
    let mut chain = Vec::new();
    let mut cursor = error.source();
    while let Some(cause) = cursor {
        chain.push(cause.to_string());
        cursor = cause.source();
    }
    chain
}

/// Why a service could not be started.
#[derive(Debug, thiserror::Error)]
pub enum ServiceNotStarted {
    /// A catalog adapter could not produce a bundle.
    #[error("the catalog could not be loaded")]
    Catalog {
        #[source]
        cause: ErasedCause,
    },
    /// The catalog contributions do not compose: two sources define one element, certify different
    /// versions, or one of them supplies a kind its declaration does not.
    #[error("the catalog contributions do not compose")]
    Composition {
        #[source]
        cause: crate::assemble::CompositionError,
    },
    /// The bundle loaded and an anchor did not reproduce the number its author certified, or could
    /// not be run at all.
    ///
    /// **This is the readiness gate, and it is a startup failure rather than a degraded mode.** A
    /// bundle whose anchors do not hold is a set of definitions that no longer computes the numbers
    /// somebody signed off on; serving it would answer questions with figures nobody certified.
    #[error("the pinned bundle is not fit to serve")]
    NotValidated {
        #[source]
        cause: NotValidated,
    },
}

#[derive(Clone)]
struct ServingSnapshot {
    definitions: Validated<PinnedDefinitions>,
    search: Option<Arc<crate::catalog_search::SearchRegistry>>,
}

/// The one implementation: a validated bundle, the data systems this process opened, and one audit
/// sink, behind the ports.
///
/// Holds the bundle as [`Validated`], which has no constructor other than one that executes every
/// anchor against a warehouse - so a [`LocalService`] that exists is one whose anchors held. That
/// is not a check this type performs; it is a type it could not otherwise have been built from.
///
/// **The sink is a constructor argument and not an `Option`.** A service cannot be started without
/// one, so "this deployment forgot to attach a sink" is not a state that exists - which is the
/// difference between a record that is always written and a record that is usually written. What the
/// sink then *does* with a record is the deployment's, and `sutura_domain::audit` states that limit
/// where the port is declared.
/// **It holds a [`Warehouses`] and not one warehouse, which is what makes more than one source
/// configurable.** A plan names one data system, so the registry is a lookup rather than a fan-out:
/// [`crate::answer`] selects the adapter the plan named and refuses `SourceUnavailable` when nothing
/// is registered under that name. The limit is stated where the type is - every entry is the same
/// adapter type `W`, so a deployment holds two file sources or two databases behind one adapter, and a
/// heterogeneous set is an architecture decision rather than a change here.
/// **And it holds the credential broker, which is what makes a question executable at all.** Every
/// answer mints once, for every source its plan reads, and `sutura_domain::warehouse::Warehouse`
/// has no signature that runs without the result - so a service with no broker is not a service
/// that answers as the process, it is a service that does not compile.
/// **It also holds the spend ledger, unbounded unless a composition root opts in.** `Self::start`
/// and `Self::start_composed` build one with [`SpendLedger::no_budget`] - today's behaviour, before
/// this counter existed - and [`Self::with_spend_ledger`] is how a root that read a configured
/// ceiling out of its settings replaces it. Not a constructor argument, unlike every other field
/// here: those are what a service cannot exist without, and an unbounded ledger is a real, working
/// default rather than an omission this type should refuse to start without.
pub struct LocalService<W, S, B, C> {
    /// The bundle being served. Replaced whole by [`Surface::adopt`] and read only to clone out the
    /// `Arc` ([`Self::snapshot`]), so the lock is never held across a question.
    #[expect(
        clippy::disallowed_types,
        reason = "the read lock only clones one `Arc` and the write lock only stores one, and neither is held across an await point, so it cannot deadlock an executor - the argument `SpendLedger`'s std Mutex makes"
    )]
    definitions: std::sync::RwLock<ServingSnapshot>,
    /// What the catalog load that built or last refreshed [`Self::definitions`] dropped -
    /// `github.com/telekom/sutura#2138` part d. Same lock shape as `definitions` and the same
    /// argument: a read only clones the small [`sutura_domain::pinned::CatalogLoadStatus`] value, a
    /// write only replaces it, neither is held across an await point.
    #[expect(
        clippy::disallowed_types,
        reason = "the read lock only clones one small value and the write lock only stores one, and neither is held across an await point - `definitions`'s own reason"
    )]
    catalog_status: std::sync::RwLock<sutura_domain::pinned::CatalogLoadStatus>,
    /// Per-entry detail for a mixed-kind deployment - see [`Surface::per_catalog_status`].
    #[expect(clippy::disallowed_types, reason = "mirrors `catalog_status` above")]
    per_catalog_status: std::sync::RwLock<Vec<sutura_domain::pinned::PerCatalogStatus>>,
    warehouses: Warehouses<W>,
    /// Run over a refreshed bundle before its anchors; `None` where boot ran no pre-flight.
    adoption_gate: Option<AdoptionGate<W>>,
    sink: S,
    broker: B,
    /// The federation combiner - `docs/adr/0007`'s second driven port, held beside the
    /// [`Warehouses`] registry for the same reason it is: which implementor a process holds is a
    /// property of the BUILD, decided at a composition root. This crate is generic in it and names
    /// no engine, which is what `xtask check-boundaries`'s application rule holds.
    ///
    /// A constructor argument and not an `Option`, for the sink's reason: a service that cannot
    /// answer a two-source question is a different service, not a degraded one, and the capability
    /// gate in [`crate::federated`] already refuses a build whose ADAPTERS cannot run a leg. There
    /// is nowhere for "this deployment forgot a combiner" to be a state.
    combiner: C,
    working_set_bytes: u64,
    spend_ledger: SpendLedger,
    ceilings: Ceilings,
    run_sql: RunSqlScope,
    /// The sources a caller's catalog view is narrowed by; `None`, the default, narrows nothing.
    visibility: Option<crate::visibility::CatalogVisibility>,
}

impl<W, S, B, C> LocalService<W, S, B, C>
where
    W: Warehouse + Send + Sync + 'static,
    W::Error: Send + Sync,
    S: AuditSink + Send + Sync + 'static,
    B: CredentialBroker + Send + Sync + 'static,
    B::Error: Send + Sync,
    C: DrillAcrossCombiner + Send + Sync + 'static,
    C::Error: Send + Sync,
{
    /// Loads one catalog through its port, re-runs every anchor against `warehouse`, and returns a
    /// service only if all of them held.
    ///
    /// This is [`Self::start_composed`] over a single declared catalog - the metadata assembler is
    /// what makes several compose, and a single-catalog deployment is that function's one-entry
    /// case, so there is one code path to keep honest rather than a second one that happens to
    /// serve.
    pub fn start<K>(
        catalog: &K,
        warehouses: Warehouses<W>,
        sink: S,
        broker: B,
        combiner: C,
        working_set_bytes: u64,
    ) -> Result<Self, ServiceNotStarted>
    where
        K: SemanticCatalog,
        K::Error: Send + Sync,
    {
        Self::start_composed(
            core::slice::from_ref(catalog),
            warehouses,
            sink,
            broker,
            combiner,
            working_set_bytes,
        )
    }

    /// Loads every declared catalog through its port, composes them into one bundle, re-runs every
    /// anchor against `warehouse`, and returns a service only if all of them held.
    ///
    /// Every port is consumed here, which is what lets a transport be transport-only: it never
    /// reads a catalog directory, never opens a data system and never decides where a record goes.
    /// The buttons the serve/schema each press are the same, which is what keeps "the bundle this
    /// validates is the bundle this serves" true for N sources rather than for one.
    ///
    /// `K::Error: Send + Sync` for the same reason `W::Error` is - the cause is kept, owned, and a
    /// startup failure is reported from wherever the composition root happens to be. The catalog's
    /// type parameter is `K` and not `C` because `C` is the combiner now: the two used to be the
    /// same letter, and the combiner is a property of the SERVICE while a catalog is a property of
    /// one call.
    pub fn start_composed<K>(
        catalogs: &[K],
        warehouses: Warehouses<W>,
        sink: S,
        broker: B,
        combiner: C,
        working_set_bytes: u64,
    ) -> Result<Self, ServiceNotStarted>
    where
        K: SemanticCatalog,
        K::Error: Send + Sync,
    {
        let bound = DefinitionsByteBound::composed(catalogs.iter().map(SemanticCatalog::definitions_bound));
        let mut bundles = Vec::with_capacity(catalogs.len());
        let mut status = sutura_domain::pinned::CatalogLoadStatus::default();
        for catalog in catalogs {
            let pinned = catalog
                .load()
                .map_err(|cause| ServiceNotStarted::Catalog { cause: Box::new(cause) })?;
            status.merge(&catalog.load_status());
            bundles.push(pinned);
        }
        let pinned =
            crate::assemble::assemble_bounded(&bundles, bound).map_err(|cause| ServiceNotStarted::Composition { cause })?;
        // `github.com/telekom/sutura#2142`: attached only here, after assembly held, rather than per
        // catalog - the model count a dropped-everything load actually kept is a property of the
        // composed bundle, not of any one contributor's own drop bookkeeping.
        let status = status.with_model_count(pinned.definitions().models().len());
        let service = Self::start_pinned(pinned, warehouses, sink, broker, combiner, working_set_bytes)?;
        *service.catalog_status.write().unwrap_or_else(PoisonError::into_inner) = status;
        Ok(service)
    }

    /// Starts from a composition already linked by the application's catalog assembler.
    /// Warehouse checks and anchors are identical to the homogeneous catalog path.
    pub fn start_pinned(
        pinned: PinnedDefinitions,
        warehouses: Warehouses<W>,
        sink: S,
        broker: B,
        combiner: C,
        working_set_bytes: u64,
    ) -> Result<Self, ServiceNotStarted> {
        // The broker is NOT consulted here, and that is the boot path's whole shape: an anchor runs
        // through `Warehouse::verify_anchor`, which takes no credential because there is no caller to
        // mint one for. `docs/adr/0008` part 1 decides it, and `sutura_domain::warehouse` records
        // where this is narrower than that record asked for.
        let definitions = verify_and_validate(pinned, &warehouses).map_err(|cause| ServiceNotStarted::NotValidated { cause })?;
        #[expect(clippy::disallowed_types, reason = "see the field's own note")]
        let definitions = std::sync::RwLock::new(ServingSnapshot {
            definitions,
            search: None,
        });
        #[expect(clippy::disallowed_types, reason = "see the field's own note")]
        let catalog_status = std::sync::RwLock::new(sutura_domain::pinned::CatalogLoadStatus::default());
        #[expect(clippy::disallowed_types, reason = "see the field's own note")]
        let per_catalog_status = std::sync::RwLock::new(Vec::new());
        Ok(Self {
            definitions,
            catalog_status,
            per_catalog_status,
            warehouses,
            adoption_gate: None,
            sink,
            broker,
            combiner,
            working_set_bytes,
            spend_ledger: SpendLedger::no_budget(),
            ceilings: Ceilings::DEFAULT,
            run_sql: RunSqlScope::EVERY_OPEN_SOURCE,
            visibility: None,
        })
    }

    /// Replaces the spend ledger, for a composition root that read a configured per-replica
    /// ceiling out of its settings.
    ///
    /// A setter rather than a constructor argument, so every existing caller of [`Self::start`] and
    /// [`Self::start_composed`] - most of which configure no ceiling at all - keeps its original
    /// argument list. `docs/adr/0030` is the record; `governance.per_replica_spend_ceiling` absent
    /// is the state every one of those callers is already in.
    #[must_use]
    pub fn with_spend_ledger(mut self, spend_ledger: SpendLedger) -> Self {
        self.spend_ledger = spend_ledger;
        self
    }

    /// Replaces the ceilings, for a composition root that read them out of its settings - the `top`
    /// one is `github.com/telekom/sutura#777`, the federated one `github.com/telekom/sutura#828`, the
    /// source one `github.com/telekom/sutura#1532`. [`Self::with_spend_ledger`]'s reason applies
    /// unchanged: every existing caller of [`Self::start`] and [`Self::start_composed`] keeps
    /// [`Ceilings::DEFAULT`], the behaviour every deployment already had.
    #[must_use]
    pub const fn with_ceilings(mut self, ceilings: Ceilings) -> Self {
        self.ceilings = ceilings;
        self
    }

    /// Replaces the raw tool's scope, for a composition root that read `tools.run_sql` - every open
    /// source, not federating, until it does.
    #[must_use]
    pub fn with_run_sql(mut self, run_sql: RunSqlScope) -> Self {
        self.run_sql = run_sql;
        self
    }

    /// Narrows each caller's catalog view by what the declared sources list under that caller's own
    /// credential - `docs/adr/20261125083027-catalog-visibility-per-caller.md`. Without it,
    /// [`Surface::hidden_models`] hides nothing.
    #[must_use]
    pub fn with_catalog_visibility(mut self, visibility: crate::visibility::CatalogVisibility) -> Self {
        self.visibility = Some(visibility);
        self
    }

    /// Sets the pre-flight a refreshed bundle must pass before [`Surface::adopt`] validates it - the
    /// one the composition root ran over the bundle it booted with, so a refresh is held to what boot
    /// was.
    #[must_use]
    pub fn with_adoption_gate(mut self, gate: AdoptionGate<W>) -> Self {
        self.adoption_gate = Some(gate);
        self
    }
}

impl<W, S, B, C> Surface for LocalService<W, S, B, C>
where
    W: Warehouse + Send + Sync + 'static,
    W::Error: Send + Sync,
    S: AuditSink + Send + Sync + 'static,
    B: CredentialBroker + Send + Sync + 'static,
    B::Error: Send + Sync,
    C: DrillAcrossCombiner + Send + Sync + 'static,
    C::Error: Send + Sync,
{
    fn search_catalog(
        &self,
        context: &RequestContext,
        can_run_sql: bool,
        request: &sutura_domain::catalog::CatalogSearchRequest,
        order: crate::catalog_search_merge::MergeOrder,
        catalogs: Option<&[String]>,
        after: Option<&str>,
        deadline: Deadline,
    ) -> Result<crate::catalog_search::FederatedPage, crate::catalog_search::SearchError> {
        self.search_catalog_impl(context, can_run_sql, request, order, catalogs, after, deadline)
    }

    fn definitions(&self) -> Arc<PinnedDefinitions> {
        self.snapshot().share()
    }

    fn adopt(&self, next: PinnedDefinitions) -> Result<Adopted, NotAdopted> {
        self.adopt_snapshot(next, None)
    }

    fn adopt_with_catalog_search(
        &self,
        next: PinnedDefinitions,
        search: crate::catalog_search::SearchRegistry,
    ) -> Result<Adopted, NotAdopted> {
        self.adopt_snapshot(next, Some(search))
    }

    fn answer(&self, context: &RequestContext, query: &Query, deadline: Deadline) -> Result<ToolOutcome, SurfaceFailure> {
        // ONE snapshot for the whole question: taken here, passed down, never read again, so a
        // refresh that lands mid-question cannot give it a second bundle.
        let snapshot = self.snapshot();
        let noting = NotingBroker::over(&self.broker);
        let answered = crate::answer(
            &snapshot,
            query,
            context,
            &noting,
            &self.warehouses,
            &self.combiner,
            self.working_set_bytes,
            deadline,
            &self.spend_ledger,
            self.ceilings,
        )
        .map_err(|error| match error {
            // The generic parameter is what cannot survive; the VALUE does, boxed, with its own
            // `#[source]` chain under it.
            ServiceError::MissingExecution => SurfaceFailure::Miswired {
                cause: Box::new(sutura_domain::warehouse::execution::MissingExecution),
            },
            ServiceError::Compile { cause } => SurfaceFailure::Compile { cause: Box::new(cause) },
            ServiceError::Warehouse { cause } => SurfaceFailure::Warehouse { cause: Box::new(cause) },
            // Two brokers' worth of failure, kept apart on the way out for the reason the variants
            // give: an authorization server that is down and a broker that answered about the wrong
            // sources are not retried the same way.
            ServiceError::Broker { cause } => broker_failure(Box::new(cause)),
            ServiceError::Credentials { cause } => SurfaceFailure::Miswired { cause: Box::new(cause) },
            // The same arm, and deliberately: to a transport, "the broker's answer does not fit
            // the request" and "the leg does not fit the posture the adapter was opened with" are
            // one thing - this deployment is wrong about its own identity wiring, and a caller can
            // do nothing about either. The typed cause is what tells them apart in the log.
            ServiceError::Posture { cause } => SurfaceFailure::Miswired { cause: Box::new(cause) },
            // D19 + A4: only the combiner's OWN wiring defects reach here now -
            // `FederationCombiner::answer_not_well_formed` classifies a deterministic combine failure (a non-finite
            // ratio, an ambiguous link) as a `RefusalReason` before `answer_federated` ever returns
            // this `Err`, because retrying either does not help. What is left really is a
            // data-system concern in the sense that matters to a transport: the question and the
            // caller were fine.
            // The combiner's own typed failure, and it reaches a transport where the data
            // adapter's does: what is left after `answer_federated` has taken the ceiling and the
            // deterministic refusals off it is this workspace's own wiring, which the question and
            // the caller were both fine for.
            ServiceError::Combine { cause } => SurfaceFailure::Warehouse { cause: Box::new(cause) },
            // The federated path's own unreachable shapes. `Miswired` rather than `Warehouse`
            // is not cosmetic: a data system being down invites a retry, and none of these is.
            ServiceError::Miswired { cause } => SurfaceFailure::Miswired { cause: Box::new(cause) },
            // The Arrow port's decode, which used to arrive inside an adapter's own error and
            // therefore through the arm above. Same destination on purpose: a column whose type this
            // workspace does not map is this deployment's concern and not the caller's, and the
            // typed `UnreadableCell` under it is what names the column and the Arrow type.
            ServiceError::Unreadable { cause } => SurfaceFailure::Warehouse { cause: Box::new(cause) },
            // Reachable only if a metric the compiled plan certifies is missing from the bundle that
            // compiled it - a splitter or registry invariant, not something a caller can provoke.
            // Same class as `Combine`/`Unreadable` above: this workspace's own wiring, not a refusal.
            ServiceError::AnswersDoNotCertify { cause } => SurfaceFailure::Warehouse { cause: Box::new(cause) },
        });
        // Here, and before the result returns. Not in the transport: a record the transport writes is
        // a record that exists only for the transports that remember to write one, and this is the
        // one line in the workspace where "before the outcome returns" is a property somebody can
        // point at. An answer, a refusal and a failure all reach it - a failure so that a call the
        // source did not answer still names who it was delegated as.
        //
        // The deadline the credentials this call ran under carried travels with the outcome for
        // exactly this line - `docs/adr/0008` fixes it as part of the record's content, and
        // `sutura_app::Answered` is what carries it here without putting it on the caller-facing
        // provenance. `None` is a question declined before the broker was asked.
        let (labels, delegated) = (JobLabels::of(context), noting.delegated());
        let record = match answered {
            Ok(ref answered) => CallRecord::of(context.chain(), answered.outcome(), answered.executed_until()),
            Err(ref failure) => CallRecord::failed(context.chain(), failure.as_str()),
        };
        self.sink.record(
            &record
                .naming_client(context.client())
                .admitted_by(context.verifier())
                .labelled(&labels)
                .delegating(&delegated),
        );
        answered.map(crate::Answered::into_outcome)
    }

    fn run_sql(
        &self,
        context: &RequestContext,
        statement: &sutura_domain::raw::RawStatement,
        deadline: Deadline,
    ) -> Result<sutura_domain::raw::RawOutcome, SurfaceFailure> {
        let snapshot = self.snapshot();
        let noting = NotingBroker::over(&self.broker);
        let answered = crate::raw::answer_sql(
            &snapshot,
            context,
            statement,
            &noting,
            &self.warehouses,
            &self.combiner,
            &self.run_sql,
            self.working_set_bytes,
            deadline,
        )
        .map_err(|error| match error {
            crate::RunSqlError::Broker { cause } => broker_failure(Box::new(cause)),
            crate::RunSqlError::Credentials { cause } => SurfaceFailure::Miswired { cause: Box::new(cause) },
            crate::RunSqlError::Posture { cause } => SurfaceFailure::Miswired { cause: Box::new(cause) },
            // The composition root refuses at startup a listed source that takes no raw statement,
            // so only an adapter contradicting its own declaration, or a library caller that skipped
            // that refusal, reaches these. Reported as a wiring defect rather than panicking,
            // because a port that CAN return them is a port whose contract says it might.
            crate::RunSqlError::NoAcceptingSource => SurfaceFailure::Miswired {
                cause: Box::new(crate::RunSqlError::<B::Error>::NoAcceptingSource),
            },
            crate::RunSqlError::Unplanned => SurfaceFailure::Miswired {
                cause: Box::new(crate::RunSqlError::<B::Error>::Unplanned),
            },
            crate::RunSqlError::Unlisted => SurfaceFailure::Miswired {
                cause: Box::new(crate::RunSqlError::<B::Error>::Unlisted),
            },
        });
        // Same ordering as `answer`, every outcome and failure reaching it, so a raw call is recorded
        // exactly as reliably as a certified one.
        let (labels, delegated) = (JobLabels::of(context), noting.delegated());
        let record = match answered {
            Ok(ref answered) => CallRecord::of_raw(
                context.chain(),
                statement,
                answered.outcome(),
                answered.executed_until(),
                answered.executed_as(),
            ),
            Err(ref failure) => CallRecord::failed_raw(context.chain(), statement, failure.as_str()),
        };
        self.sink.record(
            &record
                .naming_client(context.client())
                .admitted_by(context.verifier())
                .labelled(&labels)
                .delegating(&delegated),
        );
        answered.map(crate::AnsweredRaw::into_outcome)
    }

    fn run_remote_leg(
        &self,
        context: &RequestContext,
        leg: sutura_domain::plan::remote::LegWire,
        params: Vec<sutura_domain::warehouse::ParamValue>,
        deadline: Deadline,
    ) -> Result<sutura_domain::plan::remote::RemoteLegOutcome, SurfaceFailure> {
        // ONE snapshot for the whole call, `answer`'s own reason: a refresh landing mid-call must
        // not hand this leg a second pin to certify against.
        let snapshot = self.snapshot();
        let noting = NotingBroker::over(&self.broker);
        let ran = crate::run_remote_leg::<W, _, C>(
            snapshot.get(),
            leg,
            params,
            context,
            &noting,
            &self.warehouses,
            deadline,
            &self.spend_ledger,
        )
        .map_err(|error| match error {
            // Identical to `answer`'s own match, variant for variant: the error type is the same
            // `ServiceError<W::Error, B::Error, C::Error>`, and a transport tells the two call kinds
            // apart by which method it called, not by a different failure vocabulary.
            ServiceError::MissingExecution => SurfaceFailure::Miswired {
                cause: Box::new(sutura_domain::warehouse::execution::MissingExecution),
            },
            ServiceError::Compile { cause } => SurfaceFailure::Compile { cause: Box::new(cause) },
            ServiceError::Warehouse { cause } => SurfaceFailure::Warehouse { cause: Box::new(cause) },
            ServiceError::Broker { cause } => broker_failure(Box::new(cause)),
            ServiceError::Credentials { cause } => SurfaceFailure::Miswired { cause: Box::new(cause) },
            ServiceError::Posture { cause } => SurfaceFailure::Miswired { cause: Box::new(cause) },
            ServiceError::Combine { cause } => SurfaceFailure::Warehouse { cause: Box::new(cause) },
            ServiceError::Miswired { cause } => SurfaceFailure::Miswired { cause: Box::new(cause) },
            ServiceError::Unreadable { cause } => SurfaceFailure::Warehouse { cause: Box::new(cause) },
            ServiceError::AnswersDoNotCertify { cause } => SurfaceFailure::Warehouse { cause: Box::new(cause) },
        });
        // Same ordering as `answer` and `run_sql`: every outcome and failure reaches this line
        // before the result returns.
        let (labels, delegated) = (JobLabels::of(context), noting.delegated());
        let record = match ran {
            Ok(ref ran) => CallRecord::of_remote_leg(context.chain(), ran.outcome(), ran.executed_until()),
            Err(ref failure) => CallRecord::failed(context.chain(), failure.as_str()),
        };
        self.sink.record(
            &record
                .naming_client(context.client())
                .admitted_by(context.verifier())
                .labelled(&labels)
                .delegating(&delegated),
        );
        ran.map(crate::RanRemoteLeg::into_outcome)
    }

    fn spend_headroom_bytes(&self) -> Option<u64> {
        self.spend_ledger.headroom_bytes(std::time::Instant::now())
    }

    fn spent_bytes_total(&self) -> Option<u64> {
        self.spend_ledger.spent_bytes_total()
    }

    fn hidden_models(
        &self,
        context: &RequestContext,
        pinned: &PinnedDefinitions,
        deadline: Deadline,
    ) -> Result<HiddenModels, SurfaceFailure> {
        self.visibility.as_ref().map_or_else(
            || Ok(HiddenModels::none()),
            |visibility| visibility.hidden_from(&self.broker, &self.warehouses, context, pinned, deadline),
        )
    }

    fn worker_slots_wanted(&self) -> Option<&WorkerSlotsWanted> {
        self.combiner.worker_slots_wanted()
    }

    fn catalog_status(&self) -> sutura_domain::pinned::CatalogLoadStatus {
        self.catalog_status.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set_catalog_status(&self, status: sutura_domain::pinned::CatalogLoadStatus) {
        *self.catalog_status.write().unwrap_or_else(PoisonError::into_inner) = status;
    }

    fn per_catalog_status(&self) -> Vec<sutura_domain::pinned::PerCatalogStatus> {
        self.per_catalog_status.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn set_per_catalog_status(&self, status: Vec<sutura_domain::pinned::PerCatalogStatus>) {
        *self.per_catalog_status.write().unwrap_or_else(PoisonError::into_inner) = status;
    }
}

mod search;

mod debug;

#[cfg(test)]
mod tests;
