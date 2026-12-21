use polyglot_sql::builder::{self, Expr};
use sutura_domain::model::{DimensionName, MetricName, TableName};

use super::{PREFIX, apart_from_labels};
use crate::dialect::Dialect;
use crate::generate::{aliased, render};

fn rendered(ast: polyglot_sql::expressions::Expression) -> String {
    let ast = apart_from_labels(ast, Dialect::Postgres).expect("a built statement is walked");
    render(&ast, Dialect::Postgres).expect("a built statement renders")
}

fn projecting(labels: &[(&str, &str)], from: &str) -> polyglot_sql::builder::SelectBuilder {
    let projection: Vec<Expr> = labels
        .iter()
        .map(|&(over, label)| aliased(builder::col(over), label).expect("a label aliases"))
        .collect();
    builder::select(projection).from(from)
}

#[test]
fn the_alias_is_a_name_nothing_can_parse_to() {
    let alias = format!("{PREFIX}1");
    assert!(alias.starts_with(|c: char| c.is_ascii_digit()));
    assert!(TableName::parse(&alias).is_err(), "a table could be named {alias}");
    assert!(MetricName::parse(&alias).is_err(), "a metric could be named {alias}");
    assert!(DimensionName::parse(&alias).is_err(), "a dimension could be named {alias}");
}

#[test]
fn a_table_a_label_shadows_is_aliased_and_its_columns_follow_it_whatever_the_case() {
    let ast = projecting(&[("Period.day", "period")], "Period").build();
    assert_eq!(rendered(ast), r#"SELECT "0_t1"."day" AS "period" FROM "Period" AS "0_t1""#);
}

#[test]
fn a_table_no_label_shadows_is_left_as_written() {
    let ast = projecting(&[("orders.day", "period")], "orders").build();
    assert_eq!(rendered(ast), r#"SELECT "orders"."day" AS "period" FROM "orders""#);
}

#[test]
fn a_shadowed_table_no_column_names_is_left_as_written() {
    let ast = builder::select([aliased(builder::count_star(), "rows").expect("a label aliases")])
        .from("rows")
        .build();
    assert_eq!(rendered(ast), r#"SELECT COUNT(*) AS "rows" FROM "rows""#);
}

#[test]
fn an_unqualified_reference_to_the_label_still_reads_the_label() {
    let ast = projecting(&[("period.day", "period")], "period")
        .order_by([builder::col("period")])
        .build();
    assert_eq!(
        rendered(ast),
        r#"SELECT "0_t1"."day" AS "period" FROM "period" AS "0_t1" ORDER BY "period""#
    );
}

#[test]
fn two_shadowed_tables_get_two_aliases_in_name_order() {
    let ast = projecting(&[("a.x", "a"), ("b.y", "b")], "b")
        .left_join("a", builder::col("a.k").eq(builder::col("b.k")))
        .build();
    assert_eq!(
        rendered(ast),
        r#"SELECT "0_t1"."x" AS "a", "0_t2"."y" AS "b" FROM "b" AS "0_t2" LEFT JOIN "a" AS "0_t1" ON "0_t1"."k" = "0_t2"."k""#
    );
}

#[test]
fn a_qualifier_that_names_no_table_of_the_statement_is_not_rewritten() {
    let groups = projecting(&[("t.x", "group_rows")], "t");
    let ast = projecting(
        &[("key_groups.group_rows", "t"), ("key_groups.group_rows", "key_groups")],
        "ignored",
    )
    .from_expr(builder::subquery(groups, "key_groups"))
    .build();
    let text = rendered(ast);
    assert!(text.contains(r#""0_t1"."x""#), "{text}");
    assert!(text.contains(r#""key_groups"."group_rows""#), "{text}");
}

#[test]
fn an_alias_that_a_projected_label_already_spells_is_skipped() {
    let ast = projecting(&[("period.day", "period"), ("period.day", "0_t1")], "period").build();
    assert_eq!(
        rendered(ast),
        r#"SELECT "0_t2"."day" AS "period", "0_t2"."day" AS "0_t1" FROM "period" AS "0_t2""#
    );
}
