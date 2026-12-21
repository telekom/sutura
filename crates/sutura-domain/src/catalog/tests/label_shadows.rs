//! `LabelShadowsTable` over the tables a metric's declaration names beyond its own model and a
//! dimension's last hop: an intermediate hop, a ratio term's model and a shared calendar.
//!
//! A label is `revenue` in every cell, and the table that carries that spelling is the only thing a
//! cell varies. Each cell holds a refusal and, beside it, a spelling that still loads, so a check
//! that refused everything would fail the second half.

use super::*;

fn hop(name: &str, origin: &str, target: &str, origin_key: &str, target_key: &str) -> Relationship {
    Relationship::new(
        relationship_name(name),
        model_name(origin),
        model_name(target),
        JoinType::ManyToOne,
        JoinKeys::of(vec![JoinKey::Equal {
            origin: column(origin_key),
            target: column(target_key),
        }])
        .expect("a test relationship declares one key"),
    )
}

fn shadowed_by(table: &str) -> InconsistentDefinitions {
    InconsistentDefinitions::LabelShadowsTable {
        metric: metric_name("revenue"),
        label: String::from("revenue"),
        table: TableName::parse(table).expect("a test table is a table"),
    }
}

/// `orders` to `customers` to `regions`, where `customers` is the intermediate hop and its table is
/// `customers_table`; `revenue` groups by `regions`' `code`.
fn through_customers(customers_table: &str) -> Result<Definitions, InconsistentDefinitions> {
    let models = vec![
        model("orders", "local", &["amount_cents", "order_date", "customer_id"]),
        model_over("customers", "local", customers_table, &["id", "region_code"]),
        model("regions", "local", &["code"]),
    ];
    let relationships = vec![
        hop("orders_customer", "orders", "customers", "customer_id", "id"),
        hop("customers_regions", "customers", "regions", "region_code", "code"),
    ];
    let region = dimension("region", "code", Some(&["orders_customer", "customers_regions"]), None);
    Definitions::assemble(models, relationships, vec![metric("revenue", vec![region])])
}

#[test]
fn a_label_may_not_be_spelled_the_same_as_an_intermediate_hops_table() {
    assert_eq!(through_customers("revenue").unwrap_err(), shadowed_by("revenue"));
    drop(through_customers("customer_rows").expect("a hop table that shadows nothing loads"));
}

/// `revenue` as a ratio of `orders`' amount over a count of `customers`' ids, with no calendar: the
/// shape a document that cannot declare one produces.
fn customer_ratio() -> Metric {
    Metric::new(
        metric_name("revenue"),
        model_name("orders"),
        Measure::Ratio {
            numerator: Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount_cents"))),
            denominator: Term::Aggregate(AggregatedColumn::on_model(
                Aggregate::Count,
                column("id"),
                model_name("customers"),
            )),
            zero_denominator: crate::measure::ZeroDenominator::Null,
        },
        Vec::new(),
        column("order_date"),
        BTreeSet::from([Grain::Month]),
        Vec::new(),
        None,
        Description::default(),
        Audience::Open,
    )
    .expect("no dimensions to duplicate")
}

fn ratio_over(customers_table: &str) -> Result<Definitions, InconsistentDefinitions> {
    let models = vec![
        model("orders", "local", &["amount_cents", "order_date"]),
        model_over("customers", "local", customers_table, &["id"]),
    ];
    Definitions::assemble(models, Vec::new(), vec![customer_ratio()])
}

#[test]
fn a_label_may_not_be_spelled_the_same_as_a_ratio_terms_table() {
    assert_eq!(ratio_over("revenue").unwrap_err(), shadowed_by("revenue"));
    drop(ratio_over("customer_rows").expect("a term table that shadows nothing loads"));
}

/// `revenue` bucketed through `calendar`, whose table is `calendar_table`.
fn bucketed_by(calendar_table: &str) -> Result<Definitions, InconsistentDefinitions> {
    let models = vec![
        model("orders", "local", &["amount_cents", "order_date", "day_key"]),
        model_over("calendar", "local", calendar_table, &["day_key", "order_date"]),
    ];
    let relationships = vec![hop("orders_calendar", "orders", "calendar", "day_key", "day_key")];
    let revenue = metric("revenue", Vec::new()).with_shared_calendar(model_name("calendar"));
    Definitions::assemble(models, relationships, vec![revenue])
}

#[test]
fn a_label_may_not_be_spelled_the_same_as_a_shared_calendars_table() {
    assert_eq!(bucketed_by("revenue").unwrap_err(), shadowed_by("revenue"));
    drop(bucketed_by("days").expect("a calendar table that shadows nothing loads"));
}

/// The spellings a table may take against the time bucket's label: its own and one that differs in
/// case only, which the coarsest case rule folds to the same thing.
const BUCKET_SPELLINGS: [&str; 2] = ["period", "Period"];

#[test]
fn a_table_named_like_the_time_bucket_loads_wherever_a_statement_reads_it() {
    for spelling in BUCKET_SPELLINGS {
        let own = vec![model_over("orders", "local", spelling, &["amount_cents", "order_date"])];
        drop(Definitions::assemble(own, Vec::new(), vec![metric("revenue", Vec::new())]).expect("a metric's own table loads"));
        drop(through_customers(spelling).expect("an intermediate hop's table loads"));
        drop(ratio_over(spelling).expect("a ratio term's table loads"));
        drop(bucketed_by(spelling).expect("a shared calendar's table loads"));
    }
}

#[test]
fn a_table_named_like_the_time_bucket_leaves_the_other_tables_held_against_the_labels() {
    for spelling in BUCKET_SPELLINGS {
        let beside = |customers_table: &str| {
            let models = vec![
                model_over("orders", "local", spelling, &["amount_cents", "order_date"]),
                model_over("customers", "local", customers_table, &["id"]),
            ];
            Definitions::assemble(models, Vec::new(), vec![customer_ratio()])
        };
        drop(beside("customer_rows").expect("a table that shadows nothing loads beside it"));
        assert_eq!(beside("revenue").unwrap_err(), shadowed_by("revenue"));
    }
}
