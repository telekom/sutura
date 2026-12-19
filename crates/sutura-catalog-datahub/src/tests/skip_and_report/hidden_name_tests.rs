//! A discovery dataset name and field path reach the agent prompt, so neither may hold a hidden
//! character: the dataset or the field is skipped and reported, never listed.

use super::*;

fn metadata_only(snapshot: Snapshot) -> DataHubCatalog<Stub> {
    over(snapshot).with_metadata_only(true)
}

#[test]
fn a_dataset_name_holding_a_hidden_character_is_skipped_and_reported() {
    let rows = ["shop.sales\u{202E}", "shop.margin\u{E0041}", "shop.orders"]
        .into_iter()
        .map(|table| dataset(table, &["amount"], "orders"))
        .collect();
    let catalog = metadata_only(Snapshot::new(rows, Vec::new(), Vec::new()));
    let pinned = catalog.load().expect("the plain dataset still loads");
    let listed: Vec<String> = pinned
        .definitions()
        .models()
        .values()
        .map(|model| model.table().to_string())
        .collect();
    assert_eq!(listed, ["shop.orders"]);
    let report = catalog.last_report().expect("the skipped datasets are reported");
    assert_eq!(report.counts().get("invalid_table_path"), Some(&2));
}

#[test]
fn a_field_path_holding_a_hidden_character_is_skipped_and_the_field_dropped() {
    let rows = vec![dataset(
        "shop.orders",
        &["amount", "total\u{200B}", "note\u{E0041}"],
        "orders",
    )];
    let catalog = metadata_only(Snapshot::new(rows, Vec::new(), Vec::new()));
    let pinned = catalog.load().expect("the dataset keeps its plain field");
    let model = pinned.definitions().models().values().next().expect("the dataset is a model");
    let fields: Vec<&str> = model.metadata_columns().iter().map(|column| column.name().as_str()).collect();
    assert_eq!(fields, ["amount"]);
    let report = catalog.last_report().expect("the dropped fields are reported");
    assert_eq!(report.counts().get("invalid_column"), Some(&2));
}

#[test]
fn a_strict_load_refuses_a_dataset_name_or_field_path_holding_a_hidden_character() {
    let named = vec![dataset("shop.sales\u{202E}", &["amount"], "orders")];
    let pathed = vec![dataset("shop.orders", &["amount\u{200B}"], "orders")];
    for (rows, code) in [(named, 0x202E_u32), (pathed, 0x200B)] {
        let result = metadata_only(Snapshot::new(rows, Vec::new(), Vec::new()))
            .with_strict(true)
            .load();
        let Err(DataHubError::MetadataName { cause, .. }) = result else {
            panic!(
                "a strict load refuses with the metadata name cause: {:?}",
                result.map(|_pinned| ())
            );
        };
        let cause = format!("{cause:?}");
        assert!(cause.contains("HiddenCharacter"), "{cause}");
        assert!(cause.contains(&code.to_string()), "{cause}");
    }
}
