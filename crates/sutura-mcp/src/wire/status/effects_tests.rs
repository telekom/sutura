//! `describe_catalog_status` names what each skip cost the catalog, structured and as text.

use std::collections::BTreeMap;

use serde_json::json;
use sutura_domain::pinned::{CatalogLoadStatus, SkipEffect};

use super::CatalogStatusContent;

fn status() -> CatalogLoadStatus {
    CatalogLoadStatus::new(3, BTreeMap::from([("invalid_column_description", 1), ("no_schema", 2)])).with_effects(BTreeMap::from(
        [(SkipEffect::DatasetLeftOut, 2), (SkipEffect::DatasetDegraded, 1)],
    ))
}

#[test]
fn the_structured_answer_carries_the_effect_tally() {
    let content = serde_json::to_value(CatalogStatusContent::of(&status())).expect("the answer serializes");
    assert_eq!(content["effects"], json!({ "dataset_left_out": 2, "dataset_degraded": 1 }));
    assert_eq!(content["counts"], json!({ "invalid_column_description": 1, "no_schema": 2 }));
}

#[test]
fn the_text_lists_each_effect_after_the_reasons() {
    assert_eq!(
        CatalogStatusContent::of(&status()).as_text(),
        "total: 3\nmodels: 0\ninvalid_column_description: 1\nno_schema: 2\neffect dataset_degraded: 1\neffect dataset_left_out: 2"
    );
}

#[test]
fn a_clean_status_has_an_empty_effects_object() {
    let content = serde_json::to_value(CatalogStatusContent::of(&CatalogLoadStatus::default())).expect("the answer serializes");
    assert_eq!(content["effects"], json!({}));
}
