use serde::Deserialize;
use sutura_domain::catalog::{JoinKey, JoinKeys, Relationship};
use sutura_domain::model::{ColumnName, IdentifierDialect, JoinType, ModelName, RelationshipName};

use crate::document::{Column, Contract, Schema};

#[derive(Deserialize)]
struct ForeignKey<'a> {
    #[serde(rename = "type")]
    kind: Option<&'a str>,
    id: Option<&'a str>,
    from: &'a str,
    to: &'a str,
}

/// The foreign keys of a contract that convert, and the schemas holding one that does not.
pub(crate) struct Converted<'a> {
    pub(crate) joins: Vec<Relationship>,
    /// The schema of each relationship that is unsupported, unresolved or lacks unique target evidence.
    pub(crate) refused: Vec<&'a str>,
}

/// Converts each foreign key on its own: one that is not provably a many-to-one join is refused and
/// named, and the contract's other keys stay.
pub(crate) fn convert(contract: &Contract, dialect: IdentifierDialect) -> Converted<'_> {
    let mut converted = Converted {
        joins: Vec::new(),
        refused: Vec::new(),
    };
    for object in contract.schema() {
        for _ in object.properties().iter().flat_map(Column::relationships) {
            converted.refused.push(object.name());
        }
        for raw in object.relationships() {
            match one(contract, object, raw, dialect) {
                Ok(join) => converted.joins.push(join),
                Err(Refused) => converted.refused.push(object.name()),
            }
        }
    }
    converted
}

struct Refused;

fn one(
    contract: &Contract,
    object: &Schema,
    raw: &serde_json::Value,
    dialect: IdentifierDialect,
) -> Result<Relationship, Refused> {
    let schema = |name| contract.schema().iter().find(|schema| schema.name() == name);
    let key = ForeignKey::deserialize(raw).map_err(|_cause| Refused)?;
    if key.kind.is_some_and(|kind| kind != "foreignKey") {
        return Err(Refused);
    }
    let (origin_model, origin_column) = key.from.split_once('.').ok_or(Refused)?;
    let (target_model, target_column) = key.to.split_once('.').ok_or(Refused)?;
    if origin_model != object.name() {
        return Err(Refused);
    }
    let target = schema(target_model).ok_or(Refused)?;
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
        return Err(Refused);
    }
    let generated;
    let name = if let Some(name) = key.id {
        name
    } else {
        generated = format!("{origin_model}_{origin_column}_{target_model}_{target_column}_fk");
        &generated
    };
    let name = RelationshipName::parse(name).map_err(|_cause| Refused)?;
    let model = |name: &str| ModelName::parse(name).map_err(|_cause| Refused);
    let physical = |column: &Column| {
        ColumnName::parse_for_dialect(column.physical_name().unwrap_or_else(|| column.name()), dialect).map_err(|_cause| Refused)
    };
    Ok(Relationship::new(
        name,
        model(origin_model)?,
        model(target_model)?,
        JoinType::ManyToOne,
        JoinKeys::single(JoinKey::Equal {
            origin: physical(origin)?,
            target: physical(referenced)?,
        }),
    ))
}

fn column<'a>(columns: &'a [Column], name: &str) -> Result<&'a Column, Refused> {
    let mut columns = columns.iter().filter(|column| column.name() == name);
    let column = columns.next().ok_or(Refused)?;
    if columns.next().is_some() {
        return Err(Refused);
    }
    Ok(column)
}

#[cfg(test)]
mod tests;
