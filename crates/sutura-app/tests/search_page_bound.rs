#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use sutura_app::catalog_search::{SearchProvider, search};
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

    struct SparseWalk {
        cycle: bool,
        finish: Option<usize>,
        fail_first: bool,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl CatalogSearch for SparseWalk {
        type Error = std::io::Error;

        fn search(&self, _request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
            let count = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            if self.fail_first && count == 1 {
                return Err(std::io::Error::other("temporary"));
            }
            let complete = self.finish == Some(count);
            let after = (!complete).then(|| {
                if self.cycle {
                    format!("{}", count & 1)
                } else {
                    count.to_string()
                }
            });
            let hits = if complete {
                vec![sutura_domain::catalog::CatalogSearchHit::new(
                    ModelName::parse("customers").map_err(std::io::Error::other)?,
                    String::from("healthy"),
                )]
            } else {
                Vec::new()
            };
            Ok(CatalogSearchPage::new(
                hits,
                sutura_domain::catalog::CatalogSearchFacetCounts::default(),
                after,
                complete,
                0,
            ))
        }
    }

    fn call(
        providers: &[SearchProvider],
        ownership: &SearchOwnership,
        view: &ScopedView<'_>,
        request: &CatalogSearchRequest,
        codec: &CursorCodec,
        after: Option<&str>,
    ) -> serde_json::Value {
        let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(30)).unwrap());
        serde_json::to_value(
            search(
                providers,
                false,
                ownership,
                view,
                request,
                MergeOrder::Grouped,
                codec,
                after,
                deadline,
            )
            .unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn sparse_provider_walks_end_at_a_named_bound_or_finish() {
        for (cycle, finish, expected_calls) in [(true, None, 128), (false, None, 128), (false, Some(4), 4)] {
            let (ownership, pinned) = fixture(&[("warehouse", "customers")]);
            let view = ScopedView::everything(&pinned);
            let fake = Arc::new(SparseWalk {
                cycle,
                finish,
                fail_first: false,
                calls: std::sync::atomic::AtomicUsize::new(0),
            });
            let providers = [SearchProvider::new(
                String::from("warehouse"),
                Arc::<SparseWalk>::clone(&fake),
            )];
            let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).unwrap();
            let codec = CursorCodec::generate().unwrap();
            let mut page = serde_json::Value::Null;
            for page_number in 1..=128 {
                page = call(&providers, &ownership, &view, &request, &codec, page["after"].as_str());
                if page["after"].is_null() {
                    assert_eq!(page_number, expected_calls);
                    assert_eq!(page["complete"], finish.is_some());
                    if finish.is_none() {
                        assert_eq!(page["failed"][0]["reason"], "page_limit");
                    }
                    break;
                }
            }
            assert!(page["after"].is_null(), "the walk must terminate");
            assert_eq!(fake.calls.load(std::sync::atomic::Ordering::SeqCst), expected_calls);
        }
    }

    #[test]
    fn a_bounded_provider_does_not_stop_a_healthy_sibling() {
        let (ownership, pinned) = fixture(&[("warehouse", "orders"), ("healthy", "customers")]);
        let view = ScopedView::everything(&pinned);
        let stuck = Arc::new(SparseWalk {
            cycle: true,
            finish: None,
            fail_first: false,
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let healthy = Arc::new(SparseWalk {
            cycle: false,
            finish: Some(129),
            fail_first: true,
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let providers = [
            SearchProvider::new(String::from("warehouse"), Arc::<SparseWalk>::clone(&stuck)),
            SearchProvider::new(String::from("healthy"), Arc::<SparseWalk>::clone(&healthy)),
        ];
        let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).unwrap();
        let codec = CursorCodec::generate().unwrap();
        let mut page = serde_json::Value::Null;
        for number in 1..=129 {
            page = call(&providers, &ownership, &view, &request, &codec, page["after"].as_str());
            if number >= 128 {
                assert_eq!(page["failed"][0]["reason"], "page_limit");
            }
            assert_eq!(page["after"].is_null(), number == 129);
        }
        assert_eq!(stuck.calls.load(std::sync::atomic::Ordering::SeqCst), 128);
        assert_eq!(healthy.calls.load(std::sync::atomic::Ordering::SeqCst), 129);
        assert_eq!(page["hits"][0]["hit"]["name"], "customers");
    }
}
