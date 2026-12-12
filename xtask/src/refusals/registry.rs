//! The enrolled subjects themselves, kept apart from the gate that reads them.
//!
//! Widening [`ENROLLED`] is a diff here and nowhere else - see `crate::refusals`'s own module doc
//! for the direction this list does NOT hold: a refusal-shaped enum nobody enrols is subject to
//! nothing. The `const _` assertion below is the one property enrolling a subject cannot violate
//! silently: two subjects sharing an allow file would share their exceptions.

use super::declared::{Subject, variants};

/// Where the enum is declared. A constant so a move fails this gate loudly rather than making it
/// check nothing. `pub(super)`: the query subject's own fixture in `refusals::tests` is built from
/// the same path, so the real and fixture declarations cannot drift apart unnoticed.
pub(super) const DECLARED_IN: &str = "crates/sutura-domain/src/query.rs";

/// Where a query variant with no name evidence is argued for. `pub(super)` for the same reason as
/// [`DECLARED_IN`].
pub(super) const ALLOW_FILE: &str = "devco/refusals-unprovoked-allow";

/// One refused question: a caller asked something this deployment does not answer.
const QUERY: Subject = Subject {
    name: "RefusalReason",
    declared_in: DECLARED_IN,
    allow_file: ALLOW_FILE,
    // 23: `github.com/telekom/sutura#777` added `TopNotFederated`, then replaced it with
    // `TopOverUncertifiedRows` once the two-case rule made the blanket refusal's arm unreachable -
    // a straight substitution, so the count was unchanged. 22 since `docs/adr/0040` DELETED
    // `LegsDecideIdentityDifferently`: a cross-posture federated answer is disclosed per leg
    // instead, so there is no question left for that variant to refuse. 23 since
    // `telekom/sutura#780` ADDED `CrossModelRatioNotExecutable`: a ratio term naming another fact
    // model loads and is refused at plan time rather than mis-planned against the wrong table.
    // 24 since `telekom/sutura#967` ADDED `FederationLinkCompound`: a relationship crossing into a
    // remote data system with more than one join key is refused under its own name, because the
    // combiner links two legs on a single column. 26:
    // `github.com/telekom/sutura#968` added `MetricsSpanDifferentModels` and
    // `MultiMetricNotExecutable` for a question naming more than one metric. 27: this diff
    // removed `MultiMetricNotExecutable` (every multi-metric question that shares model, time,
    // grain and dimensions now executes as one grouped statement) and added `TooManyMetrics` (the
    // count over `MAX_METRICS`, checked before any agreement) and `DuplicateMetricName` (a metric
    // named twice, refused rather than de-duplicated) - a net of +1 over the 26 above. 28: this
    // diff also added `MultiMetricFederationNotExecutable` - a multi-metric question that also
    // reaches a remote dimension is refused by name rather than silently planned as a federated
    // answer over only the first metric named. 29: this diff also added
    // `MultiMetricTopNotExecutable` - `top` names no metric to rank by, and this build's two
    // rendering paths disagreed about which measure it meant once there was more than one.
    // 30: questions over the filter-count limit refuse before parsing their items. 30 still,
    // since `telekom/sutura#780`'s `docs/adr/0002` second amendment ADDED `CrossModelRatioWithoutSharedCalendar`
    // and REMOVED `CrossModelRatioNotExecutable` - a straight substitution, the same mechanism
    // line 24's `TopNotFederated` → `TopOverUncertifiedRows` already used: a cross-model ratio
    // whose metric declares no shared calendar is refused under its own name, and the variant
    // that used to refuse EVERY such ratio unconditionally is retired rather than kept
    // unreachable once a declared, reachable calendar made part of that ratio's domain
    // executable. 32: the same amendment's two-statement plan ADDED
    // `CrossModelRatioSpansSources` (a second fact or calendar off the metric's source) and
    // `CrossModelRatioWithoutSharedDimension` (no dimension both facts link to), each a shape the
    // two fact legs cannot be built for, refused by name rather than planned. 31: the distinct-key
    // pull-up REMOVED `MeasureDoesNotFederate` - a distinct count across two sources is answered
    // from the distinct keys the fact leg carries, so no site raises it any more. 32 since
    // `FederationLinkTypeMismatch`: a crossing whose two declared key types are different known
    // kinds is refused at plan time. 34 since `BillToNotAllowed` and `NoBillingProject`: a job whose
    // payer was named where none is taken, or cannot be decided, is refused before it runs. 36 since
    // `DimensionNotConformed` and `QuestionNeedsTooManyLegs`, declared ahead of the planner that
    // raises them. 38 since `PlanNeedsTooManyLookupLegs` and `CrossModelRatioNeedsOneLookupLeg`,
    // declared ahead of the planner change that raises them (`telekom/sutura#1342`). 36 since the
    // drill-across planner RETIRED `MetricsSpanDifferentModels` and
    // `MultiMetricFederationNotExecutable`: a question over several metrics is planned as one arm
    // each and joined above, so neither shape is refused. 35 since the lookup-leg planner DELETED
    // `FederationLinkAmbiguous` (two relationships into one remote model are two lookup legs);
    // `PlanSpansTooManySources` stays and now counts the distinct data systems one answer reads
    // against four. 36 since `AddressOutsideDomains` (`telekom/sutura#1554`) refuses an address
    // outside a `domain_delegation` source's `address_domains`. 35 since the planner DELETED
    // `FederationLinkCompound` (`telekom/sutura#1490`): a compound crossing key links on every part.
    // `telekom/sutura#1493` then DELETED `CrossModelRatioNeedsOneLookupLeg` and ADDED
    // `CrossModelRatioLinkAmbiguous`: a ratio is served over several lookup legs, and a second fact
    // whose relationships do not name one per leg is refused. 34 since `telekom/sutura#1471` DELETED
    // `CrossModelRatioSpansSources`: a second fact on another data system joins the calendar listed
    // there, and every leg's source counts against the source ceiling.
    // 33 remains after the multi-metric planner DELETED `MultiMetricTopNotExecutable`: a whole-question
    // top is now carried through the drill-across plan and applied after the join.
    // 34 since `telekom/sutura#137` ADDED `RemoteLegNotCertified`: a remote leg received at the serving
    // node, uncertified against this node's own pinned bundle for any reason - a digest mismatch, an
    // undeclared table, relationship, column or grain, or a source this node will not run a remote leg
    // through at all - collapses to this one closed code, naming the source and nothing else.
    // 35 since `WorkersNotReady` was ADDED: a question that goes across, waited for other nodes as
    // `server.nodes.wait_for_workers_seconds` declares, and found none ready - the one besides
    // `SourceUnavailable` a caller may retry. 36 since `NodeLost` was ADDED: a question that went
    // across lost a node it was planned onto while it ran, and is retryable as well. 37 since
    // `MetadataOnlyModel` refuses a visible metric whose model has no executable source.
    variants: variants(37),
};

/// One refused deployment: the settings are not fit to serve and the process does not start.
const STARTUP: Subject = Subject {
    name: "NotFitToServe",
    declared_in: "crates/sutura-config/src/settings/posture.rs",
    allow_file: "devco/startup-refusals-unprovoked-allow",
    // 17: `DelegationWithoutDirectInbound` (#1230), a delegation exchange declared on a deployment
    // that verifies no `direct` caller. 19: `AgentSurfaceWithoutInboundIdentity` and
    // `AgentSurfaceOverAnImpersonatingSource` (#1293), where `/mcp` may not run without leg 1. 21:
    // `QuerySurfaceWithoutInboundIdentity` and `QuerySurfaceOverAnImpersonatingSource` (#1400), where
    // `/v1` may not run without leg 1. 23: `InboundTokenAtPoolUnacknowledged` and
    // `InboundTokenAtPoolWithoutEffect`, a `direct` workload-identity source with no delegation hop
    // and its acknowledgement. 24: `DelegationToTheDeploymentsOwnAudience`, a last hop asking for
    // the deployment's own audience. 25: `FlightSurfaceWithoutDirectInbound`, the Flight transport
    // declared on a deployment that verifies no `direct` caller - it must verify the exchanged
    // token as its own caller, the same reason `/mcp` and `/v1` carry this refusal. 26:
    // `NodeDelegationToTheDeploymentsOwnAudience`, the deployment's own audience for a `node`
    // source's last hop. 27: `InboundAudienceIsTheIssuer`, a `direct` audience that is its own
    // authorization server's issuer. 32: `WorkerDeclaresSources`, `WorkerDeclaresCatalogs`,
    // `WorkerWithoutNodeAuthority`, `WorkerWithAgentSurface` and `WorkerWithFlightSurface`, what a
    // `server.role: worker` configuration may not declare. 33: `WorkersWaitNotBelowDeadline`, a wait
    // for other nodes that is not below the request timeout it would be spent inside. 34:
    // `RunSqlFederationNotCompiledIn`, `tools.run_sql.federation_allowed` on a build with no SQL parser.
    // 35: `RunSqlListsNoSource`, the raw tool on with no source listed for it to run over. 37:
    // `ReadingWorkerWithoutSources` and `ReadingWorkerWithoutCatalog`, a `server.role:
    // reading-worker` configuration that declares no source or no catalog. 38:
    // `DeclaredNodeReadsUndeclaredSource` (#828), a `server.nodes` peer naming a source alias this
    // deployment's own `sources:` section does not declare. 39: `ReadingNodeWithoutInboundIdentity`
    // (#828), a `server.nodes` peer reading a declared source on a deployment that verifies no caller.
    // 40: `ReadingWorkerBigQueryOutsideAPool` (#828), a reading worker declaring a `BigQuery` source
    // that federates at no pool, so it has no forwarded token to read a partition with.
    // 42: `HashBucketsOnTheOnlySource` and `HashBucketsReadByNoNode` (#828), a hash-bucket opt-in
    // with no other source to federate with or no peer to read its buckets. 43:
    // `ReadingWorkerOracleWithoutFlashback` (#828), a reading worker declaring an Oracle source that
    // does not declare `split: flashback`, so no partition of it is read at a snapshot. 45:
    // `FlashbackOnTheOnlySource` and `FlashbackReadByNoNode` (#828), a `split: flashback` opt-in
    // with no other source to federate with or no peer to read its buckets. 56:
    // named-verifier identity, path and source-admission combinations (#1890) replace the
    // five `AlsoAccept` variants; the common audience/header checks cover every verifier.
    // 57: `CallerGoogleTokenVerifier` refuses token forwarding without Google-tokeninfo admission.
    // 61 (#2089): `RequiresGatewayUnknown`, `RequiresGatewayNotBehindGateway` and
    // `RequiresGatewayNotInAuthorization`, a `direct` verifier's `requires_gateway` naming no
    // verifier, a non-`behind-gateway` one, or one that does not read `Authorization`; and
    // `RequiresGatewayHeaderCollision`, that same verifier's own `token_header` naming
    // `Authorization` too. 62 (#2089): `RequiresGatewayTokenHeaderCollidesWithVerifier`, that
    // `token_header` naming a header another declared verifier already reads.
    variants: variants(62),
};

/// One refused deployment again, and from the other side of the boot: the settings were fit and the
/// pinned bundle is not validated, so `verify_and_validate` refuses and the process does not start.
///
/// **The asymmetry `github.com/telekom/sutura#428` is about.** A `RefusalReason` refuses one
/// question; this refuses the whole deployment, and until it was enrolled the only thing holding
/// its variants was whether an author happened to look. Every variant is named by a test or excused
/// in the allow file, so a new one cannot arrive unnamed. 8: `FederatedModelUntyped`, the schema
/// set's untyped-model refusal; 9 adds unsupported or conflicting text policies;
/// 10 names a certified metric reading a protected column; 11 two models over one physical column
/// pinning different known collations.
const VALIDATION: Subject = Subject {
    name: "NotValidated",
    declared_in: "crates/sutura-domain/src/pinned/not_validated.rs",
    allow_file: "devco/validation-refusals-unprovoked-allow",
    variants: variants(11),
};

/// One refused raw statement: `docs/adr/0013`'s tool, off by default, with its own narrower
/// vocabulary - a row cap, a data-system volume bound, a statement that did not complete, the
/// data system refusing at the identity/authorization level, and (`telekom/sutura#1144`) the
/// asker's own per-request deadline running out, and a statement over more than one source while
/// federation is not allowed. A deployment the raw tool does not serve is a startup refusal, not
/// one of these. Never `RefusalReason`'s: that vocabulary is keyed to a compiled plan, and a raw
/// statement has none.
const RAW: Subject = Subject {
    name: "RawRefusalReason",
    declared_in: "crates/sutura-domain/src/raw.rs",
    allow_file: "devco/raw-refusals-unprovoked-allow",
    variants: variants(12),
};

/// One refused TLS configuration: the certificate and key `sutura_config::TlsMaterial` parsed are
/// not usable material, and the process does not bind the socket.
///
/// `github.com/telekom/sutura#654` is the enrolment this was missing. All seven were named only at
/// their construction sites, which `named_in` does not count - only a `#[cfg(test)]` region does.
/// `NoCertificate` now is, by an assertion added to an existing test rather than a new one.
/// `NoKey`, `Malformed` and `NotConfigurable` are excused in `devco/tls-refusals-unprovoked-allow`
/// instead of tested: each is provokable (a working test for every one was written and verified
/// red then green by hand), but a brand new `#[test] fn` naming one is a test over PRODUCTION
/// CODE THIS DIFF DID NOT CHANGE, and `xtask/src/causality.rs` correctly refuses that as coverage
/// rather than a regression test - the allow file's own header records the reasoning per variant.
const TLS: Subject = Subject {
    name: "TlsNotUsable",
    declared_in: "crates/sutura-http/src/tls.rs",
    allow_file: "devco/tls-refusals-unprovoked-allow",
    variants: variants(8),
};

/// One refused `delegation` on a source entry: missing, on a shared entry, over an endpoint in the
/// clear, or a `node` source that is not impersonating. Enrolled with its fourth variant (#137).
const DELEGATION: Subject = Subject {
    name: "InvalidDelegation",
    declared_in: "crates/sutura-config/src/sources/placement.rs",
    allow_file: "devco/delegation-refusals-unprovoked-allow",
    variants: variants(4),
};

/// One refused `operator.api_group`: not a lowercase DNS subdomain, or one with no dot, so
/// `sutura-operator` does not start.
const API_GROUP: Subject = Subject {
    name: "InvalidApiGroup",
    declared_in: "crates/sutura-config/src/operator.rs",
    allow_file: "devco/api-group-refusals-unprovoked-allow",
    variants: variants(2),
};

/// One refused worker pool: its `min` above its `max`, or its `spec` naming a Deployment other than
/// the two the operator started with (#1680 finding 4).
const POOL: Subject = Subject {
    name: "InvalidPool",
    declared_in: "crates/sutura-operator/src/lib.rs",
    allow_file: "devco/pool-refusals-unprovoked-allow",
    variants: variants(3),
};

/// One refused worker task: its rows passed the federated row ceiling, or its source-reading grant
/// did not name its leg/source/partition or had passed its expiry (Decisions 4-5).
const WORKER: Subject = Subject {
    name: "WorkerRefusal",
    declared_in: "crates/sutura-exec-datafusion/src/combine/across/ceiling.rs",
    allow_file: "devco/worker-refusals-unprovoked-allow",
    variants: variants(3),
};

/// A catalog provider declines a facet or a filter.
const CATALOG_SEARCH: Subject = Subject {
    name: "CatalogSearchRefusal",
    declared_in: "crates/sutura-domain/src/catalog/search.rs",
    allow_file: "devco/catalog-search-refusals-unprovoked-allow",
    variants: variants(2),
};

/// Every enum this gate reads. Widening it is a diff here and nowhere else; see `crate::refusals`'s
/// module doc for the direction this list does NOT hold.
pub(super) const ENROLLED: [&Subject; 10] = [
    &QUERY,
    &STARTUP,
    &VALIDATION,
    &RAW,
    &TLS,
    &DELEGATION,
    &API_GROUP,
    &POOL,
    &WORKER,
    &CATALOG_SEARCH,
];

/// Two subjects sharing one allow file would share their exceptions, and
/// `startup_exceptions_are_validated_and_do_not_cross_enum_boundaries` is the rule that forbids
/// it - a rule nothing compared until now, and invisible while every allow file was empty. This
/// is the check that matters once one of them holds an entry, not the count of how many do. A
/// `const` block, so a duplicated path fails the build rather than a run.
#[expect(
    clippy::indexing_slicing,
    reason = "const-evaluated and guarded by the loop bound: an out-of-range index here is a compile error, not a panic in a run"
)]
const _: () = {
    let mut outer = 0_usize;
    while outer < ENROLLED.len() {
        let mut inner = outer + 1;
        while inner < ENROLLED.len() {
            assert!(
                !same_path(ENROLLED[outer].allow_file, ENROLLED[inner].allow_file),
                "two enrolled subjects share an allow file, so their exceptions would cross"
            );
            inner += 1;
        }
        outer += 1;
    }
};

/// Byte equality on two paths, in a `const` context.
#[expect(
    clippy::indexing_slicing,
    reason = "const-evaluated and guarded by the loop bound: an out-of-range index here is a compile error, not a panic in a run"
)]
const fn same_path(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    if left.len() != right.len() {
        return false;
    }
    let mut at = 0_usize;
    while at < left.len() {
        if left[at] != right[at] {
            return false;
        }
        at += 1;
    }
    true
}
