use super::{DrillAcrossPlan, DrillAcrossPlanError, joined, local, metric};

#[test]
fn one_metric_in_two_arms_under_names_that_differ_only_in_case_does_not_construct() {
    let plan = DrillAcrossPlan::new(joined("revenue"), local("Revenue"), Vec::new());
    assert_eq!(
        plan,
        Err(DrillAcrossPlanError::DuplicateMetric {
            metric: metric("Revenue")
        })
    );
}
