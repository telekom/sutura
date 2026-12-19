//! Three metrics that fold together are refused as one group, so a caller dropping the group drops
//! every twin and none is left to be served beside its dropped siblings.

use super::*;

#[test]
fn three_metrics_that_differ_only_in_case_are_refused_as_one_group() {
    let (models, relationships) = two_models();
    let metrics = ["revenue", "margin", "REVENUE", "Revenue"]
        .iter()
        .map(|name| metric(name, Vec::new()))
        .collect();
    assert_eq!(
        Definitions::assemble(models, relationships, metrics).unwrap_err(),
        InconsistentDefinitions::MetricsOneLabel {
            metrics: vec![metric_name("REVENUE"), metric_name("Revenue"), metric_name("revenue")],
        }
    );
}
