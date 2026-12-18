//! Two arms whose result labels differ only in case project one column, so they are one label.

use super::*;

#[test]
fn a_metric_in_two_arms_under_names_that_differ_only_in_case_is_refused() {
    assert_eq!(
        stacked(&Arm::of("revenue"), &Arm::of("Revenue")),
        Err(StackedPlanError::DuplicateLabel {
            metric: metric("Revenue")
        })
    );
}
