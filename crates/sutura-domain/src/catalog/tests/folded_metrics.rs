//! Two metrics whose names differ only in case are one result label, and a catalog holding both does
//! not load.

use super::*;
use crate::model::IdentifierCase;

fn assembled(names: &[&str]) -> Result<Definitions, InconsistentDefinitions> {
    let (models, relationships) = two_models();
    let metrics = names.iter().map(|name| metric(name, Vec::new())).collect();
    Definitions::assemble(models, relationships, metrics)
}

#[test]
fn two_metrics_that_differ_only_in_case_are_refused_and_two_that_differ_in_spelling_load() {
    assert_eq!(
        assembled(&["revenue", "margin", "Revenue"]).unwrap_err(),
        InconsistentDefinitions::TwoMetricsOneLabel {
            first: metric_name("Revenue"),
            second: metric_name("revenue"),
        }
    );
    drop(assembled(&["revenue", "margin"]).expect("two names that fold apart load"));
    assert_eq!(
        assembled(&["revenue", "revenue"]).unwrap_err(),
        InconsistentDefinitions::DuplicateMetric {
            metric: metric_name("revenue")
        },
        "an exact repeat is still a duplicate and not a folded pair"
    );
}

#[test]
fn a_pair_is_refused_exactly_when_the_coarsest_rule_calls_it_one_name() {
    for (left, right) in [
        ("revenue", "Revenue"),
        ("REVENUE", "revenue"),
        ("revenue_2", "Revenue_2"),
        ("revenue", "revenue2"),
        ("revenue", "margin"),
    ] {
        assert_eq!(
            assembled(&[left, right]).is_err(),
            IdentifierCase::COARSEST.names_one_thing(left, right),
            "{left} and {right}"
        );
    }
}
