#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use sutura_app::catalog_search::{FederatedPage, SearchProvider, search};
    use sutura_app::catalog_search_cursor::CursorCodec;
    use sutura_app::catalog_search_identity::SearchOwnership;
    use sutura_app::catalog_search_merge::MergeOrder;
    use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
    use sutura_domain::catalog::{CatalogSearch, CatalogSearchFilter, CatalogSearchPage, CatalogSearchRequest};
    use sutura_domain::catalog::{Definitions, Description, Model};
    use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
    use sutura_domain::model::{ModelName, SourceName, TableName};
    use sutura_domain::pinned::view::ScopedView;
    use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};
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

    fn wire_page(page: FederatedPage) -> serde_json::Value {
        serde_json::to_value(page).expect("page serializes")
    }

    #[test]
    fn a_permanently_failing_provider_gets_only_one_cursor_retry() {
        let (ownership, pinned) = fixture(&[("warehouse", "orders")]);
        let view = ScopedView::everything(&pinned);
        let providers = [SearchProvider::new(String::from("warehouse"), Arc::new(FailsTwice))];
        let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
        let codec = CursorCodec::generate().expect("fixture key");
        let first = search(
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
        .map(wire_page)
        .expect("first provider failure is recoverable");
        assert_eq!(first["complete"], false);
        assert!(first["after"].is_string());

        let second = search(
            &providers,
            false,
            &ownership,
            &view,
            &request,
            MergeOrder::Grouped,
            &codec,
            first["after"].as_str(),
            search_deadline(),
        )
        .map(wire_page)
        .expect("second provider failure is bounded");
        assert_eq!(second["complete"], false);
        assert!(second["after"].is_null());
    }

    #[test]
    fn a_transient_provider_failure_can_recover_on_its_cursor_retry() {
        let (ownership, pinned) = fixture(&[("warehouse", "orders")]);
        let view = ScopedView::everything(&pinned);
        let providers = [SearchProvider::new(
            String::from("warehouse"),
            Arc::new(Scripted {
                call: std::sync::atomic::AtomicUsize::new(0),
                transient_failures: true,
            }),
        )];
        let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
        let codec = CursorCodec::generate().expect("fixture key");
        let first = search(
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
        .map(wire_page)
        .expect("first provider failure is reported");
        assert_eq!(first["complete"], false);
        assert!(first["after"].is_string());

        let second = search(
            &providers,
            false,
            &ownership,
            &view,
            &request,
            MergeOrder::Grouped,
            &codec,
            first["after"].as_str(),
            search_deadline(),
        )
        .map(wire_page)
        .expect("provider recovers on retry");
        assert_eq!(second["complete"], true);
        assert_eq!(second["failed"], serde_json::json!([]));
        let third = search(
            &providers,
            false,
            &ownership,
            &view,
            &request,
            MergeOrder::Grouped,
            &codec,
            second["after"].as_str(),
            search_deadline(),
        )
        .map(wire_page)
        .expect("later transient failure receives a fresh retry");
        assert_eq!(third["complete"], false);
        assert!(third["after"].is_string());
        let fourth = search(
            &providers,
            false,
            &ownership,
            &view,
            &request,
            MergeOrder::Grouped,
            &codec,
            third["after"].as_str(),
            search_deadline(),
        )
        .map(wire_page)
        .expect("the next consecutive failure is terminal");
        assert_eq!(fourth["complete"], false);
        assert!(fourth["after"].is_null());
    }

    fn fixture(entries: &[(&str, &str)]) -> (SearchOwnership, PinnedDefinitions) {
        let source = SourceName::parse("metadata").expect("source");
        let mut ownership = SearchOwnership::default();
        let mut models = Vec::with_capacity(entries.len());
        for (provider, table) in entries {
            let model = Model::discovery_only(
                ModelName::parse(table).expect("model"),
                TableName::parse(table).expect("table"),
                Vec::<sutura_domain::catalog::Column>::new(),
                Description::default(),
            );
            ownership.record(provider, [&model]).expect("owner");
            models.push(model);
        }
        let definitions = Definitions::assemble(models, Vec::new(), Vec::new()).expect("definitions");
        let caps = MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure]),
            KnowledgeCapabilities::none(),
        );
        let snapshot = PinnedDefinitions::pin(
            DefinitionVersion::parse("v1").expect("version"),
            definitions,
            Knowledge::none(),
            ContributionManifest::single(source, Contribution::of(caps)),
        )
        .expect("snapshot");
        (ownership, snapshot)
    }

    #[test]
    fn a_retired_provider_remains_reported_until_the_other_provider_finishes() {
        let (ownership, pinned) = fixture(&[("warehouse", "orders"), ("second", "customers")]);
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
        let codec = CursorCodec::generate().expect("fixture key");
        let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
        let mut prior = serde_json::Value::Null;
        for page in 0..4 {
            let result = search(
                &providers,
                false,
                &ownership,
                &view,
                &request,
                MergeOrder::Grouped,
                &codec,
                prior["after"].as_str(),
                search_deadline(),
            )
            .map(wire_page)
            .expect("the healthy provider can keep paging");
            assert_eq!(result["complete"], false);
            assert!(
                result["failed"]
                    .as_array()
                    .expect("failures")
                    .iter()
                    .any(|failure| failure["catalog"] == "warehouse")
            );
            assert_eq!(result["after"].is_null(), page == 3);
            prior = result;
        }
    }
}
