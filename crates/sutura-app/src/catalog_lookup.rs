//! Caller-scoped model lookup by its public name or its exact discovery dataset name.

use sutura_domain::catalog::Model;
use sutura_domain::model::ModelName;
use sutura_domain::pinned::view::ScopedView;

/// The exact raw dataset name matched more than one visible discovery model.
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
#[error("the discovery dataset name matches more than one visible model")]
pub struct AmbiguousModelIdentifier;

/// Finds a model visible in this caller's view by its canonical model name or exact dataset name.
///
/// Canonical names use the scoped map lookup first; discovery names are compared verbatim.
/// An ambiguous dataset name is refused rather than selecting whichever model sorts first.
pub fn visible_model_by_identifier<'a>(
    view: &ScopedView<'a>,
    identifier: &str,
) -> Result<Option<&'a Model>, AmbiguousModelIdentifier> {
    if let Ok(name) = ModelName::parse(identifier)
        && let Some(model) = view.model(&name)
    {
        return Ok(Some(model));
    }

    let mut matches = view.models().filter(|model| {
        model
            .table()
            .as_metadata_only_name()
            .is_some_and(|name| name.as_str() == identifier)
    });
    let Some(model) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Err(AmbiguousModelIdentifier);
    }
    Ok(Some(model))
}

#[cfg(test)]
mod tests {
    use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
    use sutura_domain::catalog::{Definitions, Description, Model};
    use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
    use sutura_domain::model::{MetadataName, ModelName, ModelTable, SourceName, TableName};
    use sutura_domain::pinned::view::ScopedView;
    use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

    use super::{AmbiguousModelIdentifier, visible_model_by_identifier};

    fn metadata_model(name: &str, dataset: &str) -> Model {
        Model::discovery_only(
            ModelName::parse(name).expect("a fixture model name parses"),
            ModelTable::MetadataOnly {
                name: TableName::parse(name).expect("a fixture table alias parses"),
                dataset_name: MetadataName::parse(dataset).expect("a fixture dataset name parses"),
                metadata_columns: Vec::new(),
                terms: Vec::new(),
                owners: Vec::new(),
            },
            Vec::<sutura_domain::catalog::Column>::new(),
            Description::parse("").expect("an empty description is valid"),
        )
    }

    fn view(models: Vec<Model>) -> PinnedDefinitions {
        let source = SourceName::parse("metadata").expect("a fixture source parses");
        let definitions = Definitions::assemble(models, Vec::new(), Vec::new()).expect("models assemble");
        let capabilities = MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure]),
            KnowledgeCapabilities::none(),
        );
        PinnedDefinitions::pin(
            DefinitionVersion::parse("metadata-1").expect("a fixture version parses"),
            definitions,
            Knowledge::none(),
            ContributionManifest::single(source, Contribution::of(capabilities)),
        )
        .expect("the fixture bundle hashes")
    }

    #[test]
    fn canonical_model_name_takes_precedence_over_a_raw_dataset_name() {
        let bundle = view(vec![
            metadata_model("orders", "warehouse.orders"),
            metadata_model("orders_eu", "orders"),
            metadata_model("orders_us", "orders"),
        ]);
        let found = visible_model_by_identifier(&ScopedView::everything(&bundle), "orders")
            .expect("canonical name is not ambiguous")
            .expect("canonical model is visible");
        assert_eq!(found.name().as_str(), "orders");
    }

    #[test]
    fn exact_raw_dataset_name_resolves_to_its_visible_model() {
        let bundle = view(vec![metadata_model("orders", "analytics.marts.orders")]);
        let found = visible_model_by_identifier(&ScopedView::everything(&bundle), "analytics.marts.orders")
            .expect("a unique raw dataset name is not ambiguous")
            .expect("the model is visible");
        assert_eq!(found.name().as_str(), "orders");
    }

    #[test]
    fn ambiguous_raw_dataset_names_are_refused() {
        let bundle = view(vec![
            metadata_model("orders_eu", "warehouse.shared.orders"),
            metadata_model("orders_us", "warehouse.shared.orders"),
        ]);
        assert_eq!(
            visible_model_by_identifier(&ScopedView::everything(&bundle), "warehouse.shared.orders"),
            Err(AmbiguousModelIdentifier),
        );
    }
}
