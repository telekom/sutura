//! A column named the way a real source names it - a space, digits-only, a leading digit - loads
//! as a column rather than being skipped as `invalid_column`. Split from `skip_and_report.rs` to
//! keep that file under the line cap.

use super::*;

#[test]
fn a_column_named_the_way_a_source_system_names_it_is_not_skipped() {
    let snapshot = Snapshot::new(
        vec![dataset(
            "fct_order",
            &["amount_cents", "Zip Code", "16630"],
            "Net revenue orders.",
        )],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("every field is a usable column now");
    let model = pinned.definitions().models().values().next().expect("the dataset is a model");
    let mut names = model.columns().map(|column| column.name().to_string()).collect::<Vec<_>>();
    names.sort();
    assert_eq!(
        names,
        ["16630", "Zip Code", "amount_cents"],
        "a space, and a digits-only name, are columns, not skips"
    );
    assert!(
        catalog.last_report().is_none_or(|report| report.is_empty()),
        "nothing here should have been skipped"
    );
}

#[test]
fn metadata_only_keeps_the_complete_datahub_dataset_name_outside_sql_paths() {
    let rows = [
        ("oracle", "inst1.salesdb.world.sales.customers"),
        ("kafka", "order-created-value"),
        ("kafka", "shop.orders.v1.order_created"),
    ]
    .into_iter()
    .map(|(platform, table)| {
        let columns = if platform == "oracle" {
            vec![
                "id".to_owned(),
                "customer_lifetime_value_after_discounts_and_returns_in_reporting_currency".to_owned(),
            ]
        } else {
            vec!["id".to_owned()]
        };
        DatasetAspect::new(table.to_owned(), platform.to_owned(), columns, String::new())
    })
    .collect();
    let catalog = DataHubCatalog::new(name(), version(), BTreeMap::new(), Stub(Snapshot::new(rows, vec![], vec![])))
        .with_metadata_only(true);

    let pinned = catalog.load().expect("metadata-only paths are not SQL paths");
    assert_eq!(pinned.definitions().models().len(), 3);
    for model in pinned.definitions().models().values() {
        assert!(model.source().is_none());
        assert!(model.table().as_qualified().is_none());
    }
    let oracle = pinned
        .definitions()
        .models()
        .values()
        .find(|model| model.table().to_string().starts_with("inst1."))
        .expect("dotted Oracle path is present");
    let table = serde_json::to_value(oracle.table()).expect("metadata table serializes");
    let columns = table["metadata_columns"].as_array().expect("metadata columns are listed");
    assert!(
        columns
            .iter()
            .any(|column| { column["name"] == "customer_lifetime_value_after_discounts_and_returns_in_reporting_currency" }),
        "long metadata columns remain available in the discovery representation"
    );
    let names = pinned
        .definitions()
        .models()
        .values()
        .map(|model| model.table().to_string())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        names,
        [
            "inst1.salesdb.world.sales.customers",
            "order-created-value",
            "shop.orders.v1.order_created",
        ]
        .into_iter()
        .map(String::from)
        .collect()
    );
    assert!(catalog.last_report().is_none_or(|report| report.is_empty()));
}

#[test]
fn avro_field_metadata_follows_raw_paths_and_collisions_keep_the_raw_names() {
    let interleaved = "[version=2.0].[type=struct].address.[type=string].street";
    let key_id = "[version=2.0].[key=True].[type=string].id";
    let value_id = "[version=2.0].[type=string].id";
    let dataset = DatasetAspect::new(
        String::from("warehouse.sales.customers"),
        String::from("oracle"),
        vec![interleaved.to_owned(), key_id.to_owned(), value_id.to_owned()],
        String::from("A discovered dataset."),
    )
    .with_column_metadata([
        (
            interleaved.to_owned(),
            crate::document::ColumnMetadata::new(None, Some(String::from("Street name."))),
        ),
        (
            key_id.to_owned(),
            crate::document::ColumnMetadata::new(None, Some(String::from("Primary identifier."))),
        ),
        (
            value_id.to_owned(),
            crate::document::ColumnMetadata::new(None, Some(String::from("Value identifier."))),
        ),
    ]);
    let catalog = DataHubCatalog::new(
        name(),
        version(),
        BTreeMap::new(),
        Stub(Snapshot::new(vec![dataset], vec![], vec![])),
    )
    .with_metadata_only(true);
    let pinned = catalog.load().expect("metadata-only discovery loads");
    let model = pinned.definitions().models().values().next().expect("discovered model");
    let table = serde_json::to_value(model.table()).expect("metadata table serializes");
    let columns = table["metadata_columns"]
        .as_array()
        .expect("the discovery fields are retained");
    assert_eq!(columns.len(), 3);
    for (name, description) in [
        ("address.street", "Street name."),
        (key_id, "Primary identifier."),
        (value_id, "Value identifier."),
    ] {
        let column = columns
            .iter()
            .find(|column| column["name"] == name)
            .expect("decoded paths and distinct raw names remain visible");
        assert_eq!(column["description"], description);
    }
}
