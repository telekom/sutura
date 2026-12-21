//! A group of more than two metrics that fold together is dropped whole: the check names one pair a
//! round, and a twin left over would be served under a name its dropped twins also had.

use super::folded_metrics::load_metrics;

#[test]
fn three_metrics_that_differ_only_in_case_are_all_dropped() {
    let (kept, dropped) = load_metrics(&["REVENUE", "Revenue", "revenue", "orders_total"]);
    assert_eq!(kept, ["orders_total"]);
    assert_eq!(dropped, Some(3));
}
