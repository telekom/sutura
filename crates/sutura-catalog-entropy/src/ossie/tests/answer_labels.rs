//! A metric's vendor extension may declare the label its answer column carries. The label is parsed
//! once, and a metric it makes unloadable is skipped on its own: the rest of the document loads.

use super::*;

fn labelled(name: &str, label: &str) -> Value {
    let data = json!({"time": ["subscriptions.month"], "answer_label": label});
    metric(
        name,
        "SUM(subscriptions.mrr_cents)",
        json!([{"vendor_name": "ENTROPY_DATA", "data": data.to_string()}]),
    )
}

/// The metric names a load served, and how many metrics it skipped under a reason.
type Served = (Vec<String>, Option<usize>);

fn served(metrics: Vec<Value>, reason: &str) -> Served {
    let (catalog, server) = listed(vec![model("contract-1", metrics)]);
    let names = metric_names(&catalog);
    let skipped = catalog.load_status().counts().get(reason).copied();
    drop(server.finish());
    (names, skipped)
}

#[test]
fn a_metric_named_period_loads_under_its_answer_label_and_without_one_is_skipped() {
    let (catalog, server) = listed(vec![model(
        "contract-1",
        vec![labelled("period", "period_value"), good("kept")],
    )]);
    let bundle = catalog.load().expect("the marketplace loads");
    let metrics = bundle.definitions().metrics();
    let period = metrics
        .get(&MetricName::parse("period").expect("a metric name"))
        .expect("the labelled metric loads");
    assert_eq!(period.answer_label(), "period_value");
    let kept = metrics
        .get(&MetricName::parse("kept").expect("a metric name"))
        .expect("the other metric loads");
    assert_eq!(kept.answer_label(), "kept");
    drop(server.finish());

    let (names, skipped) = served(vec![good("period"), good("kept")], "ossie_metric_definition");
    assert_eq!(names, ["kept"]);
    assert_eq!(skipped, Some(1));
}

#[test]
fn an_unusable_answer_label_skips_its_metric_and_the_others_load() {
    let (names, skipped) = served(
        vec![
            labelled("a", "period"),
            labelled("b", "1st"),
            labelled("c", "two words"),
            good("kept"),
        ],
        "ossie_metric_answer_label",
    );
    assert_eq!(names, ["kept"]);
    assert_eq!(skipped, Some(3));
    assert_eq!(
        compiled(labelled("a", "Period"))
            .expect_err("a label that folds to the time bucket")
            .reason(),
        "ossie_metric_answer_label"
    );
}

#[test]
fn two_metrics_under_one_label_are_both_skipped() {
    let (names, skipped) = served(
        vec![labelled("a", "shared"), labelled("b", "Shared"), good("kept")],
        "inconsistent_metric",
    );
    assert_eq!(names, ["kept"]);
    assert_eq!(skipped, Some(2));
}

#[test]
fn a_label_spelling_another_metric_name_skips_only_the_labelled_metric() {
    let (names, skipped) = served(
        vec![labelled("a", "b"), labelled("b", "b_label"), good("kept")],
        "inconsistent_metric",
    );
    assert_eq!(names, ["b", "kept"]);
    assert_eq!(skipped, Some(1));
}

#[test]
fn a_label_spelling_the_table_the_metric_reads_skips_the_metric() {
    let (names, skipped) = served(vec![labelled("a", "subscriptions"), good("kept")], "inconsistent_metric");
    assert_eq!(names, ["kept"]);
    assert_eq!(skipped, Some(1));
}
