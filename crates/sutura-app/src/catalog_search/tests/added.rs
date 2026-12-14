use std::sync::Arc;
use std::time::{Duration, Instant};

use super::super::SearchProvider;
use super::Paged;
use sutura_domain::catalog::{
    CatalogSearch, CatalogSearchFacet, CatalogSearchFilter, CatalogSearchPage, CatalogSearchRefusal, CatalogSearchRequest,
};
use sutura_domain::warehouse::deadline::{Budget, Deadline};

#[test]
fn bare_and_urn_platform_values_compare_as_the_same_filter() {
    assert_eq!(super::super::canonical_filter_value("platform", "oracle"), "oracle");
    assert_eq!(
        super::super::canonical_filter_value("platform", "urn:li:dataPlatform:oracle"),
        "oracle"
    );
}

#[test]
fn a_zero_hit_provider_does_not_cancel_a_platform_known_by_another_provider() {
    use std::collections::{BTreeMap, BTreeSet};
    use sutura_domain::catalog::CatalogSearchFacetCounts;
    use sutura_domain::model::ModelName;

    let request = CatalogSearchRequest::new(
        None,
        CatalogSearchFilter::new(None, Some("oracle".into()), None, None),
        10,
        None,
        vec![ModelName::parse("orders").unwrap()],
    )
    .unwrap();
    let mut active = BTreeMap::from([(String::from("unknown"), Some(String::from("next")))]);
    let mut pages = Vec::new();
    super::super::retain_valid_filter_refusals(
        vec![(String::from("unknown"), "platform", vec![String::from("hive")])],
        BTreeSet::from([String::from("oracle")]),
        true,
        &request,
        &mut active,
        &mut pages,
    )
    .unwrap();
    assert!(active.is_empty());
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].1.facets(), &CatalogSearchFacetCounts::default());
}

#[test]
fn an_unsupported_inventory_does_not_veto_a_mixed_provider_filter() {
    use std::collections::{BTreeMap, BTreeSet};

    let request = CatalogSearchRequest::new(
        None,
        CatalogSearchFilter::new(None, Some("markdown".into()), None, None),
        10,
        None,
        vec![sutura_domain::model::ModelName::parse("visible").unwrap()],
    )
    .unwrap();
    let mut active = BTreeMap::from([
        (String::from("datahub"), Some(String::from("next"))),
        (String::from("local"), Some(String::from("next-local"))),
    ]);
    let mut pages = Vec::new();
    super::super::retain_valid_filter_refusals(
        vec![(String::from("datahub"), "platform", vec![String::from("hive")])],
        BTreeSet::new(),
        false,
        &request,
        &mut active,
        &mut pages,
    )
    .unwrap();

    assert_eq!(
        active,
        BTreeMap::from([(String::from("local"), Some(String::from("next-local")))])
    );
    assert!(
        pages.is_empty(),
        "the unresolved refusal cannot contribute a successful empty page"
    );
}

#[test]
fn unsupported_filter_refusals_do_not_become_complete_empty_pages() {
    use std::collections::{BTreeMap, BTreeSet};
    use sutura_domain::catalog::{CatalogSearchFacet, CatalogSearchFilter, CatalogSearchRequest, CatalogSearchSubtype};
    use sutura_domain::model::ModelName;

    let cases = [
        (
            "subtype",
            CatalogSearchFilter::new(Some(CatalogSearchSubtype::Table), None, None, None),
        ),
        (
            "domain",
            CatalogSearchFilter::new(None, None, Some(String::from("missing")), None),
        ),
        (
            "has",
            CatalogSearchFilter::new(None, None, None, Some(CatalogSearchFacet::Lineage)),
        ),
    ];
    for (field, filter) in cases {
        let request = CatalogSearchRequest::new(None, filter, 10, None, vec![ModelName::parse("visible").unwrap()]).unwrap();
        let mut active = BTreeMap::from([(String::from("provider"), None)]);
        let mut pages = Vec::new();
        super::super::retain_valid_filter_refusals(
            vec![(String::from("provider"), field, vec![String::from("known")])],
            BTreeSet::new(),
            false,
            &request,
            &mut active,
            &mut pages,
        )
        .unwrap();
        assert!(pages.is_empty(), "{field} refusal must not synthesize a complete empty page");
        assert!(
            active.is_empty(),
            "{field} refusal must not leave a refused provider in the cursor"
        );
    }
}

#[test]
fn federated_platform_refusal_remains_partial_across_healthy_provider_pages() {
    use crate::catalog_search_cursor::CursorCodec;
    use crate::catalog_search_identity::SearchOwnership;
    use crate::catalog_search_merge::MergeOrder;
    use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
    use sutura_domain::catalog::{Definitions, Description, Model};
    use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
    use sutura_domain::model::{ModelName, QualifiedTable, SourceName};
    use sutura_domain::pinned::view::ScopedView;
    use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

    struct InvalidPlatform;

    impl CatalogSearch for InvalidPlatform {
        type Error = std::io::Error;

        fn refusal(&self, _request: &CatalogSearchRequest) -> Option<CatalogSearchRefusal> {
            Some(CatalogSearchRefusal::invalid_filter("platform", [String::from("oracle")]))
        }

        fn search(&self, _request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
            Err(std::io::Error::other("refusal should stop provider search"))
        }
    }

    let source = SourceName::parse("metadata").expect("source");
    let models: Vec<_> = ["refused", "a", "b"]
        .into_iter()
        .map(|name| {
            Model::new(
                ModelName::parse(name).expect("name"),
                source.clone(),
                QualifiedTable::parse(name).expect("table"),
                Vec::<sutura_domain::catalog::Column>::new(),
                Description::parse("").expect("description"),
            )
        })
        .collect();
    let mut ownership = SearchOwnership::default();
    ownership.record("refused", [&models[0]]).expect("owner");
    ownership.record("healthy", [&models[1], &models[2]]).expect("owner");
    let definitions = Definitions::assemble(models, Vec::new(), Vec::new()).expect("definitions");
    let capabilities = MetadataCapabilities::of(
        DefinitionCapabilities::of([DefinitionKind::Structure]),
        KnowledgeCapabilities::none(),
    );
    let pinned = PinnedDefinitions::pin(
        DefinitionVersion::parse("v1").expect("version"),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source, Contribution::of(capabilities)),
    )
    .expect("pin");
    let view = ScopedView::everything(&pinned);
    let providers = vec![
        SearchProvider::new(String::from("refused"), Arc::new(InvalidPlatform)),
        SearchProvider::new(String::from("healthy"), Arc::new(Paged(true))),
    ];
    let request = CatalogSearchRequest::new(
        None,
        CatalogSearchFilter::new(None, Some(String::from("missing")), None, None),
        1,
        None,
        Vec::new(),
    )
    .expect("request");
    let codec = CursorCodec::new([7; 32]);
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget"));
    let first = super::super::search(
        &providers,
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &codec,
        None,
        deadline,
    )
    .expect("partial first page");
    assert!(!first.complete);
    assert!(first.after.is_some());
    assert_eq!(
        first.per_catalog[0].coverage,
        sutura_domain::catalog::CatalogSearchFacetCoverage::Unavailable
    );
    assert_eq!(
        first.facet_coverage,
        sutura_domain::catalog::CatalogSearchFacetCoverage::Unavailable
    );
    let first_failure = first
        .failed
        .iter()
        .map(|failure| serde_json::to_value(failure).expect("failure"))
        .find(|failure| failure["reason"] == "invalid_filter")
        .expect("invalid filter failure");
    assert_eq!(first_failure["catalog"], "refused");
    assert_eq!(first_failure["field"], "platform");
    assert_eq!(first_failure["allowed_values"], serde_json::json!(["oracle"]));

    let second = super::super::search(
        &providers,
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &codec,
        first.after.as_deref(),
        deadline,
    )
    .expect("partial terminal page");
    assert!(!second.complete);
    assert!(second.after.is_none());
    assert_eq!(
        second.facet_coverage,
        sutura_domain::catalog::CatalogSearchFacetCoverage::Unavailable
    );
    let second_failure = second
        .failed
        .iter()
        .map(|failure| serde_json::to_value(failure).expect("failure"))
        .find(|failure| failure["reason"] == "invalid_filter")
        .expect("invalid filter remains present");
    assert_eq!(second_failure["catalog"], "refused");
    assert_eq!(second_failure["field"], "platform");
    assert_eq!(second_failure["allowed_values"], serde_json::json!(["oracle"]));
}

struct MissingFacetMapping;

impl CatalogSearch for MissingFacetMapping {
    type Error = std::io::Error;

    fn refusal(&self, _request: &CatalogSearchRequest) -> Option<CatalogSearchRefusal> {
        Some(CatalogSearchRefusal::FacetNotConfigured {
            facet: CatalogSearchFacet::DataContract,
            setting: "data_contract_property",
        })
    }

    fn search(&self, _request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
        Err(std::io::Error::other("preflight should stop before I/O"))
    }
}

fn single_warehouse() -> (
    crate::catalog_search_identity::SearchOwnership,
    sutura_domain::pinned::PinnedDefinitions,
) {
    use crate::catalog_search_identity::SearchOwnership;
    use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
    use sutura_domain::catalog::{Definitions, Description, Model};
    use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
    use sutura_domain::model::{ModelName, SourceName, TableName};
    use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

    let source = SourceName::parse("metadata").expect("source");
    let model = Model::discovery_only(
        ModelName::parse("orders").expect("model"),
        TableName::parse("orders").expect("table"),
        Vec::<sutura_domain::catalog::Column>::new(),
        Description::default(),
    );
    let mut ownership = SearchOwnership::default();
    ownership.record("warehouse", [&model]).expect("owner");
    let definitions = Definitions::assemble(vec![model], Vec::new(), Vec::new()).expect("definitions");
    let capabilities = MetadataCapabilities::of(
        DefinitionCapabilities::of([DefinitionKind::Structure]),
        KnowledgeCapabilities::none(),
    );
    let pinned = PinnedDefinitions::pin(
        DefinitionVersion::parse("v1").expect("version"),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source, Contribution::of(capabilities)),
    )
    .expect("pin");
    (ownership, pinned)
}

#[test]
fn unconfigured_facet_has_a_named_failure_and_no_cursor() {
    use crate::catalog_search_cursor::CursorCodec;
    use crate::catalog_search_merge::MergeOrder;
    use sutura_domain::pinned::view::ScopedView;

    let (ownership, pinned) = single_warehouse();
    let view = ScopedView::everything(&pinned);
    let providers = vec![SearchProvider::new(String::from("warehouse"), Arc::new(MissingFacetMapping))];
    let request = CatalogSearchRequest::new(
        None,
        CatalogSearchFilter::new(None, None, None, Some(CatalogSearchFacet::DataContract)),
        10,
        None,
        Vec::new(),
    )
    .expect("request");
    let page = super::super::search(
        &providers,
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &CursorCodec::new([9; 32]),
        None,
        Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget")),
    )
    .expect("a provider limitation is reported in the page");
    let failure = page.failed.first().expect("configuration failure is named");
    let failure = serde_json::to_value(failure).expect("serializes");
    assert_eq!(failure["reason"], "facet_not_configured");
    assert_eq!(failure["setting"], "data_contract_property");
    assert!(page.after.is_none());
    assert!(!page.complete);
}

#[test]
fn unconfigured_facet_refusal_persists_while_a_healthy_provider_pages() {
    use crate::catalog_search_cursor::CursorCodec;
    use crate::catalog_search_identity::SearchOwnership;
    use crate::catalog_search_merge::MergeOrder;
    use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
    use sutura_domain::catalog::{Definitions, Description, Model};
    use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
    use sutura_domain::model::{ModelName, QualifiedTable, SourceName};
    use sutura_domain::pinned::view::ScopedView;
    use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

    let source = SourceName::parse("metadata").expect("source");
    let models: Vec<_> = ["orders", "a", "b"]
        .into_iter()
        .map(|name| {
            Model::new(
                ModelName::parse(name).expect("name"),
                source.clone(),
                QualifiedTable::parse(name).expect("table"),
                Vec::<sutura_domain::catalog::Column>::new(),
                Description::parse("").expect("description"),
            )
        })
        .collect();
    let mut ownership = SearchOwnership::default();
    ownership.record("warehouse", [&models[0]]).expect("owner");
    ownership.record("healthy", [&models[1], &models[2]]).expect("owner");
    let definitions = Definitions::assemble(models, Vec::new(), Vec::new()).expect("definitions");
    let capabilities = MetadataCapabilities::of(
        DefinitionCapabilities::of([DefinitionKind::Structure]),
        KnowledgeCapabilities::none(),
    );
    let pinned = PinnedDefinitions::pin(
        DefinitionVersion::parse("v1").expect("version"),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source, Contribution::of(capabilities)),
    )
    .expect("pin");
    let view = ScopedView::everything(&pinned);
    let providers = vec![
        SearchProvider::new(String::from("warehouse"), Arc::new(MissingFacetMapping)),
        SearchProvider::new(String::from("healthy"), Arc::new(Paged(true))),
    ];
    let request = CatalogSearchRequest::new(
        None,
        CatalogSearchFilter::new(None, None, None, Some(CatalogSearchFacet::DataContract)),
        1,
        None,
        Vec::new(),
    )
    .expect("request");
    let codec = CursorCodec::new([8; 32]);
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget"));
    let first = super::super::search(
        &providers,
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &codec,
        None,
        deadline,
    )
    .expect("first healthy page with named refusal");
    assert!(first.after.is_some());
    assert!(!first.complete);
    assert!(
        first
            .failed
            .iter()
            .any(|failure| serde_json::to_value(failure).expect("serializes")["setting"] == "data_contract_property")
    );

    let second = super::super::search(
        &providers,
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &codec,
        first.after.as_deref(),
        deadline,
    )
    .expect("terminal healthy page with repeated refusal");
    assert!(second.after.is_none());
    assert!(!second.complete);
    assert!(
        second
            .failed
            .iter()
            .any(|failure| serde_json::to_value(failure).expect("serializes")["setting"] == "data_contract_property")
    );
}

struct EmptyPlatform;

impl CatalogSearch for EmptyPlatform {
    type Error = std::io::Error;

    fn loaded_platform_count(&self, platform: &str, visible: &[sutura_domain::model::ModelName]) -> Option<u32> {
        assert_eq!(platform, "oracle");
        assert_eq!(visible.len(), 1);
        Some(1)
    }

    fn search(&self, _request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
        Ok(CatalogSearchPage::new(
            Vec::new(),
            sutura_domain::catalog::CatalogSearchFacetCounts::default(),
            None,
            true,
            0,
        ))
    }
}

#[test]
fn zero_hits_report_loaded_platform_count_separately() {
    use crate::catalog_search_cursor::CursorCodec;
    use crate::catalog_search_merge::MergeOrder;
    use sutura_domain::pinned::view::ScopedView;

    let (ownership, pinned) = single_warehouse();
    let view = ScopedView::everything(&pinned);
    let request = CatalogSearchRequest::new(
        Some("no_match".into()),
        CatalogSearchFilter::new(None, Some("oracle".into()), None, None),
        10,
        None,
        Vec::new(),
    )
    .expect("request");
    let page = super::super::search(
        &[SearchProvider::new(String::from("warehouse"), Arc::new(EmptyPlatform))],
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &CursorCodec::new([9; 32]),
        None,
        Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget")),
    )
    .expect("empty page");
    assert_eq!(page.hits.len(), 0);
    assert_eq!(page.per_catalog[0].loaded_platform_count, Some(1));
    assert_eq!(
        page.per_catalog[0].counts,
        sutura_domain::catalog::CatalogSearchFacetCounts::default()
    );
}
