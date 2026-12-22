//! What each skip cost the catalog, read off the load status as JSON text: a dataset left out
//! counts apart from a description dropped from a dataset that still loads.

use serde_json::{Value, json};
use sutura_domain::pinned::CatalogLoadStatus;

use super::*;
use crate::document::ColumnMetadata;

/// A dataset whose one column carries a description the catalog cannot keep.
fn with_unusable_column_description(table: &str) -> DatasetAspect {
    let description = format!("net{}revenue", '\u{200F}');
    dataset(table, &["amount"], "Orders.")
        .with_column_metadata([("amount".to_owned(), ColumnMetadata::new(None, Some(description)))])
}

/// The status of a load over `datasets`, as the JSON every surface renders it from.
fn loaded_status(datasets: Vec<DatasetAspect>) -> (CatalogLoadStatus, Value) {
    let catalog = over(Snapshot::new(datasets, Vec::new(), Vec::new()));
    drop(catalog.load().expect("a skipped element does not fail the load"));
    let status = catalog.load_status();
    let json = serde_json::to_value(&status).expect("a status serializes");
    (status, json)
}

#[test]
fn a_mixed_load_tells_a_left_out_dataset_from_a_dropped_description() {
    let (_, status) = loaded_status(vec![
        dataset("no_columns", &[], "Orders."),
        with_unusable_column_description("described"),
        dataset("fct_order", &["amount_cents"], "Orders."),
    ]);

    assert_eq!(status["effects"], json!({ "dataset_left_out": 1, "dataset_degraded": 1 }));
    assert_eq!(status["counts"], json!({ "no_fields": 1, "invalid_column_description": 1 }));
    assert_eq!(status["total"], 2);
    let effect_of = |reason: &str| {
        status["offenders"]
            .as_array()
            .and_then(|offenders| offenders.iter().find(|offender| offender["reason"] == reason))
            .map(|offender| offender["effect"].clone())
    };
    assert_eq!(effect_of("no_fields"), Some(json!("dataset_left_out")));
    assert_eq!(effect_of("invalid_column_description"), Some(json!("dataset_degraded")));
}

#[test]
fn a_merged_status_sums_its_effects_as_it_sums_its_counts() {
    let (mut merged, _) = loaded_status(vec![dataset("no_columns", &[], "Orders.")]);
    let (second, _) = loaded_status(vec![
        dataset("no_columns", &[], "Orders."),
        dataset("fct_order", &["amount_cents", "bad\"col"], "Orders."),
    ]);
    merged.merge(&second);

    let merged = serde_json::to_value(&merged).expect("a status serializes");
    assert_eq!(merged["effects"], json!({ "dataset_left_out": 2, "dataset_degraded": 1 }));
    assert_eq!(merged["counts"], json!({ "no_fields": 2, "invalid_column": 1 }));
    assert_eq!(merged["total"], 3);
}

#[test]
fn a_load_that_skipped_nothing_reports_an_empty_effects_object() {
    let (_, status) = loaded_status(vec![dataset("fct_order", &["amount_cents"], "Orders.")]);
    assert_eq!(status["total"], 0);
    assert_eq!(status["effects"], json!({}));
}
