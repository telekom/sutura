//! The label rules `Definitions::assemble` holds, because they read a metric against its neighbours
//! or against the catalog: dimensions against the time bucket and the measure, metrics against each
//! other, one dimension name across metrics, and labels against the tables a statement reads.

use super::answer_label_support::*;
use super::*;

fn metric_of(name: &str, answer: Option<&str>, dimensions: Vec<Dimension>) -> Metric {
    metric_as(name, answer, dimensions).expect("a test metric constructs")
}

#[test]
fn a_dimension_named_period_loads_only_under_another_label() {
    let refused = assemble(vec![metric_of("revenue", None, vec![dimension_as("period", None)])]).unwrap_err();
    assert_eq!(
        refused,
        InconsistentDefinitions::DimensionShadowsTimeBucket {
            metric: metric_name("revenue"),
            dimension: dimension_name("period"),
        }
    );
    drop(
        assemble(vec![metric_of(
            "revenue",
            None,
            vec![dimension_as("period", Some("period_value"))],
        )])
        .expect("labelled loads"),
    );
}

#[test]
fn a_dimension_label_that_spells_the_measure_is_refused() {
    let shadows = |metric: &str, dimension: &str| InconsistentDefinitions::DimensionShadowsMeasure {
        metric: metric_name(metric),
        dimension: dimension_name(dimension),
    };
    let by_label = metric_of("revenue", None, vec![dimension_as("region", Some("Revenue"))]);
    assert_eq!(assemble(vec![by_label]).unwrap_err(), shadows("revenue", "region"));
    let by_name = metric_of("revenue", Some("total"), vec![dimension_as("region", Some("revenue"))]);
    assert_eq!(assemble(vec![by_name]).unwrap_err(), shadows("revenue", "region"));
    let by_metric_label = metric_of("revenue", Some("total"), vec![dimension_as("total", None)]);
    assert_eq!(assemble(vec![by_metric_label]).unwrap_err(), shadows("revenue", "total"));
    let name_spells_metric_label = metric_of("revenue", Some("total"), vec![dimension_as("total", Some("bucket"))]);
    assert_eq!(
        assemble(vec![name_spells_metric_label]).unwrap_err(),
        shadows("revenue", "total")
    );
    let both_labelled = metric_of(
        "period",
        Some("period_value"),
        vec![dimension_as("region", Some("period_value"))],
    );
    assert_eq!(assemble(vec![both_labelled]).unwrap_err(), shadows("period", "region"));
}

#[test]
fn a_dimension_may_keep_the_name_of_the_metric_when_it_is_answered_elsewhere() {
    drop(
        assemble(vec![metric_of(
            "revenue",
            None,
            vec![dimension_as("revenue", Some("revenue_bucket"))],
        )])
        .expect("loads"),
    );
    drop(
        assemble(vec![metric_of("revenue", None, vec![dimension_as("revenue", None)])])
            .expect_err("the same name unlabelled is refused"),
    );
}

#[test]
fn two_metrics_with_one_effective_label_are_refused() {
    let group = |names: &[&str]| InconsistentDefinitions::MetricsOneLabel {
        metrics: names.iter().map(|name| metric_name(name)).collect(),
    };
    let both_labelled = vec![
        metric_of("alpha", Some("total"), vec![]),
        metric_of("beta", Some("TOTAL"), vec![]),
    ];
    assert_eq!(assemble(both_labelled).unwrap_err(), group(&["alpha", "beta"]));
    let label_spells_name = vec![metric_of("alpha", Some("beta"), vec![]), metric_of("beta", None, vec![])];
    assert_eq!(assemble(label_spells_name).unwrap_err(), group(&["alpha", "beta"]));
    drop(
        assemble(vec![
            metric_of("alpha", Some("total"), vec![]),
            metric_of("beta", Some("net"), vec![]),
        ])
        .expect("distinct"),
    );
}

#[test]
fn one_dimension_name_has_one_label_across_the_catalog() {
    let disagree = InconsistentDefinitions::DimensionLabelsDisagree {
        dimension: dimension_name("region"),
        first: metric_name("alpha"),
        second: metric_name("beta"),
    };
    let pair = |first: Option<&str>, second: Option<&str>| {
        assemble(vec![
            metric_of("alpha", None, vec![dimension_as("region", first)]),
            metric_of("beta", None, vec![dimension_as("region", second)]),
        ])
    };
    assert_eq!(pair(None, Some("area")).unwrap_err(), disagree);
    assert_eq!(pair(Some("area"), None).unwrap_err(), disagree);
    assert_eq!(pair(Some("area"), Some("Area")).unwrap_err(), disagree);
    drop(pair(Some("area"), Some("area")).expect("one label loads"));
    drop(pair(None, None).expect("no label loads"));
}

#[test]
fn a_label_is_held_against_the_tables_a_statement_reads() {
    let shadowed = |label: &str| InconsistentDefinitions::LabelShadowsTable {
        metric: metric_name("revenue"),
        label: String::from(label),
        table: TableName::parse("orders").expect("a test table is a table"),
    };
    let labelled = metric_of("revenue", Some("Orders"), vec![]);
    assert_eq!(assemble_over("orders", vec![labelled]).unwrap_err(), shadowed("Orders"));
    let dimension = metric_of("revenue", None, vec![dimension_as("region", Some("orders"))]);
    assert_eq!(assemble_over("orders", vec![dimension]).unwrap_err(), shadowed("orders"));
    let renamed = metric_of("orders", Some("order_total"), vec![dimension_as("region", Some("area"))]);
    drop(assemble_over("orders", vec![renamed]).expect("the name is not projected once it is relabelled"));
}
