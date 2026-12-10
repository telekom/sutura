use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{ProviderResult, SearchProvider, fan_out};
use sutura_domain::catalog::{
    CatalogSearch, CatalogSearchFacet, CatalogSearchFilter, CatalogSearchPage, CatalogSearchRefusal, CatalogSearchRequest,
};
use sutura_domain::warehouse::deadline::{Budget, Deadline};

#[test]
fn bare_and_urn_platform_values_compare_as_the_same_filter() {
    assert_eq!(super::canonical_filter_value("platform", "oracle"), "oracle");
    assert_eq!(
        super::canonical_filter_value("platform", "urn:li:dataPlatform:oracle"),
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
    super::retain_valid_filter_refusals(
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
    super::retain_valid_filter_refusals(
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
    assert_eq!(pages.len(), 1, "the locally unsupported provider contributes an empty page");
}

struct Fake(bool);

impl CatalogSearch for Fake {
    type Error = std::io::Error;

    fn search(&self, _request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
        if self.0 {
            Ok(CatalogSearchPage::new(
                Vec::new(),
                sutura_domain::catalog::CatalogSearchFacetCounts::default(),
                None,
                true,
                0,
            ))
        } else {
            Err(std::io::Error::other("provider unavailable"))
        }
    }
}

#[test]
fn failed_provider_does_not_hide_the_other_page() {
    let first = SearchProvider::new(String::from("first"), Arc::new(Fake(false)));
    let second = SearchProvider::new(String::from("second"), Arc::new(Fake(true)));
    let request = CatalogSearchRequest::new(
        None,
        CatalogSearchFilter::default(),
        10,
        None,
        vec![sutura_domain::model::ModelName::parse("visible").expect("name")],
    )
    .expect("valid request");
    let deadline = Deadline::opened_at(
        Instant::now(),
        Budget::parse(Duration::from_secs(5)).expect("positive budget"),
    );
    let pages = fan_out(&[(&first, request.clone()), (&second, request)], deadline);
    assert_eq!(pages.len(), 2);
    assert!(matches!(pages[0].1, ProviderResult::Unavailable));
    assert!(matches!(pages[1].1, ProviderResult::Page(_)));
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
    let page = super::search(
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
    assert_eq!(failure.reason, "facet_not_configured");
    assert_eq!(failure.setting, Some("data_contract_property"));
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
    let first = super::search(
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
            .any(|failure| failure.setting == Some("data_contract_property"))
    );

    let second = super::search(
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
            .any(|failure| failure.setting == Some("data_contract_property"))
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
    let page = super::search(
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

struct Paged(bool);

impl CatalogSearch for Paged {
    type Error = std::io::Error;

    fn search(&self, request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
        use sutura_domain::catalog::CatalogSearchHit;
        use sutura_domain::model::ModelName;
        let (names, after, complete) = match (self.0, request.after()) {
            (true, None) => (vec!["a"], Some(String::from("next")), false),
            (true, Some(_)) => (vec!["b"], None, true),
            (false, _) => (vec!["a", "c"], None, true),
        };
        let hits = names
            .into_iter()
            .map(|name| CatalogSearchHit::new(ModelName::parse(name).expect("fixture name"), String::new()))
            .collect();
        Ok(CatalogSearchPage::new(
            hits,
            sutura_domain::catalog::CatalogSearchFacetCounts::default(),
            after,
            complete,
            0,
        ))
    }
}

#[test]
fn one_cursor_walks_all_catalogs_without_repeating_a_duplicate() {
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
    let models: Vec<_> = ["a", "b", "c"]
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
    ownership.record("first", [&models[0], &models[1]]).expect("serializes");
    ownership.record("second", [&models[0], &models[2]]).expect("serializes");
    let definitions = Definitions::assemble(models, Vec::new(), Vec::new()).expect("models assemble");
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
    .expect("pinned");
    let view = ScopedView::everything(&pinned);
    let providers = vec![
        SearchProvider::new(String::from("first"), Arc::new(Paged(true))),
        SearchProvider::new(String::from("second"), Arc::new(Paged(false))),
    ];
    let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
    let codec = CursorCodec::new([7; 32]);
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget"));
    let first = super::search(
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
    .expect("first page");
    let second = super::search(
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
    .expect("second page");
    let names: Vec<_> = first
        .hits
        .iter()
        .chain(&second.hits)
        .map(|hit| hit.hit().name().as_str())
        .collect();
    assert_eq!(names, ["a", "c", "b"]);
    assert!(second.after.is_none());
    let registry = super::SearchRegistry::new(providers, ownership, pinned.digest().as_str().to_owned(), codec);
    let lower = registry
        .search(
            &view,
            &request,
            MergeOrder::Grouped,
            false,
            Some(&[String::from("second")]),
            None,
            deadline,
        )
        .expect("lower-only page");
    let names: Vec<_> = lower.hits.iter().map(|hit| hit.hit().name().as_str()).collect();
    assert_eq!(names, ["a", "c"]);
}

#[test]
fn selected_provider_cannot_claim_an_unbound_losing_name() {
    use crate::catalog_search_cursor::CursorCodec;
    use crate::catalog_search_identity::SearchOwnership;
    use crate::catalog_search_merge::MergeOrder;
    use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
    use sutura_domain::catalog::{Definitions, Description, Model};
    use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
    use sutura_domain::model::{ModelName, SourceName, TableName};
    use sutura_domain::pinned::view::ScopedView;
    use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

    let models: Vec<_> = ["a", "c"]
        .into_iter()
        .map(|name| {
            Model::discovery_only(
                ModelName::parse(name).expect("name"),
                TableName::parse(name).expect("table"),
                Vec::<sutura_domain::catalog::Column>::new(),
                Description::default(),
            )
        })
        .collect();
    let mut ownership = SearchOwnership::default();
    ownership.record("first", [&models[0]]).expect("ownership");
    ownership.record("second", &models).expect("ownership");
    let definitions = Definitions::assemble(models, Vec::new(), Vec::new()).expect("models");
    let capabilities = MetadataCapabilities::of(
        DefinitionCapabilities::of([DefinitionKind::Structure]),
        KnowledgeCapabilities::none(),
    );
    let pinned = PinnedDefinitions::pin(
        DefinitionVersion::parse("v1").expect("version"),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(SourceName::parse("metadata").expect("source"), Contribution::of(capabilities)),
    )
    .expect("pinned");
    let registry = super::SearchRegistry::new(
        vec![
            SearchProvider::new(String::from("first"), Arc::new(Paged(true))),
            SearchProvider::new(String::from("second"), Arc::new(Paged(false))),
        ],
        ownership,
        pinned.digest().as_str().to_owned(),
        CursorCodec::new([7; 32]),
    );
    let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget"));
    let page = registry
        .search(
            &ScopedView::everything(&pinned),
            &request,
            MergeOrder::Grouped,
            false,
            Some(&[String::from("second")]),
            None,
            deadline,
        )
        .expect("page");
    let names: Vec<_> = page.hits.iter().map(|hit| hit.hit().name().as_str()).collect();
    assert_eq!(names, ["c"]);
}
