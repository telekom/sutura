//! A semantic-model metric whose name differs from a contract's only in case yields to it, as an
//! exact twin does: the definitions check folds case, so the contract's metric must not be the one
//! the later consistency check drops.

use super::*;

#[test]
fn a_semantic_metric_named_like_a_contract_metric_but_for_case_yields_to_it() {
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
        Scripted::ok(&json!([model("contract-1", vec![good("Recurring_Revenue"), good("other")])])),
        0x0001_0000,
    );
    let bundle = catalog.load().expect("a collision skips the metric, not the load");
    let metrics = bundle.definitions().metrics();
    assert_eq!(
        metrics.keys().map(MetricName::as_str).collect::<Vec<_>>(),
        ["other", "recurring_revenue"]
    );
    let status = catalog.load_status();
    assert_eq!(status.counts().get("ossie_metric_collision"), Some(&1));
    assert_eq!(status.counts().get("inconsistent_metric"), None);
    server.finish();
}

#[test]
fn two_semantic_metrics_that_differ_only_in_case_are_both_skipped() {
    let (catalog, server) = listed(vec![model(
        "contract-1",
        vec![good("revenue"), good("Revenue"), good("kept")],
    )]);
    assert_eq!(metric_names(&catalog), ["kept"]);
    let status = catalog.load_status();
    assert_eq!(status.counts().get("ossie_metric_collision"), Some(&2));
    assert_eq!(status.counts().get("inconsistent_metric"), None);
    server.finish();
}
