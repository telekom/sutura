use std::collections::BTreeSet;

use sutura_domain::catalog::{Column, Description, InvalidDescription, Model};
use sutura_domain::model::{
    ColumnName, IdentifierDialect, InvalidIdentifier, MetadataColumn, MetadataColumnName, MetadataName, ModelName, ModelTable,
    QualifiedTable, SourceName, TableName,
};

use crate::annotation::Annotation;
use crate::document::Schema;

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("Entropy returned an invalid physical column identifier")]
    ColumnName(#[source] InvalidIdentifier),
    #[error("Entropy declared the same physical column twice")]
    DuplicateColumn,
    #[error("Entropy returned an invalid model description")]
    Description(#[source] InvalidDescription),
    #[error("Entropy returned an invalid column description")]
    ColumnDescription,
    #[error("Entropy returned a model name that cannot be represented for discovery")]
    DiscoveryName,
}

/// Convert ODCS schema metadata for a table whose physical location and source were already
/// resolved. Keep the physical column names and the source-specific identifier limits.
pub fn bound_model(
    schema: &Schema,
    name: ModelName,
    source: SourceName,
    table: QualifiedTable,
    dialect: IdentifierDialect,
    annotation: &Annotation,
) -> Result<Model, ModelError> {
    let description = annotation
        .model()
        .description()
        .or_else(|| schema.description())
        .map(Description::parse)
        .transpose()
        .map_err(ModelError::Description)?
        .unwrap_or_default();
    let mut names = BTreeSet::new();
    let mut columns = Vec::with_capacity(schema.properties().len());
    for (index, property) in schema.properties().iter().enumerate() {
        let physical_name = property.physical_name().unwrap_or_else(|| property.name());
        let name = ColumnName::parse_for_dialect(physical_name, dialect).map_err(ModelError::ColumnName)?;
        if !names.insert(name.clone()) {
            return Err(ModelError::DuplicateColumn);
        }
        let column = Column::from_metadata(
            name,
            property.physical_type().or_else(|| property.logical_type()),
            annotation
                .field(index)
                .and_then(|field| field.description())
                .or_else(|| property.description()),
            property.required().map(|required| !required),
        )
        .map_err(|_cause| ModelError::ColumnDescription)?;
        columns.push(column);
    }
    Ok(Model::new(name, source, table, columns, description)
        .with_tags(annotation.model().tags().iter().cloned())
        .with_discovery_annotations(annotation.model().terms().iter().cloned(), []))
}

/// Retain a schema for metadata discovery when it cannot be bound to a source.
///
/// The result has no executable source and retains the marketplace's names as display metadata.
pub fn discovery_model(
    schema: &Schema,
    name: ModelName,
    annotation: &Annotation,
    dropped: &mut impl FnMut(&'static str),
) -> Result<Model, ModelError> {
    let dataset = schema.physical_name().unwrap_or_else(|| schema.name());
    let dataset_name = MetadataName::parse(dataset).map_err(|_cause| ModelError::DiscoveryName)?;
    let table = TableName::parse(name.as_str()).map_err(|_cause| ModelError::DiscoveryName)?;
    let description = annotation
        .model()
        .description()
        .or_else(|| schema.description())
        .and_then(|text| match Description::parse(text) {
            Ok(description) => Some(description),
            Err(_cause) => {
                dropped("invalid_description");
                None
            }
        })
        .unwrap_or_default();
    let mut names = BTreeSet::new();
    let mut columns = Vec::with_capacity(schema.properties().len());
    for (index, property) in schema.properties().iter().enumerate() {
        let field = property.physical_name().unwrap_or_else(|| property.name());
        let name = match MetadataColumnName::parse(field) {
            Ok(name) if names.insert(name.clone()) => name,
            _ => {
                dropped("invalid_metadata_column");
                continue;
            }
        };
        let field_annotation = annotation.field(index);
        let description = field_annotation
            .and_then(|field| field.description())
            .or_else(|| property.description())
            .and_then(|text| match Description::parse(text) {
                Ok(description) => Some(description.as_str().to_owned()),
                Err(_cause) => {
                    dropped("invalid_column_description");
                    None
                }
            });
        columns.push(
            MetadataColumn::new(
                name,
                description,
                field_annotation.map_or_else(Vec::new, |field| field.tags().to_vec()),
            )
            .with_terms(field_annotation.map_or_else(Vec::new, |field| field.terms().to_vec()))
            .with_data_type(
                property
                    .physical_type()
                    .or_else(|| property.logical_type())
                    .map(str::to_owned),
            )
            .with_nullable(property.required().map(|required| !required))
            .with_primary_key(property.primary_key() == Some(true)),
        );
    }
    Ok(Model::discovery_only(
        name,
        ModelTable::MetadataOnly {
            name: table,
            dataset_name,
            metadata_columns: columns,
        },
        Vec::<Column>::new(),
        description,
    )
    .with_tags(annotation.model().tags().iter().cloned())
    .with_discovery_annotations(annotation.model().terms().iter().cloned(), []))
}
