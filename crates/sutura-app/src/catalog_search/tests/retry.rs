use std::sync::Arc;
use std::time::{Duration, Instant};

use super::single_warehouse;
use crate::catalog_search::SearchProvider;
use sutura_domain::catalog::{CatalogSearch, CatalogSearchFilter, CatalogSearchPage, CatalogSearchRequest};
use sutura_domain::warehouse::deadline::{Budget, Deadline};

struct FailsTwice;

impl CatalogSearch for FailsTwice {
    type Error = std::io::Error;

    fn search(&self, _request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
        Err(std::io::Error::other("provider unavailable"))
    }
}

struct Scripted {
    call: std::sync::atomic::AtomicUsize,
    transient_failures: bool,
}

impl CatalogSearch for Scripted {
    type Error = std::io::Error;

    fn search(&self, _request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
        let attempt = self.call.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if self.transient_failures && matches!(attempt, 0 | 2 | 3) {
            return Err(std::io::Error::other("temporary provider failure"));
        }
        let after = (attempt < 3).then(|| attempt.to_string());
        let complete = after.is_none();
        Ok(CatalogSearchPage::new(
            Vec::new(),
            sutura_domain::catalog::CatalogSearchFacetCounts::default(),
            after,
            complete,
            0,
        ))
    }
}

fn search_deadline() -> Deadline {
    Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget"))
}

#[test]
fn a_permanently_failing_provider_gets_only_one_cursor_retry() {
    use crate::catalog_search_cursor::CursorCodec;
    use crate::catalog_search_merge::MergeOrder;
    use sutura_domain::pinned::view::ScopedView;

    let (ownership, pinned) = single_warehouse();
    let view = ScopedView::everything(&pinned);
    let providers = [SearchProvider::new(String::from("warehouse"), Arc::new(FailsTwice))];
    let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
    let codec = CursorCodec::new([11; 32]);
    let first = crate::catalog_search::search(
        &providers,
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &codec,
        None,
        search_deadline(),
    )
    .expect("first provider failure is recoverable");
    assert!(!first.complete);
    assert!(first.after.is_some());

    let second = crate::catalog_search::search(
        &providers,
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &codec,
        first.after.as_deref(),
        search_deadline(),
    )
    .expect("second provider failure is bounded");
    assert!(!second.complete);
    assert!(second.after.is_none());
}

#[test]
fn a_transient_provider_failure_can_recover_on_its_cursor_retry() {
    use crate::catalog_search_cursor::CursorCodec;
    use crate::catalog_search_merge::MergeOrder;
    use sutura_domain::pinned::view::ScopedView;

    let (ownership, pinned) = single_warehouse();
    let view = ScopedView::everything(&pinned);
    let providers = [SearchProvider::new(
        String::from("warehouse"),
        Arc::new(Scripted {
            call: std::sync::atomic::AtomicUsize::new(0),
            transient_failures: true,
        }),
    )];
    let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
    let codec = CursorCodec::new([12; 32]);
    let first = crate::catalog_search::search(
        &providers,
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &codec,
        None,
        search_deadline(),
    )
    .expect("first provider failure is reported");
    assert!(!first.complete);
    assert!(first.after.is_some());

    let second = crate::catalog_search::search(
        &providers,
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &codec,
        first.after.as_deref(),
        search_deadline(),
    )
    .expect("provider recovers on retry");
    assert!(second.complete);
    assert!(second.failed.is_empty());
    let third = crate::catalog_search::search(
        &providers,
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &codec,
        second.after.as_deref(),
        search_deadline(),
    )
    .expect("later transient failure receives a fresh retry");
    assert!(!third.complete);
    assert!(third.after.is_some());
    let fourth = crate::catalog_search::search(
        &providers,
        false,
        &ownership,
        &view,
        &request,
        MergeOrder::Grouped,
        &codec,
        third.after.as_deref(),
        search_deadline(),
    )
    .expect("the next consecutive failure is terminal");
    assert!(!fourth.complete);
    assert!(fourth.after.is_none());
}

fn two_warehouses() -> (
    crate::catalog_search_identity::SearchOwnership,
    sutura_domain::pinned::PinnedDefinitions,
) {
    use sutura_domain::catalog::{Definitions, Description, Model};
    use sutura_domain::knowledge::Knowledge;
    use sutura_domain::model::{ModelName, TableName};
    use sutura_domain::pinned::PinnedDefinitions;

    let (mut ownership, pinned) = single_warehouse();
    let second = Model::discovery_only(
        ModelName::parse("customers").expect("model"),
        TableName::parse("customers").expect("table"),
        Vec::<sutura_domain::catalog::Column>::new(),
        Description::default(),
    );
    ownership.record("second", [&second]).expect("owner");
    let mut models: Vec<_> = pinned.definitions().models().values().cloned().collect();
    models.push(second);
    let definitions = Definitions::assemble(models, Vec::new(), Vec::new()).expect("definitions");
    let pinned = PinnedDefinitions::pin(
        pinned.version().clone(),
        definitions,
        Knowledge::none(),
        pinned.manifest().clone(),
    )
    .expect("pin");
    (ownership, pinned)
}

#[test]
fn a_retired_provider_remains_reported_until_the_other_provider_finishes() {
    use crate::catalog_search_cursor::CursorCodec;
    use crate::catalog_search_merge::MergeOrder;
    use sutura_domain::pinned::view::ScopedView;

    let (ownership, pinned) = two_warehouses();
    let view = ScopedView::everything(&pinned);
    let providers = [
        SearchProvider::new(String::from("warehouse"), Arc::new(FailsTwice)),
        SearchProvider::new(
            String::from("second"),
            Arc::new(Scripted {
                call: std::sync::atomic::AtomicUsize::new(0),
                transient_failures: false,
            }),
        ),
    ];
    let codec = CursorCodec::new([13; 32]);
    let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
    let mut after = None;
    for page in 0..4 {
        let result = crate::catalog_search::search(
            &providers,
            false,
            &ownership,
            &view,
            &request,
            MergeOrder::Grouped,
            &codec,
            after.as_deref(),
            search_deadline(),
        )
        .expect("the healthy provider can keep paging");
        assert!(!result.complete);
        assert!(result.failed.iter().any(|failure| failure.catalog == "warehouse"));
        after = result.after;
        assert_eq!(after.is_none(), page == 3);
    }
}
