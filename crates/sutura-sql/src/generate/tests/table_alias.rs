//! A table a projected label shadows is read through an internal alias, so no qualified column can
//! resolve to the label.

use sutura_domain::calendar::{Date, TimeRange};
use sutura_domain::catalog::{Definitions, Description, JoinKey, JoinKeys, Model, Relationship};
use sutura_domain::model::{
    Aggregate, ColumnName, Grain, JoinType, MetricName, ModelName, QualifiedTable, RelationshipName, SourceName, TableName,
};
use sutura_domain::nonempty::NonEmpty;
use sutura_domain::plan::{
    PlanBindings, PlanBucket, PlanColumn, PlanFilter, PlanJoin, PlanJoinKey, PlanMeasure, PlanPredicate, PlanTerm,
    PredicateOrigin, QueryPlan, ResultLabel, StatementTables,
};
use sutura_domain::warehouse::ParamValue;
use sutura_domain::warehouse::cardinality::DeclaredKey;

use super::super::{generate, generate_key_probe, generate_object_probe, generate_with};
use crate::dialect::{ALL, Dialect};

const ALIAS: &str = "0_t1";

fn table(name: &str) -> TableName {
    TableName::parse(name).expect("a test table is a table")
}

fn column(table_name: &str, name: &str) -> PlanColumn {
    PlanColumn::new(table(table_name), ColumnName::parse(name).expect("a test column is a column"))
}

/// A month-bucketed sum over `fact`, optionally left-joined to `dimension`, for the metric `metric`.
fn plan_over(fact: &str, dimension: Option<&str>, metric: &str) -> QueryPlan {
    let date = |raw: &str| Date::parse(raw).expect("a test date is a date");
    let metric = MetricName::parse(metric).expect("a test metric is a metric");
    let joins = dimension
        .map(|dimension| {
            PlanJoin::new(
                RelationshipName::parse("fact_dimension").expect("a test relationship is a relationship"),
                QualifiedTable::from(table(dimension)),
                JoinType::ManyToOne,
                NonEmpty::one(PlanJoinKey::Equal {
                    origin: column(fact, "dimension_id"),
                    target: column(dimension, "id"),
                }),
            )
        })
        .into_iter()
        .collect();
    let bounds = [("2026-06-01", 0), ("2026-07-01", 1)];
    let bindings = PlanBindings::parse(
        vec![
            PlanFilter::new(
                PredicateOrigin::Definition,
                PlanPredicate::AtOrAfter {
                    column: column(fact, "order_date"),
                    param: bounds[0].1,
                },
            ),
            PlanFilter::new(
                PredicateOrigin::Definition,
                PlanPredicate::Before {
                    column: column(fact, "order_date"),
                    param: bounds[1].1,
                },
            ),
        ],
        bounds.iter().map(|&(raw, _)| ParamValue::Date(date(raw))).collect(),
    )
    .expect("two range bounds bind in placeholder order");
    QueryPlan::new(
        SourceName::parse("local").expect("a test source is a source"),
        metric.clone(),
        StatementTables::parse(table(fact), joins).expect("two tables with two names are unambiguous"),
        PlanBucket::new(ResultLabel::bucket(), Grain::Month, column(fact, "order_date")),
        Vec::new(),
        PlanMeasure::Simple {
            term: PlanTerm::Aggregate {
                aggregate: Aggregate::Sum,
                column: column(fact, "amount_cents"),
            },
        },
        ResultLabel::measure(&metric),
        bindings,
        TimeRange::new(date("2026-06-01"), date("2026-07-01")).expect("a test range is a range"),
    )
}

fn quote(dialect: Dialect) -> char {
    dialect.identifier_quote().character()
}

/// No column is qualified by `name`, and the table is read as [`ALIAS`].
fn assert_read_through_the_alias(dialect: Dialect, sql: &str, name: &str, column_name: &str) {
    let q = quote(dialect);
    assert!(
        !sql.contains(&format!("{q}{name}{q}.")),
        "{dialect}: a column is still qualified by the shadowed name:\n{sql}"
    );
    assert!(
        sql.contains(&format!("{q}{ALIAS}{q}.{q}{column_name}{q}")),
        "{dialect}: no column is qualified by the alias:\n{sql}"
    );
    // The layer writes no `AS` before a table alias for Oracle or ClickHouse, and writes it for the other four.
    let reading = if matches!(dialect, Dialect::Oracle | Dialect::ClickHouse) {
        format!("{q}{name}{q} {q}{ALIAS}{q}")
    } else {
        format!("{q}{name}{q} AS {q}{ALIAS}{q}")
    };
    assert!(
        sql.contains(&reading),
        "{dialect}: the table is not read as {reading}:\n{sql}"
    );
}

fn parses(dialect: Dialect, sql: &str) {
    let parsed = polyglot_sql::parse(sql, super::super::dialect_type(dialect));
    assert!(
        parsed.is_ok(),
        "{dialect} did not parse its own statement: {:?}\n{sql}",
        parsed.err()
    );
}

#[test]
fn a_table_named_like_the_bucket_label_is_read_through_an_alias_in_every_dialect() {
    for name in ["period", "Period"] {
        for &dialect in ALL {
            let query = generate(&plan_over(name, None, "revenue"), dialect).expect("the plan renders");
            let sql = query.sql();
            assert_read_through_the_alias(dialect, sql, name, "order_date");
            assert_read_through_the_alias(dialect, sql, name, "amount_cents");
            assert!(
                sql.contains(&format!("AS {0}period{0}", quote(dialect))),
                "{dialect}: the label is the answer's own:\n{sql}"
            );
            parses(dialect, sql);
        }
    }
}

#[test]
fn a_table_named_like_the_metric_label_is_read_through_an_alias_in_every_dialect() {
    for &dialect in ALL {
        let query = generate(&plan_over("Revenue", None, "revenue"), dialect).expect("the plan renders");
        assert_read_through_the_alias(dialect, query.sql(), "Revenue", "amount_cents");
        parses(dialect, query.sql());
    }
}

#[test]
fn a_joined_table_named_like_the_bucket_label_is_aliased_on_both_sides_of_the_join() {
    for &dialect in ALL {
        let query = generate(&plan_over("orders", Some("period"), "revenue"), dialect).expect("the plan renders");
        let sql = query.sql();
        let q = quote(dialect);
        assert_read_through_the_alias(dialect, sql, "period", "id");
        assert!(
            sql.contains(&format!("{q}orders{q}.{q}dimension_id{q} = {q}{ALIAS}{q}.{q}id{q}")),
            "{dialect}: the join condition does not use the alias:\n{sql}"
        );
        assert!(
            sql.contains(&format!("FROM {q}orders{q} LEFT JOIN {q}period{q}")),
            "{dialect}: the fact table is not the shadowed one and keeps its name:\n{sql}"
        );
        parses(dialect, sql);
    }
}

#[test]
fn a_table_whose_name_no_label_shadows_keeps_its_bare_name() {
    for &dialect in ALL {
        let query = generate(&plan_over("orders", Some("customers"), "revenue"), dialect).expect("the plan renders");
        let sql = query.sql();
        let q = quote(dialect);
        assert!(!sql.contains(ALIAS), "{dialect}: an unshadowed table was aliased:\n{sql}");
        assert!(sql.contains(&format!("{q}orders{q}.{q}order_date{q}")), "{dialect}:\n{sql}");
        assert!(
            sql.contains(&format!("{q}orders{q}.{q}dimension_id{q} = {q}customers{q}.{q}id{q}")),
            "{dialect}:\n{sql}"
        );
    }
}

#[test]
fn an_ordinary_statement_renders_exactly_as_it_did_before_aliases_existed() {
    let expected = [
        (
            Dialect::DuckDb,
            r#"SELECT CAST(DATE_TRUNC('month', "orders"."order_date") AS DATE) AS "period", SUM("orders"."amount_cents") AS "revenue" FROM "orders" WHERE "orders"."order_date" >= ? AND "orders"."order_date" < ? GROUP BY CAST(DATE_TRUNC('month', "orders"."order_date") AS DATE) ORDER BY CAST(DATE_TRUNC('month', "orders"."order_date") AS DATE) NULLS LAST LIMIT 10001"#,
        ),
        (
            Dialect::Postgres,
            r#"SELECT CAST(DATE_TRUNC('month', "orders"."order_date") AS DATE) AS "period", SUM("orders"."amount_cents") AS "revenue" FROM "orders" WHERE "orders"."order_date" >= $1 AND "orders"."order_date" < $2 GROUP BY CAST(DATE_TRUNC('month', "orders"."order_date") AS DATE) ORDER BY CAST(DATE_TRUNC('month', "orders"."order_date") AS DATE) LIMIT 10001"#,
        ),
        (
            Dialect::ClickHouse,
            r#"SELECT CAST(dateTrunc('month', "orders"."order_date") AS DATE) AS "period", if(toTypeName(sum("orders"."amount_cents")) IN ('Int64', 'Nullable(Int64)', 'UInt64', 'Nullable(UInt64)', 'Int128', 'Nullable(Int128)'), tuple('Int128', toDecimal256(sum(accurateCastOrNull("orders"."amount_cents", 'Int128')), 0), CAST(NULL AS Nullable(Decimal(76, 38))), CAST(NULL AS Nullable(Float64))), tuple(toTypeName(sum("orders"."amount_cents")), CAST(NULL AS Nullable(Decimal(76, 0))), if(toTypeName(sum("orders"."amount_cents")) LIKE '%Decimal(%', toDecimal256(sum("orders"."amount_cents"), 38), NULL), if(toTypeName(sum("orders"."amount_cents")) LIKE '%Float%', toFloat64(sum("orders"."amount_cents")), NULL))) AS "revenue" FROM "orders" WHERE "orders"."order_date" >= ? AND "orders"."order_date" < ? GROUP BY CAST(dateTrunc('month', "orders"."order_date") AS DATE) ORDER BY CAST(dateTrunc('month', "orders"."order_date") AS DATE) LIMIT 10001"#,
        ),
        (
            Dialect::BigQuery,
            "SELECT CAST(DATE_TRUNC(`orders`.`order_date`, MONTH) AS DATE) AS `period`, sum(`orders`.`amount_cents`) AS `revenue` FROM `orders` WHERE `orders`.`order_date` >= ? AND `orders`.`order_date` < ? GROUP BY CAST(DATE_TRUNC(`orders`.`order_date`, MONTH) AS DATE) ORDER BY CAST(DATE_TRUNC(`orders`.`order_date`, MONTH) AS DATE) NULLS LAST LIMIT 10001",
        ),
        (
            Dialect::Oracle,
            r#"SELECT CAST(TRUNC("orders"."order_date", 'MM') AS DATE) AS "period", SUM("orders"."amount_cents") AS "revenue" FROM "orders" WHERE "orders"."order_date" >= :1 AND "orders"."order_date" < :2 GROUP BY CAST(TRUNC("orders"."order_date", 'MM') AS DATE) ORDER BY CAST(TRUNC("orders"."order_date", 'MM') AS DATE) FETCH FIRST 10001 ROWS ONLY"#,
        ),
        (
            Dialect::Foundry,
            "SELECT CAST(DATE_TRUNC('month', `orders`.`order_date`) AS DATE) AS `period`, SUM(`orders`.`amount_cents`) AS `revenue` FROM `orders` WHERE `orders`.`order_date` >= ? AND `orders`.`order_date` < ? GROUP BY CAST(DATE_TRUNC('month', `orders`.`order_date`) AS DATE) ORDER BY CAST(DATE_TRUNC('month', `orders`.`order_date`) AS DATE) NULLS LAST LIMIT 10001",
        ),
    ];
    for (dialect, sql) in expected {
        let query = generate(&plan_over("orders", None, "revenue"), dialect).expect("the plan renders");
        assert_eq!(query.sql(), sql, "{dialect}");
    }
}

/// A two-column `many_to_one` key whose target table is `target`.
fn compound_key_over(target: &str) -> (Relationship, Definitions) {
    let name = |raw: &str| ColumnName::parse(raw).expect("a test column is a column");
    let model = |raw: &str| ModelName::parse(raw).expect("a test model is a model");
    let relationship = Relationship::new(
        RelationshipName::parse("usage_target").expect("a test relationship is a relationship"),
        model("daily_usage"),
        model("target"),
        JoinType::ManyToOne,
        JoinKeys::of(vec![
            JoinKey::Equal {
                origin: name("subscription_key"),
                target: name("subscription_key"),
            },
            JoinKey::TruncatedEqual {
                origin: name("usage_date"),
                grain: Grain::Month,
                target: name("month"),
            },
        ])
        .expect("two keys is a non-empty set"),
    );
    let source = || SourceName::parse("local").expect("a test source is a source");
    let definitions = Definitions::assemble(
        vec![
            Model::new(
                model("daily_usage"),
                source(),
                table("daily_usage"),
                [name("subscription_key"), name("usage_date")],
                Description::default(),
            ),
            Model::new(
                model("target"),
                source(),
                table(target),
                [name("subscription_key"), name("month")],
                Description::default(),
            ),
        ],
        vec![relationship.clone()],
        Vec::new(),
    )
    .expect("two models and one compound join are consistent");
    (relationship, definitions)
}

#[test]
fn an_oracle_compound_key_probe_over_a_table_named_like_its_group_label_reads_it_through_an_alias() {
    let (relationship, definitions) = compound_key_over("group_rows");
    let key = DeclaredKey::promised_by(&relationship, &definitions).expect("a many-to-one promises a unique target");
    let query = generate_key_probe(&key, Dialect::Oracle).expect("a compound probe renders for Oracle");
    let sql = query.sql();
    assert!(
        !sql.contains("\"group_rows\"."),
        "a column is qualified by the shadowed name:\n{sql}"
    );
    assert!(sql.contains("\"0_t1\".\"subscription_key\""), "{sql}");
    assert!(sql.contains("\"0_t1\".\"month\""), "{sql}");
    assert!(
        sql.contains("SUM(\"key_groups\".\"group_rows\")"),
        "the subquery's own qualifier is left alone:\n{sql}"
    );
    parses(Dialect::Oracle, sql);
}

#[test]
fn a_key_probe_whose_labels_no_table_name_can_equal_is_not_aliased() {
    let (relationship, definitions) = compound_key_over("rows");
    let key = DeclaredKey::promised_by(&relationship, &definitions).expect("a many-to-one promises a unique target");
    for dialect in [Dialect::DuckDb, Dialect::Postgres, Dialect::ClickHouse] {
        let query = generate_key_probe(&key, dialect).expect("a compound probe renders");
        assert!(!query.sql().contains(ALIAS), "{dialect}: {}", query.sql());
    }
}

#[test]
fn an_object_probe_references_no_column_so_a_table_named_like_its_label_keeps_its_name() {
    let table = QualifiedTable::from(table("rows"));
    let source = SourceName::parse("local").expect("a test source is a source");
    let query = generate_object_probe(&source, &table, Dialect::Postgres).expect("a plain table renders");
    assert_eq!(query.sql(), r#"SELECT COUNT(*) AS "rows" FROM "rows""#);
}

#[test]
fn a_resolved_foundry_object_named_like_the_bucket_label_is_aliased_by_the_internal_alias_not_its_local_name() {
    use sutura_domain::model::ResourceId;

    let mut references = super::super::ObjectReferences::default();
    let rid = ResourceId::parse("ri.ontology.main.object-type.1111-aaaa").expect("a resource identifier");
    references.insert(table("period"), rid);
    let query = generate_with(&plan_over("period", None, "revenue"), Dialect::Foundry, &references).expect("the plan renders");
    let sql = query.sql();
    assert!(
        sql.contains("FROM `ri.ontology.main.object-type.1111-aaaa` AS `0_t1`"),
        "{sql}"
    );
    assert!(!sql.contains("`period`."), "{sql}");
}
