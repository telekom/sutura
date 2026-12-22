//! This catalog classifies none of its skips, so its status states no effect.

use serde_json::{Value, json};

use super::{Report, SkipReason};

#[test]
fn a_status_with_skips_states_no_effects() {
    let mut report = Report::default();
    report.skip(SkipReason::InvalidMetric, "product", Some("revenue"));

    let status = serde_json::to_value(report.status()).expect("a status serializes");

    assert_eq!(status["total"], 1);
    assert_eq!(status["effects"], json!({}));
    assert_eq!(status["offenders"][0]["effect"], Value::Null);
}
