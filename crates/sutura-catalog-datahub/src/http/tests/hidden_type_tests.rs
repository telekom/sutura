//! A column's native data type is shown beside its path, so it may not hold a hidden character.

use std::collections::BTreeSet;

use serde_json::json;

use crate::http::harvest::harvest_dataset;

#[test]
fn a_native_data_type_holding_a_hidden_character_is_not_harvested() {
    let value = json!({
        "urn": "urn:li:dataset:(urn:li:dataPlatform:bigquery,acme.sales.orders,PROD)",
        "schemaMetadata": { "value": { "fields": [
            { "fieldPath": "order_id", "nativeDataType": "VARCHAR\u{202E}" },
            { "fieldPath": "region", "nativeDataType": "TEXT\u{E0041}" },
            { "fieldPath": "note", "nativeDataType": "CHAR\u{200B}" },
            { "fieldPath": "amount", "nativeDataType": "NUMBER(10,2)" }
        ] } },
    });
    let dataset = harvest_dataset(&value, &mut BTreeSet::new(), true, &mut Vec::new())
        .expect("a strict harvest reads the dataset")
        .expect("a strict harvest never skips");
    let data_type = |column: &str| {
        dataset
            .column_metadata(column)
            .and_then(crate::document::ColumnMetadata::data_type)
    };
    assert_eq!(dataset.columns().len(), 4, "the columns stay, only the type is withheld");
    assert_eq!(data_type("order_id"), None);
    assert_eq!(data_type("region"), None);
    assert_eq!(data_type("note"), None);
    assert_eq!(data_type("amount"), Some("NUMBER(10,2)"));
}
