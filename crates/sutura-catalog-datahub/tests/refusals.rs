#![forbid(unsafe_code)]
//! Every reachable `DataHubError` refusal on a dataset that `src/tests.rs` does not provoke, each
//! driven through the public [`SemanticCatalog::load`] port over a stub reader and asserted by
//! variant, the contract a caller matches on.
//!
//! Not provoked, because no snapshot reaches them: `Knowledge` (this adapter supplies
//! `KnowledgeInput::none()`) and `Digest`.
//!
//! Each `..._is_refused` test below runs with `strict: true` - today's hard refusal, reproduced on
//! demand (`github.com/telekom/sutura#2138` part a). Each has a `..._is_skipped_by_default` sibling
//! that loads the SAME input at `strict`'s default (`false`) and asserts the graceful outcome
//! (skip-and-report, at the finest grain the input allows) instead of an `Err`.
//!
//! Wrapped in `#[cfg(test)] mod tests` so `allow-expect-in-tests` reaches the helpers, the shape
//! `tests/http_reader.rs` uses.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sutura_catalog_datahub::document::{ColumnMetadata, DatasetAspect, Snapshot};
    use sutura_catalog_datahub::{AspectReader, DataHubCatalog, DataHubError, Skip, SkipReason};
    use sutura_domain::model::SourceName;
    use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};

    /// A reader that serves exactly the snapshot a test hands it.
    struct Stub(Snapshot);

    impl AspectReader for Stub {
        fn read(&self) -> Result<Snapshot, DataHubError> {
            Ok(self.0.clone())
        }
    }

    fn dataset(table: &str, platform: &str, description: &str) -> DatasetAspect {
        DatasetAspect::new(
            table.to_owned(),
            platform.to_owned(),
            vec![String::from("order_id")],
            description.to_owned(),
        )
    }

    /// Loads one dataset through a catalog that maps only the `bigquery` platform, **in
    /// `strict: true` mode** - today's hard refusal, which every `..._is_refused` test below
    /// exercises. Its non-strict counterpart is [`graceful`]: same input, `strict` left at its
    /// default (`false`), asserting skip-and-report rather than `Err`
    /// (`github.com/telekom/sutura#2138` part a).
    fn refused(dataset: DatasetAspect) -> Option<DataHubError> {
        let source = SourceName::parse("local").expect("a test name is a name");
        let sources = BTreeMap::from([(String::from("bigquery"), source.clone())]);
        let version = DefinitionVersion::parse("test").expect("a test version is a version");
        let snapshot = Snapshot::new(vec![dataset], Vec::new(), Vec::new());
        DataHubCatalog::new(source, version, sources, Stub(snapshot))
            .with_strict(true)
            .load()
            .err()
    }

    /// [`refused`]'s non-strict twin: same single-dataset shape, default (non-strict) mode, load
    /// does not error - returns the surviving model count plus the one [`Skip`] the load reported.
    fn graceful(dataset: DatasetAspect) -> (usize, Skip) {
        let source = SourceName::parse("local").expect("a test name is a name");
        let sources = BTreeMap::from([(String::from("bigquery"), source.clone())]);
        let version = DefinitionVersion::parse("test").expect("a test version is a version");
        let snapshot = Snapshot::new(vec![dataset], Vec::new(), Vec::new());
        let catalog = DataHubCatalog::new(source, version, sources, Stub(snapshot));
        let pinned = catalog.load().expect("non-strict mode skips rather than refuses");
        let report = catalog.last_report().expect("a load that skipped something reports it");
        assert_eq!(report.len(), 1, "exactly one skip is expected for this fixture");
        (pinned.definitions().models().len(), report.skips()[0].clone())
    }

    #[test]
    fn a_dataset_on_an_unmapped_platform_is_refused() {
        let outcome = refused(dataset("orders", "postgres", "Orders."));
        assert!(
            matches!(outcome, Some(DataHubError::UnknownPlatform { ref platform, .. }) if platform == "postgres"),
            "{outcome:?}"
        );
    }

    /// [`a_dataset_on_an_unmapped_platform_is_refused`]'s non-strict counterpart: the dataset is
    /// the only one in the bundle, so no model survives, but the load succeeds and reports why.
    #[test]
    fn a_dataset_on_an_unmapped_platform_is_skipped_by_default() {
        let (models, skip) = graceful(dataset("orders", "postgres", "Orders."));
        assert_eq!(models, 0, "the only dataset's platform is unmapped, so no model survives");
        assert!(
            matches!(skip.reason(), SkipReason::UnmappedPlatform { platform } if platform == "postgres"),
            "{:?}",
            skip.reason()
        );
    }

    #[test]
    fn a_dataset_with_an_unparseable_name_is_refused() {
        let source = SourceName::parse("local").expect("a test name is a name");
        let sources = BTreeMap::from([(String::from("9lake"), source.clone())]);
        let version = DefinitionVersion::parse("test").expect("a test version is a version");
        let snapshot = Snapshot::new(vec![dataset("orders", "9lake", "Orders.")], Vec::new(), Vec::new());
        let outcome = DataHubCatalog::new(source, version, sources, Stub(snapshot))
            .with_strict(true)
            .load()
            .err();
        assert!(
            matches!(outcome, Some(DataHubError::Identifier { kind: "model", ref value, .. }) if value == "9lake__orders"),
            "{outcome:?}"
        );
    }

    /// [`a_dataset_with_an_unparseable_name_is_refused`]'s non-strict counterpart: the unparseable
    /// name drops the whole model (no finer grain to drop to), the load still succeeds.
    #[test]
    fn a_dataset_with_an_unparseable_name_is_skipped_by_default() {
        let source = SourceName::parse("local").expect("a test name is a name");
        let sources = BTreeMap::from([(String::from("9lake"), source.clone())]);
        let version = DefinitionVersion::parse("test").expect("a test version is a version");
        let snapshot = Snapshot::new(vec![dataset("orders", "9lake", "Orders.")], Vec::new(), Vec::new());
        let catalog = DataHubCatalog::new(source, version, sources, Stub(snapshot));
        let pinned = catalog.load().expect("non-strict mode skips rather than refuses");
        assert_eq!(pinned.definitions().models().len(), 0, "the unparseable name leaves no model");
        let report = catalog.last_report().expect("a load that skipped something reports it");
        assert_eq!(report.len(), 1);
        assert!(
            matches!(report.skips()[0].reason(), SkipReason::InvalidModelName),
            "{:?}",
            report.skips()[0].reason()
        );
    }

    #[test]
    fn a_dataset_with_an_unusable_description_is_refused() {
        let outcome = refused(dataset("orders", "bigquery", "Bad\u{85}description"));
        assert!(
            matches!(outcome, Some(DataHubError::Description { ref on, .. }) if on == "bigquery__orders"),
            "{outcome:?}"
        );
    }

    /// [`a_dataset_with_an_unusable_description_is_refused`]'s non-strict counterpart: the model
    /// survives with an empty description rather than being dropped - only the description itself
    /// is unusable, not the dataset's other fields.
    #[test]
    fn a_dataset_with_an_unusable_description_is_skipped_by_default() {
        let (models, skip) = graceful(dataset("orders", "bigquery", "Bad\u{85}description"));
        assert_eq!(models, 1, "the model survives, only its description is dropped");
        assert!(matches!(skip.reason(), SkipReason::InvalidDescription), "{:?}", skip.reason());
        assert_eq!(skip.label(), "bigquery__orders");
    }

    #[test]
    fn a_column_with_an_unusable_description_is_refused() {
        let orders = dataset("orders", "bigquery", "Orders.").with_column_metadata([(
            String::from("order_id"),
            ColumnMetadata::new(None, Some(String::from("Bad\u{85}description"))),
        )]);
        let outcome = refused(orders);
        assert!(
            matches!(outcome, Some(DataHubError::ColumnDescription { ref column, .. }) if column.as_str() == "order_id"),
            "{outcome:?}"
        );
    }

    /// [`a_column_with_an_unusable_description_is_refused`]'s non-strict counterpart: both the
    /// model and the column survive, only the column's description is dropped.
    #[test]
    fn a_column_with_an_unusable_description_is_skipped_by_default() {
        let orders = dataset("orders", "bigquery", "Orders.").with_column_metadata([(
            String::from("order_id"),
            ColumnMetadata::new(None, Some(String::from("Bad\u{85}description"))),
        )]);
        let (models, skip) = graceful(orders);
        assert_eq!(models, 1, "the model and its column survive, only the description is dropped");
        assert!(
            matches!(skip.reason(), SkipReason::InvalidColumnDescription { column } if column.as_str() == "order_id"),
            "{:?}",
            skip.reason()
        );
    }
}
