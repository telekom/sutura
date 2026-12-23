//! The status bodies name what each skip cost the catalog.

use std::collections::BTreeMap;

use serde_json::json;
use sutura_domain::pinned::{CatalogLoadStatus, SkipEffect, SkippedElement};

use super::super::{CatalogStatusBody, CatalogStatusDetailBody};

fn status() -> CatalogLoadStatus {
    let offenders = vec![
        SkippedElement::new("urn:a", None, None, "no_schema").with_effect(SkipEffect::DatasetLeftOut),
        SkippedElement::new("urn:b", None, None, "invalid_metric"),
    ];
    CatalogLoadStatus::with_offenders(2, BTreeMap::from([("invalid_metric", 1), ("no_schema", 1)]), offenders)
        .with_effects(BTreeMap::from([(SkipEffect::DatasetLeftOut, 1)]))
}

#[test]
fn the_counts_body_carries_the_effect_tally() {
    let body = serde_json::to_value(CatalogStatusBody::with_per_catalog(&status(), &[])).expect("the body serializes");
    assert_eq!(body["effects"], json!({ "dataset_left_out": 1 }));
    assert_eq!(body["counts"], json!({ "invalid_metric": 1, "no_schema": 1 }));
}

#[test]
fn the_detail_body_carries_the_tally_and_each_offenders_effect() {
    let body = serde_json::to_value(CatalogStatusDetailBody::of(&status())).expect("the body serializes");
    assert_eq!(body["effects"], json!({ "dataset_left_out": 1 }));
    let effect_of = |reason: &str| {
        body["offenders"]
            .as_array()
            .and_then(|offenders| offenders.iter().find(|offender| offender["reason"] == reason))
            .map(|offender| offender["effect"].clone())
    };
    assert_eq!(effect_of("no_schema"), Some(json!("dataset_left_out")));
    assert_eq!(
        effect_of("invalid_metric"),
        Some(json!(null)),
        "a skip with no stated effect has a null one"
    );
}

#[test]
fn a_clean_status_has_an_empty_effects_object() {
    let body = serde_json::to_value(CatalogStatusBody::with_per_catalog(&CatalogLoadStatus::default(), &[]))
        .expect("the body serializes");
    assert_eq!(body["effects"], json!({}));
}
