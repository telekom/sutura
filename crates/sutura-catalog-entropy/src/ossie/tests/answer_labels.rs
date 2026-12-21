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
    let data = json!({"time": ["subscriptions.month"], "answer_label": 7});
    let not_text = metric(
        "a",
        "SUM(subscriptions.mrr_cents)",
        json!([{"vendor_name": "ENTROPY_DATA", "data": data.to_string()}]),
    );
    assert_eq!(
        compiled(not_text).expect_err("a label that is not text").reason(),
        "ossie_metric_extension"
    );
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
        "ossie_metric_collision",
    );
    assert_eq!(names, ["kept"]);
    assert_eq!(skipped, Some(2));
}

#[test]
fn a_label_spelling_another_metric_name_skips_only_the_labelled_metric() {
    let (names, skipped) = served(
        vec![labelled("a", "b"), labelled("b", "b_label"), good("kept")],
        "ossie_metric_collision",
    );
    assert_eq!(names, ["b", "kept"]);
    assert_eq!(skipped, Some(1));
}

#[test]
fn a_label_spelling_an_unlabelled_metric_name_skips_both_metrics() {
    let (names, skipped) = served(vec![labelled("a", "b"), good("b"), good("kept")], "ossie_metric_collision");
    assert_eq!(names, ["kept"]);
    assert_eq!(skipped, Some(2));
}

#[test]
fn a_label_spelling_the_table_the_metric_reads_skips_the_metric() {
    let (names, skipped) = served(vec![labelled("a", "subscriptions"), good("kept")], "inconsistent_metric");
    assert_eq!(names, ["kept"]);
    assert_eq!(skipped, Some(1));
}

#[test]
fn a_label_spelling_a_contract_metric_skips_the_semantic_metric_and_keeps_the_contract_one() {
    let contract_metric = json!([{
        "property": "sutura_metrics",
        "value": [{
            "name": "recurring_revenue",
            "definition": {
                "model": "subscriptions",
                "measure": {"simple": {"aggregate": "sum", "column": "mrr_cents"}},
                "time_column": "month",
                "grains": ["month"]
            }
        }]
    }]);
    let (catalog, server) = marketplace(
        contract_metric,
        Scripted::ok(&json!([model(
            "contract-1",
            vec![labelled("other", "recurring_revenue"), good("kept")]
        )])),
        0x0001_0000,
    );
    assert_eq!(metric_names(&catalog), ["kept", "recurring_revenue"]);
    let status = catalog.load_status();
    assert_eq!(status.counts().get("ossie_metric_collision"), Some(&1));
    assert_eq!(status.counts().get("inconsistent_metric"), None);
    drop(server.finish());
}

#[test]
fn colliding_labels_are_skipped_before_assembly_and_spend_none() {
    let (catalog, server) = listed(vec![model(
        "contract-1",
        vec![
            labelled("x", "shared"),
            labelled("y", "shared"),
            labelled("z", "SHARED"),
            labelled("a", "b"),
            labelled("b", "b_label"),
            good("kept"),
        ],
    )]);
    let catalog = catalog.with_assemblies(1);
    assert_eq!(metric_names(&catalog), ["b", "kept"]);
    assert_eq!(catalog.load_status().counts().get("ossie_metric_collision"), Some(&4));
    drop(server.finish());
}
