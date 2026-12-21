//! A table a projected label shadows is read through an internal alias.
//!
//! Columns are qualified by the table's bare name, and `GoogleSQL` resolves that qualifier to a
//! select-list alias spelled the same, ASCII case aside. So `period.day` in a statement that projects
//! the time bucket as `period` reads the bucket, and the data system rejects it or, worse, answers.
//! The labels are fixed by the answer's shape, which leaves the table's side to move.
//!
//! **A pass over the finished statement, not a parameter threaded through every column builder.** The
//! tree already holds both halves of the question - the labels each `SELECT` projects, the tables it
//! reads and the qualifiers its columns use - so one place decides for the whole-answer path, a leg, a
//! stacked answer and the key probe alike, and no future statement shape can forget to ask.
//!
//! **The alias starts with a digit, so it is disjoint from every label by construction.** A table, a
//! metric, a dimension and a [`sutura_domain::model::TableName`] all refuse a leading digit when they
//! parse, which makes the alias something no name in any catalog can equal; `the_alias_is_a_name_nothing_can_parse_to`
//! holds that against the real parsers. It is quoted like every other identifier here.
//!
//! **The limit: whether each target accepts a quoted, digit-leading table alias was not run.** Quoted
//! identifiers may start with any character in the grammars this crate reads; only the rendered text
//! is checked locally, and the live runs are what measure the rest.

use std::collections::{BTreeMap, BTreeSet};

use polyglot_sql::expressions::{Expression, Identifier};
use polyglot_sql::traversal::ExpressionWalk as _;
use sutura_domain::model::IdentifierCase;

use super::GenerateError;
use crate::dialect::Dialect;

/// The alias of the first shadowed table; the next is `0_t2`.
const PREFIX: &str = "0_t";

/// `ast`, with each table a projected label shadows aliased and every column of it qualified by the alias.
///
/// A table is shadowed when its local name (its alias, where the object naming already gave one)
/// folds to a label a `SELECT` of the statement projects **and** a column is qualified by it - a table
/// no column names has nothing to mis-resolve, so a bare `COUNT(*)` probe keeps its text. The fold is
/// [`IdentifierCase::COARSEST`], for the reason `StatementTables` compares under it: nothing here knows
/// which target will run the statement. Unchanged, and not copied, when nothing is shadowed.
pub(super) fn apart_from_labels(ast: Expression, dialect: Dialect) -> Result<Expression, GenerateError> {
    let aliases = shadowed(&ast);
    if aliases.is_empty() {
        return Ok(ast);
    }
    polyglot_sql::traversal::transform_all(ast, &|node| {
        Ok(match node {
            Expression::Table(mut table) => {
                let local = table.alias.as_ref().unwrap_or(&table.name);
                if let Some(internal) = aliases.get(local.name.as_str()) {
                    table.alias = Some(Identifier::quoted(internal.as_str()));
                }
                Expression::Table(table)
            }
            Expression::Column(mut column) => {
                if let Some(internal) = column.table.as_ref().and_then(|table| aliases.get(table.name.as_str())) {
                    column.table = Some(Identifier::quoted(internal.as_str()));
                }
                Expression::Column(column)
            }
            other => other,
        })
    })
    .map_err(|cause| GenerateError::Render { dialect, cause })
}

/// The internal alias of each shadowed table, keyed by the name its columns are qualified by.
///
/// Numbered in name order, so one statement always renders one way.
fn shadowed(ast: &Expression) -> BTreeMap<String, String> {
    let labels = || {
        ast.dfs()
            .filter_map(|node| match node {
                Expression::Select(select) => Some(select),
                _ => None,
            })
            .flat_map(|select| select.expressions.iter())
            .filter_map(|projected| match projected {
                Expression::Alias(alias) => Some(alias.alias.name.as_str()),
                _ => None,
            })
    };
    let qualified = |name: &str| {
        ast.dfs().any(
            |node| matches!(node, Expression::Column(column) if column.table.as_ref().is_some_and(|table| table.name == name)),
        )
    };
    let names: BTreeSet<&str> = ast
        .dfs()
        .filter_map(|node| match node {
            Expression::Table(table) => Some(table.alias.as_ref().unwrap_or(&table.name).name.as_str()),
            _ => None,
        })
        .filter(|name| labels().any(|label| IdentifierCase::COARSEST.names_one_thing(name, label)) && qualified(name))
        .collect();
    names
        .into_iter()
        .enumerate()
        .map(|(index, name)| (String::from(name), format!("{PREFIX}{}", index.saturating_add(1))))
        .collect()
}

#[cfg(test)]
mod tests;
