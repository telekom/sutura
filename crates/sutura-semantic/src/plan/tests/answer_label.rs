//! A planned answer projects the effective label of a metric and of a dimension, and a catalog that
//! declares none projects the names it always did.

use sutura_domain::catalog::{AnswerLabel, MetricIdentity};
use sutura_domain::plan::Arm;

use super::*;

fn label(raw: &str) -> AnswerLabel {
    AnswerLabel::parse(raw).expect("a test label is a label")
}

fn sum_of_amount() -> Measure {
    Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount_cents"))))
}

/// A metric on `facts` answering `name`, or `answered_as` when given, with a `region` dimension on
/// `customers` and a `channel` dimension on its own table, each under the label it is given.
fn metric(name: &str, answered_as: Option<&str>, region: Option<&str>, channel: Option<&str>) -> Metric {
    let mut identity = MetricIdentity::from(MetricName::parse(name).expect("a test metric is a metric"));
    if let Some(text) = answered_as {
        identity = identity.answered_as(label(text));
    }
    let relabelled = |dimension: Dimension, text: Option<&str>| match text {
        Some(text) => dimension.with_answer_label(label(text)),
        None => dimension,
    };
    Metric::new(
        identity,
        ModelName::parse("facts").expect("a test model is a model"),
        sum_of_amount(),
        Vec::new(),
        column("day"),
        BTreeSet::from([Grain::Month]),
        vec![
            relabelled(declared("region", "region_code", &["facts_customer"]), region),
            relabelled(
                Dimension::new(
                    dimension_name("channel"),
                    column("channel"),
                    None,
                    None,
                    Description::default(),
                ),
                channel,
            ),
        ],
        None,
        Description::default(),
        Audience::Open,
    )
    .expect("these entries do not collide")
}

fn june() -> TimeRange {
    TimeRange::new(
        Date::parse("2026-06-01").expect("a test date is a date"),
        Date::parse("2026-07-01").expect("a test date is a date"),
    )
    .expect("June is a range")
}

fn own_table() -> Model {
    model("facts", "local", &["amount_cents", "customer_key", "day", "channel"])
}

fn on_channel<'a>(metrics: Vec<&'a Metric>, facts: &'a Model) -> Resolution<'a> {
    let first = metrics.first().copied().expect("a question names a metric");
    Resolution {
        metric: first,
        keys: vec![ResolvedDimension {
            dimension: first
                .dimension(&dimension_name("channel"))
                .expect("the metric declares this dimension"),
            join: None,
        }],
        metrics,
        model: facts,
        grain: Grain::Month,
        range: june(),
        filters: Vec::new(),
        top: None,
        cross: None,
    }
}

#[test]
fn one_statement_projects_the_label_of_a_metric_and_of_a_dimension() {
    let facts = own_table();
    let labelled = metric("period", Some("period_total"), None, Some("sales_channel"));
    assert_eq!(
        mono(&on_channel(vec![&labelled], &facts)).result_labels(),
        ["sales_channel", "period", "period_total"]
    );

    let unlabelled = metric("revenue", None, None, None);
    assert_eq!(
        mono(&on_channel(vec![&unlabelled], &facts)).result_labels(),
        ["channel", "period", "revenue"]
    );
}

#[test]
fn a_statement_over_several_metrics_projects_each_metrics_own_label() {
    let facts = own_table();
    let (labelled, unlabelled) = (
        metric("period", Some("period_total"), None, None),
        metric("revenue", None, None, None),
    );
    assert_eq!(
        mono(&on_channel(vec![&labelled, &unlabelled], &facts)).result_labels(),
        ["channel", "period", "period_total", "revenue"]
    );
}

/// `corpus`'s question by `region`, which is on another data system, and by `channel`, which is on
/// the metric's own table.
fn by_region_and_channel<'a>(corpus: &'a TwoSources, metric: &'a Metric) -> Resolution<'a> {
    let mut asked = corpus.asking(vec![metric], true);
    asked.keys.push(ResolvedDimension {
        dimension: metric
            .dimension(&dimension_name("channel"))
            .expect("the metric declares this dimension"),
        join: None,
    });
    asked
}

#[test]
fn a_federated_answer_carries_the_label_of_its_measure_and_of_each_key() {
    let corpus = TwoSources::new();
    let labelled = metric("period", Some("period_total"), Some("area"), Some("sales_channel"));
    let Plan::Federated(planned) = plan(&by_region_and_channel(&corpus, &labelled)).expect("this plans") else {
        panic!("a dimension on another data system is a federated plan");
    };
    assert_eq!(planned.measure_label(), "period_total");
    assert_eq!(
        planned.keys().iter().map(AnswerKey::label).collect::<Vec<_>>(),
        ["area", "sales_channel"]
    );
    let on_fact: Vec<&str> = planned
        .fact()
        .keys()
        .iter()
        .map(sutura_domain::plan::PlanKey::label)
        .collect();
    assert!(on_fact.contains(&"sales_channel"), "the fact leg's own key: {on_fact:?}");
    let on_lookup: Vec<&str> = lookup_at(&planned, 0)
        .keys()
        .iter()
        .map(sutura_domain::plan::PlanKey::label)
        .collect();
    assert!(on_lookup.contains(&"area"), "the lookup leg's key: {on_lookup:?}");

    let unlabelled = metric("revenue", None, None, None);
    let Plan::Federated(planned) = plan(&by_region_and_channel(&corpus, &unlabelled)).expect("this plans") else {
        panic!("a dimension on another data system is a federated plan");
    };
    assert_eq!(planned.measure_label(), "revenue");
    assert_eq!(
        planned.keys().iter().map(AnswerKey::label).collect::<Vec<_>>(),
        ["region", "channel"]
    );
}

#[test]
fn each_arm_of_a_drill_across_answer_carries_its_own_measure_label() {
    let corpus = TwoSources::new();
    let revenue = metric("period", Some("period_total"), Some("area"), None);
    let orders = model("orders", "other", &["amount", "region_code", "day"]);
    let sales = Metric::new(
        MetricIdentity::from(MetricName::parse("sales").expect("a test metric is a metric")).answered_as(label("sales_total")),
        ModelName::parse("orders").expect("a test model is a model"),
        Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount")))),
        Vec::new(),
        column("day"),
        BTreeSet::from([Grain::Month]),
        vec![
            Dimension::new(
                dimension_name("region"),
                column("region_code"),
                None,
                None,
                Description::default(),
            )
            .with_answer_label(label("area")),
        ],
        None,
        Description::default(),
        Audience::Open,
    )
    .expect("no dimensions to collide");
    let sales_alone = Resolution {
        metric: &sales,
        metrics: vec![&sales],
        model: &orders,
        grain: Grain::Month,
        range: june(),
        keys: vec![ResolvedDimension {
            dimension: sales
                .dimension(&dimension_name("region"))
                .expect("the metric declares this dimension"),
            join: None,
        }],
        filters: Vec::new(),
        top: None,
        cross: None,
    };
    let resolved = crate::resolve::Resolved {
        whole: corpus.asking(vec![&revenue, &sales], true),
        per_metric: vec![corpus.asking(vec![&revenue], true), sales_alone],
    };
    let Ok(Plan::DrillAcross(across)) = crate::plan::plan_resolved(&resolved, PlanCeilings::DEFAULT) else {
        panic!("a joined arm beside a local one is a drill-across plan");
    };
    assert!(matches!(
        across.arms().iter().collect::<Vec<_>>()[..],
        [Arm::Joined(_), Arm::Local(_)]
    ));
    assert_eq!(
        across.arms().iter().map(Arm::measure_label).collect::<Vec<_>>(),
        ["period_total", "sales_total"]
    );
    assert_eq!(across.keys(), ["area"]);
}
