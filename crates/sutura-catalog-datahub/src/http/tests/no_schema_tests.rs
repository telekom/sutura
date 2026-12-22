//! A dataset with no `schemaMetadata` aspect holds no columns and is skipped as `no_schema`; a
//! `schemaMetadata` aspect that is present with the wrong shape stays `malformed_entity`.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::http::HttpReaderError;
use crate::http::harvest::harvest_dataset;

const URN: &str = "urn:li:dataset:(urn:li:dataPlatform:bigquery,acme.sales.orders,PROD)";

fn dataset(schema: Option<Value>) -> Value {
    let mut entity = json!({ "urn": URN });
    if let Some(schema) = schema {
        entity["schemaMetadata"] = schema;
    }
    entity
}

fn skip_codes(entity: &Value) -> Vec<&'static str> {
    let mut skips = Vec::new();
    let harvested =
        harvest_dataset(entity, &mut BTreeSet::new(), false, &mut skips).expect("a graceful harvest skips instead of refusing");
    assert!(harvested.is_none(), "{entity}: the dataset is not kept");
    skips.iter().map(|skip| skip.reason().code()).collect()
}

fn refused_field(entity: &Value) -> &'static str {
    match harvest_dataset(entity, &mut BTreeSet::new(), true, &mut Vec::new()) {
        Err(HttpReaderError::UnexpectedShape {
            entity: "dataset",
            field,
            ..
        }) => field,
        other => panic!("{entity}: expected a strict refusal, got {other:?}"),
    }
}

#[test]
fn an_absent_schema_aspect_is_no_schema_and_a_present_wrong_shape_stays_malformed() {
    let absent = dataset(None);
    assert_eq!(skip_codes(&absent), ["no_schema"]);
    assert_eq!(refused_field(&absent), "schemaMetadata.value.fields");

    let wrong_shapes = [
        json!({ "value": { "fields": "not-an-array" } }),
        json!({ "value": { "fields": {} } }),
        json!({ "value": { "fields": null } }),
        json!({ "value": {} }),
        json!({}),
        Value::Null,
    ];
    for schema in wrong_shapes {
        let entity = dataset(Some(schema));
        assert_eq!(skip_codes(&entity), ["malformed_entity"], "{entity}");
        assert_eq!(refused_field(&entity), "schemaMetadata.value.fields", "{entity}");
    }
}
