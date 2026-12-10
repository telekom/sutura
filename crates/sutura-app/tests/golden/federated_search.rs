//! Federation decisions are tested once against fake providers, above the catalog port.

use std::sync::Arc;
use std::time::{Duration, Instant};

use sutura_app::catalog_search::{SearchProvider, search};
use sutura_app::catalog_search_cursor::CursorCodec;
use sutura_app::catalog_search_identity::SearchOwnership;
use sutura_app::catalog_search_merge::MergeOrder;
use sutura_domain::catalog::{
    CatalogSearch, CatalogSearchFacetCounts, CatalogSearchFilter, CatalogSearchHit, CatalogSearchPage, CatalogSearchRequest,
};
use sutura_domain::model::ModelName;
use sutura_domain::pinned::{SemanticCatalog as _, view::ScopedView};
use sutura_domain::warehouse::deadline::{Budget, Deadline};

struct Fake {
    first: Vec<&'static str>,
    next: Vec<&'static str>,
    fails: bool,
}

impl CatalogSearch for Fake {
    type Error = std::io::Error;

    fn search(&self, request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
        if self.fails {
            return Err(std::io::Error::other("unavailable"));
        }
        let first = request.after().is_none();
        let hits = if first { &self.first } else { &self.next }
            .iter()
            .map(|name| CatalogSearchHit::new(ModelName::parse(name).expect("fixture name"), String::from("fixture")))
            .collect();
        let after = (first && !self.next.is_empty()).then(|| String::from("next"));
        let complete = after.is_none();
        Ok(CatalogSearchPage::new(
            hits,
            CatalogSearchFacetCounts::default(),
            after,
            complete,
            0,
        ))
    }
}

#[test]
fn federated_search_pages_keep_precedence_and_do_not_repeat() {
    let pinned = crate::support::two_source_catalog().load().expect("fixture catalog");
    let view = ScopedView::everything(&pinned);
    let subscriptions = view.model(&ModelName::parse("subscriptions").expect("name")).expect("model");
    let customers = view.model(&ModelName::parse("customers").expect("name")).expect("model");
    let mut ownership = SearchOwnership::default();
    ownership.record("first", [subscriptions]).expect("serializes");
    ownership.record("second", [subscriptions, customers]).expect("serializes");
    let providers = vec![
        SearchProvider::new(
            String::from("first"),
            Arc::new(Fake {
                first: vec![],
                next: vec!["subscriptions"],
                fails: false,
            }),
        ),
        SearchProvider::new(
            String::from("second"),
            Arc::new(Fake {
                first: vec!["subscriptions", "customers"],
                next: vec![],
                fails: false,
            }),
        ),
    ];
    let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
    let codec = CursorCodec::generate().expect("entropy");
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget"));
    let first = serde_json::to_value(
        search(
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
        .expect("first page"),
    )
    .expect("JSON");
    assert_eq!(first["hits"][0]["catalog"], "first");
    assert_eq!(first["hits"][0]["matched_catalog"], "second");
    assert_eq!(first["hits"][0]["hidden_catalogs"][0], "second");
    let after = first["after"].as_str().expect("cursor");
    let second = serde_json::to_value(
        search(
            &providers,
            false,
            &ownership,
            &view,
            &request,
            MergeOrder::Grouped,
            &codec,
            Some(after),
            deadline,
        )
        .expect("second page"),
    )
    .expect("JSON");
    assert_eq!(second["hits"].as_array().expect("hits").len(), 0);
    assert!(second["after"].is_null());
}

#[test]
fn federated_search_reports_failed_catalog_beside_successful_hits() {
    let pinned = crate::support::two_source_catalog().load().expect("fixture catalog");
    let view = ScopedView::everything(&pinned);
    let mut ownership = SearchOwnership::default();
    ownership.record("good", view.models()).expect("serializes");
    let failed_model = view.model(&ModelName::parse("subscriptions").expect("name")).expect("model");
    ownership.record("failed", [failed_model]).expect("serializes");
    let providers = vec![
        SearchProvider::new(
            String::from("failed"),
            Arc::new(Fake {
                first: vec![],
                next: vec![],
                fails: true,
            }),
        ),
        SearchProvider::new(
            String::from("good"),
            Arc::new(Fake {
                first: vec!["customers"],
                next: vec![],
                fails: false,
            }),
        ),
    ];
    let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
    let codec = CursorCodec::generate().expect("entropy");
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget"));
    let result = serde_json::to_value(
        search(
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
        .expect("page"),
    )
    .expect("JSON");
    assert_eq!(result["complete"], false);
    assert_eq!(result["failed"][0]["catalog"], "failed");
    assert_eq!(result["hits"][0]["catalog"], "good");
}

#[test]
fn a_private_losing_description_cannot_match_or_leak_facets() {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
    use sutura_domain::catalog::{Audience, AudienceGrant, Definitions, Description, GrantedAudiences, Model};
    use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
    use sutura_domain::model::{AudienceId, SourceName, TableName};
    use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

    struct PrivateProvider(Arc<AtomicUsize>);
    impl CatalogSearch for PrivateProvider {
        type Error = std::io::Error;
        fn search(&self, _request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
            self.0.fetch_add(1, Ordering::Relaxed);
            let hit = CatalogSearchHit::new(
                ModelName::parse("orders").map_err(std::io::Error::other)?,
                String::from("private keyword"),
            );
            let facets = CatalogSearchFacetCounts::new(
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::from([(String::from("private_domain"), 1)]),
                BTreeMap::new(),
            );
            Ok(CatalogSearchPage::new(vec![hit], facets, None, true, 0))
        }
    }

    let source = SourceName::parse("source").expect("source");
    let model = |audience: Audience, description: &str| {
        Model::new(
            ModelName::parse("orders").expect("name"),
            source.clone(),
            TableName::parse("orders").expect("table"),
            Vec::<sutura_domain::catalog::Column>::new(),
            Description::parse(description).expect("description"),
        )
        .with_audience(audience)
    };
    let public = model(Audience::Open, "public description");
    let restricted = Audience::Restricted(
        AudienceGrant::parse(BTreeSet::from([AudienceId::parse("restricted").expect("id")])).expect("grant"),
    );
    let private = model(restricted, "private keyword");
    let different_table = Model::new(
        ModelName::parse("orders").expect("name"),
        source.clone(),
        TableName::parse("other_orders").expect("table"),
        Vec::<sutura_domain::catalog::Column>::new(),
        Description::parse("other table").expect("description"),
    );
    let mut ownership = SearchOwnership::default();
    ownership.record("public", [&public]).expect("serializes");
    ownership.record("duplicate", [&public]).expect("serializes");
    ownership.record("different", [&different_table]).expect("serializes");
    ownership.record("private", [&private]).expect("serializes");
    let definitions = Definitions::assemble(vec![public], Vec::new(), Vec::new()).expect("models");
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
    let view = ScopedView::granted_by(&pinned, GrantedAudiences::none());
    let identities = ownership.scoped(
        &view,
        &[String::from("public"), String::from("duplicate"), String::from("different")],
    );
    assert_eq!(identities.visible_for("duplicate").len(), 1);
    assert_eq!(identities.visible_for("different"), Vec::<ModelName>::new());
    let calls = Arc::new(AtomicUsize::new(0));
    let providers = vec![
        SearchProvider::new(
            String::from("public"),
            Arc::new(Fake {
                first: vec![],
                next: vec![],
                fails: false,
            }),
        ),
        SearchProvider::new(String::from("private"), Arc::new(PrivateProvider(Arc::clone(&calls)))),
        SearchProvider::new(String::from("different"), Arc::new(PrivateProvider(Arc::clone(&calls)))),
    ];
    let request = CatalogSearchRequest::new(
        Some(String::from("private")),
        CatalogSearchFilter::default(),
        10,
        None,
        Vec::new(),
    )
    .expect("request");
    let codec = CursorCodec::generate().expect("entropy");
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget"));
    let page = serde_json::to_value(
        search(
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
        .expect("page"),
    )
    .expect("JSON");
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert_eq!(page["hits"].as_array().expect("hits").len(), 0);
    assert_eq!(page["facets"]["domains"], serde_json::json!({}));
    assert_eq!(page["per_catalog"].as_array().expect("catalogs").len(), 1);
    assert_eq!(page["per_catalog"][0]["catalog"], "public");
}

#[test]
fn federated_order_facets_and_single_catalog_preserve_provider_results() {
    use std::collections::BTreeMap;
    use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
    use sutura_domain::catalog::{Definitions, Description, Model};
    use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
    use sutura_domain::model::{SourceName, TableName};
    use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

    struct Page(&'static [&'static str], u32);
    impl CatalogSearch for Page {
        type Error = std::io::Error;
        fn search(&self, _request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
            let hits = self
                .0
                .iter()
                .map(|name| CatalogSearchHit::new(ModelName::parse(name).expect("name"), String::new()))
                .collect();
            let facets = CatalogSearchFacetCounts::new(
                BTreeMap::new(),
                BTreeMap::new(),
                BTreeMap::from([(String::from("domain"), self.1)]),
                BTreeMap::new(),
            );
            Ok(CatalogSearchPage::new(hits, facets, None, true, 0))
        }
    }

    let models: Vec<_> = ["a", "b", "c", "d"]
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
    ownership.record("first", [&models[0], &models[1]]).expect("ownership");
    ownership.record("second", [&models[2], &models[3]]).expect("ownership");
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
    let view = ScopedView::everything(&pinned);
    let providers = vec![
        SearchProvider::new(String::from("first"), Arc::new(Page(&["b", "a"], 1))),
        SearchProvider::new(String::from("second"), Arc::new(Page(&["d", "c"], 2))),
    ];
    let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
    let codec = CursorCodec::generate().expect("entropy");
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget"));
    let run = |selected: &[SearchProvider], order| {
        serde_json::to_value(search(selected, false, &ownership, &view, &request, order, &codec, None, deadline).expect("page"))
            .expect("JSON")
    };
    let names = |page: &serde_json::Value| {
        page["hits"]
            .as_array()
            .expect("hits")
            .iter()
            .map(|hit| hit["hit"]["name"].as_str().expect("name").to_owned())
            .collect::<Vec<_>>()
    };
    let grouped = run(&providers, MergeOrder::Grouped);
    let interleaved = run(&providers, MergeOrder::Interleaved);
    assert_eq!(names(&grouped), ["b", "a", "d", "c"]);
    assert_eq!(names(&interleaved), ["b", "d", "a", "c"]);
    assert_eq!(grouped["facets"]["domains"]["domain"], 3);
    assert_eq!(grouped["per_catalog"][0]["counts"]["domains"]["domain"], 1);
    assert_eq!(grouped["per_catalog"][1]["counts"]["domains"]["domain"], 2);
    let single = run(&providers[1..], MergeOrder::Grouped);
    assert_eq!(names(&single), ["d", "c"]);
    assert_eq!(single["facets"]["domains"]["domain"], 2);
    assert_eq!(single["facets"], single["per_catalog"][0]["counts"]);
}
