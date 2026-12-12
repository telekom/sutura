use std::collections::BTreeSet;

use sutura_domain::catalog::{Column, Description, InvalidDescription, Model};
use sutura_domain::model::{ColumnName, IdentifierDialect, InvalidIdentifier, ModelName, QualifiedTable, SourceName};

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
}

/// Convert ODCS schema metadata for a table whose physical location and source were already
/// resolved. Keep the physical column names and the source-specific identifier limits.
pub fn bound_model(
    schema: &Schema,
    name: ModelName,
    source: SourceName,
    table: QualifiedTable,
    dialect: IdentifierDialect,
) -> Result<Model, ModelError> {
    let description = schema
        .description()
        .map(Description::parse)
        .transpose()
        .map_err(ModelError::Description)?
        .unwrap_or_default();
    let mut names = BTreeSet::new();
    let mut columns = Vec::with_capacity(schema.properties().len());
    for property in schema.properties() {
        let physical_name = property.physical_name().unwrap_or_else(|| property.name());
        let name = ColumnName::parse_for_dialect(physical_name, dialect).map_err(ModelError::ColumnName)?;
        if !names.insert(name.clone()) {
            return Err(ModelError::DuplicateColumn);
        }
        let column = Column::from_metadata(
            name,
            property.physical_type().or_else(|| property.logical_type()),
            property.description(),
            property.required().map(|required| !required),
        )
        .map_err(|_cause| ModelError::ColumnDescription)?;
        columns.push(column);
    }
    Ok(Model::new(name, source, table, columns, description))
}
