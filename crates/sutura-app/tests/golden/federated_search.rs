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
