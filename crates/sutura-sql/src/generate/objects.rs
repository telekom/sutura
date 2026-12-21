//! A table a statement names by its local name, named by its object reference instead.

use polyglot_sql::expressions::{Expression, Identifier};
use sutura_domain::model::QualifiedTable;

use super::{GenerateError, ObjectReferences};
use crate::dialect::Dialect;

/// `ast` with each object a Foundry statement names by its local name named by its dotted name, as
/// one quoted identifier, aliased to the local name every column is qualified by:
/// `` FROM `com.palantir.system.Evolution` AS `com_palantir_system_Evolution` ``. An object whose
/// local name a projected label shadows gets the internal alias of [`super::qualify`] instead.
///
/// **One quoted identifier, not a path, and the reason is read and not measured.** Foundry's public
/// Ontology SQL documentation references an object type by its RID in backticks, dots inside one
/// identifier, or by `` `ontologyApiName`.`objectTypeApiName` ``; it says nothing about an API name
/// that is itself dotted. The whole name in backticks follows the RID form and Spark SQL's quoting;
/// no tenant has accepted it, and `docs/integrations/catalogs/foundry.md` says so.
///
/// Every other dialect never renders an object (see [`super::table_path`]), so for them only the
/// alias pass of [`super::qualify`] can change the statement.
pub(super) fn named_objects<'plan>(
    ast: Expression,
    tables: impl IntoIterator<Item = &'plan QualifiedTable>,
    dialect: Dialect,
) -> Result<Expression, GenerateError> {
    named_objects_with(ast, tables, dialect, &ObjectReferences::NONE)
}

/// [`named_objects`], with `references` naming a table that carries no object reference of its
/// own - a Foundry object type an author wrote by its API name, resolved to its resource
/// identifier by the adapter before the statement is built. Then every table a projected label
/// shadows is read through an alias (see [`super::qualify`]), on every dialect.
pub(super) fn named_objects_with<'plan>(
    ast: Expression,
    tables: impl IntoIterator<Item = &'plan QualifiedTable>,
    dialect: Dialect,
    references: &ObjectReferences,
) -> Result<Expression, GenerateError> {
    super::qualify::apart_from_labels(objects_named(ast, tables, dialect, references)?, dialect)
}

fn objects_named<'plan>(
    ast: Expression,
    tables: impl IntoIterator<Item = &'plan QualifiedTable>,
    dialect: Dialect,
    references: &ObjectReferences,
) -> Result<Expression, GenerateError> {
    if dialect != Dialect::Foundry {
        return Ok(ast);
    }
    let objects: std::collections::BTreeMap<String, String> = tables
        .into_iter()
        .filter_map(|table| {
            let physical = references
                .0
                .get(table.name())
                .map(|id| String::from(id.as_str()))
                .or_else(|| table.object_reference())?;
            Some((table.name().to_string(), physical))
        })
        .collect();
    if objects.is_empty() {
        return Ok(ast);
    }
    polyglot_sql::traversal::transform_all(ast, &|node| match node {
        Expression::Table(mut table)
            if table.schema.is_none()
                && table.catalog.is_none()
                && table.alias.is_none()
                && objects.contains_key(&table.name.name) =>
        {
            let local = table.name.name.clone();
            if let Some(dotted) = objects.get(&local) {
                table.name = Identifier::quoted(dotted.as_str());
                table.alias = Some(Identifier::quoted(local.as_str()));
                table.alias_explicit_as = true;
            }
            Ok(Expression::Table(table))
        }
        other => Ok(other),
    })
    .map_err(|cause| GenerateError::Render { dialect, cause })
}
