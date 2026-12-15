use serde::Deserialize;
use sutura_domain::catalog::{JoinKey, JoinKeys, Relationship};
use sutura_domain::model::{ColumnName, IdentifierDialect, JoinType, ModelName, RelationshipName};

use crate::catalog::CatalogError;
use crate::document::{Column, Contract};

#[derive(Deserialize)]
struct ForeignKey<'a> {
    #[serde(rename = "type")]
    kind: Option<&'a str>,
    id: Option<&'a str>,
    from: &'a str,
    to: &'a str,
}

pub(crate) fn convert(contract: &Contract, dialect: IdentifierDialect) -> Result<Vec<Relationship>, CatalogError> {
    let schema = |name| contract.schema().iter().find(|schema| schema.name() == name);
    let mut joins = Vec::new();
    for object in contract.schema() {
        if object.properties().iter().any(|column| !column.relationships().is_empty()) {
            return Err(CatalogError::Relationship);
        }
        for raw in object.relationships() {
            let key = ForeignKey::deserialize(raw).map_err(|_cause| CatalogError::Relationship)?;
            if key.kind.is_some_and(|kind| kind != "foreignKey") {
                return Err(CatalogError::Relationship);
            }
            let (origin_model, origin_column) = key.from.split_once('.').ok_or(CatalogError::Relationship)?;
            let (target_model, target_column) = key.to.split_once('.').ok_or(CatalogError::Relationship)?;
            if origin_model != object.name() {
                return Err(CatalogError::Relationship);
            }
            let target = schema(target_model).ok_or(CatalogError::Relationship)?;
            let origin = column(object.properties(), origin_column)?;
            let referenced = column(target.properties(), target_column)?;
            let single_primary = referenced.primary_key() == Some(true)
                && target
                    .properties()
                    .iter()
                    .filter(|column| column.primary_key() == Some(true))
                    .count()
                    == 1;
            if referenced.unique() != Some(true) && !single_primary {
                return Err(CatalogError::Relationship);
            }
            let generated;
            let name = if let Some(name) = key.id {
                name
            } else {
                generated = format!("{origin_model}_{origin_column}_{target_model}_{target_column}_fk");
                &generated
            };
            let name = RelationshipName::parse(name).map_err(|_cause| CatalogError::Relationship)?;
            let model = |name: &str| ModelName::parse(name).map_err(|_cause| CatalogError::Relationship);
            let physical = |column: &Column| {
                ColumnName::parse_for_dialect(column.physical_name().unwrap_or_else(|| column.name()), dialect)
                    .map_err(|_cause| CatalogError::Relationship)
            };
            joins.push(Relationship::new(
                name,
                model(origin_model)?,
                model(target_model)?,
                JoinType::ManyToOne,
                JoinKeys::single(JoinKey::Equal {
                    origin: physical(origin)?,
                    target: physical(referenced)?,
                }),
            ));
        }
    }
    Ok(joins)
}

fn column<'a>(columns: &'a [Column], name: &str) -> Result<&'a Column, CatalogError> {
    let mut columns = columns.iter().filter(|column| column.name() == name);
    let column = columns.next().ok_or(CatalogError::Relationship)?;
    if columns.next().is_some() {
        return Err(CatalogError::Relationship);
    }
    Ok(column)
}

#[cfg(test)]
mod tests;
