use super::*;

/// An arm over a table named like the other arm's metric reads that table through an alias.
#[test]
fn an_arm_over_a_table_named_like_the_other_arms_metric_reads_it_through_an_alias() {
    let plan = StackedPlan::new(arm("revenue", "orders"), arm("orders", "order_items"), Vec::new())
        .expect("two arms on one source with one bucket and range stack");
    for &dialect in ALL {
        let text = sql(&plan, dialect);
        assert!(text.contains("0_t1"), "{dialect}:\n{text}");
    }
}
