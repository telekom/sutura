#![forbid(unsafe_code)]
#![expect(clippy::expect_used, reason = "the benchmark aborts on an invalid fixture")]

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sutura_app::Warehouses;
use sutura_app::surface::{LocalService, Surface as _};
use sutura_app::visibility::CatalogVisibility;
use sutura_config::StaticCredentialBroker;
use sutura_domain::audit::AuditSink;
use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use sutura_domain::catalog::{Definitions, Description, Model};
use sutura_domain::identity::{PrincipalChain, RequestContext, Subject};
use sutura_domain::knowledge::KnowledgeCapabilities;
use sutura_domain::model::{ColumnName, ModelName, QualifiedTable, SourceName, TableName};
use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};
use sutura_domain::source::{AcknowledgementReason, SharedIdentityDeclared, SourcePosture};
use sutura_domain::visibility::{CallerListing, VisibleTables};
use sutura_domain::warehouse::deadline::{Budget, Deadline};
use sutura_exec_datafusion::{DataFusionWarehouse, WorkingSet};

#[global_allocator]
static ALLOC: divan::AllocProfiler = divan::AllocProfiler::system();

const TABLES: usize = 8192;

struct Listing;

impl CallerListing for Listing {
    type Error = std::convert::Infallible;

    fn visible_to(
        &self,
        _credential: &sutura_domain::identity::Presented,
        _deadline: Deadline,
    ) -> Result<VisibleTables, Self::Error> {
        Ok(VisibleTables::of(
            (0..TABLES)
                .map(|index| QualifiedTable::parse(format!("dataset.table_{index}")).expect("bench table is valid"))
                .collect::<BTreeSet<_>>(),
        ))
    }
}

struct DiscardingAudit;

impl AuditSink for DiscardingAudit {
    fn record(&self, _record: &sutura_domain::audit::CallRecord<'_>) {}
}

type BenchSurface =
    LocalService<DataFusionWarehouse, DiscardingAudit, StaticCredentialBroker, sutura_domain::plan::RefusingCombiner>;

struct Fixture {
    surface: BenchSurface,
    definitions: Arc<PinnedDefinitions>,
    caller: RequestContext,
    budget: Budget,
}

fn fixture() -> Fixture {
    let source = SourceName::parse("visibility").expect("bench source is valid");
    let declared = SharedIdentityDeclared::of(
        AcknowledgementReason::parse("the benchmark reads its in-process fixture as one shared identity")
            .expect("bench acknowledgement is valid"),
    );
    let posture = SourcePosture::SharedServiceUser {
        declared: declared.clone(),
    };
    let model = Model::new(
        ModelName::parse("orders").expect("bench model is valid"),
        source.clone(),
        TableName::parse("orders").expect("bench table is valid"),
        [ColumnName::parse("order_id").expect("bench column is valid")],
        Description::default(),
    );
    let definitions = Definitions::assemble(vec![model], Vec::new(), Vec::new()).expect("bench definitions are valid");
    let pinned = PinnedDefinitions::pin(
        DefinitionVersion::parse("visibility-bench").expect("bench version is valid"),
        definitions,
        sutura_domain::knowledge::Knowledge::none(),
        ContributionManifest::single(
            source.clone(),
            Contribution::of(MetadataCapabilities::of(
                DefinitionCapabilities::of([DefinitionKind::Structure]),
                KnowledgeCapabilities::none(),
            )),
        ),
    )
    .expect("bench definitions pin");
    let warehouse = DataFusionWarehouse::new(
        source.clone(),
        posture,
        WorkingSet::of_bytes(NonZeroUsize::new(1024 * 1024 * 1024).expect("bench working set is positive")),
    )
    .expect("bench warehouse starts");
    let broker = StaticCredentialBroker::for_one_shared_source(source.clone(), declared);
    let visibility = CatalogVisibility::new().listing(source, Listing);
    let surface = LocalService::start_pinned(
        pinned,
        Warehouses::of(warehouse),
        DiscardingAudit,
        broker,
        sutura_domain::plan::RefusingCombiner,
        1024 * 1024 * 1024,
    )
    .expect("bench service starts")
    .with_catalog_visibility(visibility);
    let caller = RequestContext::of(PrincipalChain::of(Subject::TheDeploymentItself));
    let budget = Budget::parse(Duration::from_secs(600)).expect("bench deadline is positive");
    let definitions = surface.definitions();
    let orders = ModelName::parse("orders").expect("bench model is valid");
    let first = Deadline::opened_at(Instant::now(), budget);
    let hidden = surface
        .hidden_models(&caller, &definitions, first)
        .expect("the fixture cache warms");
    assert!(hidden.hides(&orders), "the fixture listing hides the benchmark model");
    assert!(
        !surface.catalog_dials(&caller),
        "the fixture listing is warm before measurement"
    );
    Fixture {
        surface,
        definitions,
        caller,
        budget,
    }
}

#[divan::bench(threads = [1, 4, 16])]
fn warm_visibility_listing(bencher: divan::Bencher) {
    let fixture = fixture();
    bencher.bench(|| {
        let dials = fixture.surface.catalog_dials(&fixture.caller);
        let hidden = fixture.surface.hidden_models(
            &fixture.caller,
            &fixture.definitions,
            Deadline::opened_at(Instant::now(), fixture.budget),
        );
        divan::black_box((dials, hidden))
    });
}

fn main() {
    sutura_dev::bench_venue::print();
    divan::main();
}
