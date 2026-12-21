//! A metric named like the time bucket's label is refused, because every question projects the
//! bucket under that label and the measure would be a second column of it.

use super::*;

#[test]
fn a_metric_named_period_in_any_case_is_refused_and_a_longer_name_loads() {
    for name in ["period", "Period", "PERIOD"] {
        let refused = declaring(name, Vec::new()).expect_err("a metric named like the time bucket must not construct");
        assert!(format!("{refused:?}").starts_with("MetricShadowsTimeBucket"), "{refused:?}");
    }
    drop(declaring("periodic_revenue", Vec::new()).expect("a name that only starts with the label loads"));
}
