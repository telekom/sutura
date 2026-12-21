//! A table a projected label shadows is read through an internal alias.
//!
//! Columns are qualified by the table's bare name, and `GoogleSQL` resolves that qualifier to a
//! select-list alias spelled the same, ASCII case aside. So `period.day` in a statement that projects
//! the time bucket as `period` reads the bucket, and the data system rejects it or, worse, answers.
//! The labels are fixed by the answer's shape, which leaves the table's side to move.
//!
//! **A pass over the finished statement, not a parameter threaded through every column builder.** The
//! tree already holds both halves of the question - the labels each `SELECT` projects, the tables it
//! reads and the qualifiers its columns use - so one place decides for every statement that goes
//! through `named_objects_with`: the whole-answer path, a leg, a stacked arm and the probes.
//!
//! **The alias cannot equal a table, metric or dimension name, and the pass checks it against the
//! labels of the statement.** A table, a metric and a dimension refuse a leading digit when they
//! parse, so no name in any catalog equals `0_t1`; `the_alias_is_a_name_nothing_can_parse_to` holds
//! that against the real parsers. Some internal labels also start with a digit (a leg's link and leaf
//! labels, the key probe's labels), so the digit alone does not keep the alias apart from them. The
//! pass therefore skips any number whose alias folds to a label the statement projects. It is quoted
//! like every other identifier here.
//!
//! **What ran.** This crate checks the rendered text for every dialect and that it parses. The
//! `sutura-app` golden cells `table_alias` (a hand-built plan) and `period_table` (a catalog document)
//! read a table named `period` through the alias: `DuckDB` offline, Postgres and `ClickHouse` in the
//! nix tiers, and for `table_alias` alone `BigQuery` and Oracle in their CI jobs, where it passed.
//! `DataFusion` renders no SQL, so its row is a reference rather than a test of the alias.
//!
//! **What did not.** No engine where the alias was NEEDED has been shown red without it. Only
//! `DuckDB` was run with this pass off, and its cell stays green, because `DuckDB` resolves the
//! bare name. Foundry's aliased text is never executed. No data-system cell covers a table whose
//! name equals a metric's or a dimension's label. No data-system cell runs the Oracle compound key
//! probe over a shadowed table; `an_oracle_compound_key_probe_over_a_table_named_like_its_group_label_reads_it_through_an_alias`
//! renders it as text only. No cell here renders a leg, a page, a bucket or a flashback statement
//! over a shadowed table; they reach this pass through `named_objects_with` by reading the code.
//! The one stacked alias test shadows a metric label and checks text only.
//!
//! **Authored SQL would bypass it.** An authored fragment qualifies its columns by the bare table
//! name, and `expression::embed` inserts an `Expression::Raw`, which this pass does not walk. No
//! adapter executes authored SQL today: boot refuses it, and the generator never calls `embed`.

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
/// [`IdentifierCase::COARSEST`], for the reason `StatementTables` compares under it: an alias that one
/// target did not need costs nothing. Unchanged, and not copied, when nothing is shadowed.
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
    let labels: Vec<&str> = ast
        .dfs()
        .filter_map(|node| match node {
            Expression::Select(select) => Some(select),
            _ => None,
        })
        .flat_map(|select| select.expressions.iter())
        .filter_map(|projected| match projected {
            Expression::Alias(alias) => Some(alias.alias.name.as_str()),
            _ => None,
        })
        .collect();
    let spelled = |name: &str| {
        labels
            .iter()
            .any(|label| IdentifierCase::COARSEST.names_one_thing(name, label))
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
        .filter(|name| spelled(name) && qualified(name))
        .collect();
    let mut next = 0_usize;
    names
        .into_iter()
        .map(|name| {
            let alias = loop {
                next = next.saturating_add(1);
                let alias = format!("{PREFIX}{next}");
                if !spelled(&alias) {
                    break alias;
                }
            };
            (String::from(name), alias)
        })
        .collect()
}

#[cfg(test)]
mod tests;
