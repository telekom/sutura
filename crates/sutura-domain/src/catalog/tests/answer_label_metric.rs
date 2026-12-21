//! The label rules `Metric::new` holds, because it is the last place a metric's own entries are
//! visible: the metric's label against the time bucket, and two dimensions against each other.

use super::answer_label_support::*;
use super::*;

#[test]
fn a_metric_named_period_loads_only_under_another_label() {
    let refused = metric_as("period", None, Vec::new()).expect_err("an unlabelled metric named period is refused");
    assert_eq!(
        refused,
        InconsistentDefinitions::MetricShadowsTimeBucket {
            metric: metric_name("period")
        }
    );
    let labelled = metric_as("period", Some("period_value"), Vec::new()).expect("a labelled one loads");
    assert_eq!(labelled.answer_label(), "period_value");
    assert_eq!(labelled.name().as_str(), "period");
}

#[test]
fn an_unlabelled_entry_is_answered_under_its_name() {
    let metric = metric_as("revenue", None, vec![dimension_as("region", None)]).expect("loads");
    assert_eq!(metric.answer_label(), "revenue");
    assert_eq!(
        metric.dimensions().values().next().expect("one dimension").answer_label(),
        "region"
    );
}

fn clash(first: Dimension, second: Dimension) -> InconsistentDefinitions {
    metric_as("revenue", None, vec![first, second]).expect_err("the pair must not construct")
}

fn two_one_label(first: &str, second: &str) -> InconsistentDefinitions {
    InconsistentDefinitions::TwoDimensionsOneLabel {
        metric: metric_name("revenue"),
        first: dimension_name(first),
        second: dimension_name(second),
    }
}

#[test]
fn two_dimensions_with_one_label_are_refused() {
    assert_eq!(
        clash(dimension_as("region", Some("area")), dimension_as("zone", Some("AREA"))),
        two_one_label("region", "zone")
    );
}

#[test]
fn a_label_that_spells_another_dimensions_name_is_refused_from_either_side() {
    assert_eq!(
        clash(dimension_as("region", Some("zone")), dimension_as("zone", None)),
        two_one_label("region", "zone")
    );
    assert_eq!(
        clash(dimension_as("zone", None), dimension_as("region", Some("ZONE"))),
        two_one_label("zone", "region")
    );
}

#[test]
fn a_label_that_spells_the_name_of_a_labelled_dimension_is_refused() {
    assert_eq!(
        clash(dimension_as("region", Some("zone")), dimension_as("zone", Some("belt"))),
        two_one_label("region", "zone")
    );
    assert_eq!(
        clash(dimension_as("zone", Some("belt")), dimension_as("region", Some("zone"))),
        two_one_label("zone", "region")
    );
}

#[test]
fn dimensions_with_distinct_names_and_labels_load_and_a_name_the_label_replaced_is_free() {
    drop(
        metric_as(
            "revenue",
            None,
            vec![dimension_as("region", Some("area")), dimension_as("zone", Some("belt"))],
        )
        .expect("distinct"),
    );
    drop(
        metric_as(
            "revenue",
            None,
            vec![dimension_as("region", Some("area")), dimension_as("area_code", None)],
        )
        .expect("distinct"),
    );
}

#[test]
fn a_dimension_named_period_loads_under_another_label() {
    drop(metric_as("revenue", None, vec![dimension_as("period", Some("period_value"))]).expect("labelled"));
}
