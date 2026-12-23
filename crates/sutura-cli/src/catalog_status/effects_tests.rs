//! `catalog-status` names what each skip cost the catalog, in text and in JSON.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use sutura_domain::pinned::{CatalogLoadStatus, SkipEffect, SkippedElement};

use super::render_catalog_status;

fn mixed() -> CatalogLoadStatus {
    let counts = BTreeMap::from([("invalid_column_description", 1), ("no_schema", 2)]);
    let offenders = vec![SkippedElement::new("urn:a", None, None, "no_schema").with_effect(SkipEffect::DatasetLeftOut)];
    CatalogLoadStatus::with_offenders(3, counts, offenders).with_effects(BTreeMap::from([
        (SkipEffect::DatasetLeftOut, 2),
        (SkipEffect::DatasetDegraded, 1),
    ]))
}

#[test]
fn the_json_carries_the_effect_tally_and_the_effect_of_each_offender() {
    let value: Value = serde_json::from_str(&render_catalog_status(&mixed(), true)).expect("--json is valid JSON");
    assert_eq!(value["effects"], json!({ "dataset_left_out": 2, "dataset_degraded": 1 }));
    assert_eq!(value["counts"], json!({ "invalid_column_description": 1, "no_schema": 2 }));
    assert_eq!(value["offenders"][0]["effect"], "dataset_left_out");
}

#[test]
fn the_text_lists_each_effect_after_the_reasons() {
    let rendered = render_catalog_status(&mixed(), false);
    let reasons = rendered.find("no_schema").expect("the reason is listed");
    let effect = rendered.find("effect dataset_left_out: 2").expect("the effect is listed");
    assert!(reasons < effect, "{rendered}");
    assert!(rendered.contains("effect dataset_degraded: 1"), "{rendered}");
}

#[test]
fn a_status_that_states_no_effect_renders_none() {
    let status = CatalogLoadStatus::with_offenders(
        1,
        BTreeMap::from([("invalid_metric", 1)]),
        vec![SkippedElement::new("urn:a", None, None, "invalid_metric")],
    );
    let value: Value = serde_json::from_str(&render_catalog_status(&status, true)).expect("--json is valid JSON");
    assert_eq!(value["effects"], json!({}));
    assert_eq!(value["offenders"][0]["effect"], Value::Null);
    assert!(
        !render_catalog_status(&status, false).contains("effect "),
        "no effect line without an effect"
    );
}
