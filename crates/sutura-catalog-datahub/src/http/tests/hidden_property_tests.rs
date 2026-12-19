//! A structured property's values reach the agent prompt, so none may hold a hidden character.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use sutura_domain::catalog::StructuredPropertyPolicy;

use crate::http::harvest::harvest_dataset;
use crate::http::structured_properties::{Definitions, attach};

fn property(key: &str, values: &[&str]) -> Value {
    let values: Vec<Value> = values.iter().map(|value| json!({ "string": value })).collect();
    json!({ "propertyUrn": format!("urn:li:structuredProperty:{key}"), "values": values })
}

#[test]
fn a_structured_property_value_holding_a_hidden_character_is_not_served() {
    let entity = json!({
        "urn": "urn:li:dataset:(urn:li:dataPlatform:bigquery,acme.sales.orders,PROD)",
        "schemaMetadata": { "value": { "fields": [{ "fieldPath": "order_id" }] } },
        "structuredProperties": { "value": { "properties": [
            property("tier", &["gold\u{202E}", "silver", "bronze\u{E0041}", "line one\nline two"]),
            property("owner", &["team\u{200B}a"]),
            property("domain", &["finance"]),
        ] } },
    });
    let policy = StructuredPropertyPolicy::new(Vec::new(), Vec::new(), 4096, 16 * 1024).expect("a test policy is usable");
    let dataset = harvest_dataset(&entity, &mut BTreeSet::new(), true, &mut Vec::new())
        .expect("a strict harvest reads the dataset")
        .expect("a strict harvest never skips");
    let dataset = attach(dataset, &entity, &policy, &Definitions::new(), None);
    let served: Vec<_> = dataset
        .structured_properties()
        .iter()
        .map(|property| {
            (
                property.name().as_str(),
                property.values().iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        served,
        [("tier", vec!["silver", "line one\nline two"]), ("domain", vec!["finance"])]
    );
}
