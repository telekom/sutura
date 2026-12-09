//! Shared test fixture for discovery metadata on both transports.

use crate::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use crate::catalog::{
    Column, ContainerRef, Definitions, Description, IncidentCount, IncidentKind, Model, ModelFacets, StructuredProperty,
    StructuredPropertyName, ViewDefinition, ViewDefinitionCap, ViewFacet, ViewFacets,
};
use crate::knowledge::{Knowledge, KnowledgeCapabilities};
use crate::model::{MetadataColumn, MetadataColumnName, MetadataName, ModelName, ModelTable, SourceName, TableName};
use crate::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

type FixtureError = Box<dyn core::error::Error + Send + Sync>;

/// A discovery-only model with nested fields and annotations.
pub fn metadata_bundle() -> Result<PinnedDefinitions, FixtureError> {
    let source = SourceName::parse("metadata")?;
    let contract = StructuredProperty::new(
        StructuredPropertyName::parse("Contract status")?,
        vec![String::from("ACTIVE")],
    );
    let model = Model::discovery_only(
        ModelName::parse("orders")?,
        ModelTable::MetadataOnly {
            name: TableName::parse("orders")?,
            dataset_name: MetadataName::parse("analytics.marts.orders")?,
            metadata_columns: vec![
                MetadataColumn::new(
                    MetadataColumnName::parse("customer.id")?,
                    Some(String::from("Customer identifier.")),
                    vec![String::from("key")],
                )
                .with_nullable(Some(false))
                .with_primary_key(true),
                MetadataColumn::new(
                    MetadataColumnName::parse("customer.address.city")?,
                    Some(String::from("Customer city.")),
                    vec![String::from("location")],
                ),
            ],
        },
        Vec::<Column>::new(),
        Description::parse("Discovered orders.")?,
    )
    .with_discovery_annotations([String::from("Revenue")], Vec::<String>::new())
    .with_facets(
        ModelFacets::default()
            .with_domains(vec![String::from("Finance")])
            .with_active_incidents(vec![IncidentCount::new(IncidentKind::Freshness, 2)]),
    )
    .with_structured_properties(vec![contract])
    .with_tags([String::from("commerce")])
    .with_view_facets(
        ViewFacets::default()
            .with_subtypes([String::from("View")])
            .with_view(ViewFacet::new(
                Some(String::from("SQL")),
                false,
                Some(ViewDefinition::bounded("select 1", ViewDefinitionCap::DEFAULT)),
            ))
            .with_custom_properties([(String::from("team"), String::from("orders"))])
            .with_containers(vec![ContainerRef::new(
                String::from("urn:li:container:marts"),
                Some(String::from("marts")),
                Some("The mart schema."),
            )]),
    );
    let definitions = Definitions::assemble(vec![model], Vec::new(), Vec::new())?;
    let capabilities = MetadataCapabilities::of(
        DefinitionCapabilities::of([DefinitionKind::Structure])
            .and_may_provide([DefinitionKind::Descriptions, DefinitionKind::Relationships]),
        KnowledgeCapabilities::none(),
    );
    let pinned = PinnedDefinitions::pin(
        DefinitionVersion::parse("metadata-1")?,
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source, Contribution::of(capabilities)),
    )?;
    Ok(pinned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_fixture_locations_cannot_become_executable_tables() {
        let pinned = metadata_bundle().expect("the discovery fixture builds");
        let model = pinned.definitions().models().values().next().expect("one discovery model");
        assert!(model.source().is_none());
        let attempted = Model::new(
            model.name().clone(),
            SourceName::parse("bound").expect("the fixture source is valid"),
            model.table().clone(),
            Vec::<Column>::new(),
            Description::default(),
        );
        assert!(attempted.source().is_none());
        crate::model::ExecutableModelTable::try_from(model.table().clone())
            .expect_err("discovery cannot have an executable source binding");
        model.table().plan_table().expect_err("discovery cannot enter a plan");
    }
}
