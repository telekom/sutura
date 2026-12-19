//! A domain urn and an ownership type reach the agent prompt, so neither may hold a hidden character.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use sutura_domain::identity::Secret;

use crate::http::facets::{DomainNames, apply};
use crate::http::harvest::{apply_owners, harvest_dataset};
use crate::http::{Endpoint, HttpAspectReader, ReadBounds};

fn entity(extra: &Value) -> Value {
    let mut document = json!({
        "urn": "urn:li:dataset:(urn:li:dataPlatform:bigquery,acme.sales.orders,PROD)",
        "schemaMetadata": { "value": { "fields": [{ "fieldPath": "order_id" }] } },
    });
    document
        .as_object_mut()
        .expect("an entity is an object")
        .extend(extra.as_object().expect("extra aspects are an object").clone());
    document
}

#[test]
fn a_domain_urn_holding_a_hidden_character_is_not_served() {
    let value = entity(&json!({
        "domains": { "value": { "domains": [
            "urn:li:domain:sales\u{202E}",
            "urn:li:domain:risk\u{E0041}",
            "urn:li:domain:finance"
        ] } }
    }));
    let reader = HttpAspectReader::new(
        Endpoint::parse("http://127.0.0.1:8080").expect("an endpoint parses"),
        String::from("metric-property"),
        Secret::new("token"),
        ReadBounds::parse(5, 0x0001_0000).expect("read bounds parse"),
        None,
    );
    let dataset = harvest_dataset(&value, &mut BTreeSet::new(), true, &mut Vec::new())
        .expect("a strict harvest reads the dataset")
        .expect("a strict harvest never skips");
    let dataset = apply(&reader, &value, dataset, &DomainNames::default());
    assert_eq!(dataset.facets().domains(), ["urn:li:domain:finance"]);
}

#[test]
fn an_ownership_type_holding_a_hidden_character_is_not_listed() {
    let value = entity(&json!({
        "ownership": { "value": { "owners": [
            { "owner": "urn:li:corpuser:ada", "type": "DATA\u{202E}OWNER" },
            { "owner": "urn:li:corpuser:bob", "typeUrn": "urn:li:ownershipType:Tech\u{E0041}" },
            { "owner": "urn:li:corpuser:grace", "type": "STEWARD" }
        ] } }
    }));
    let mut dataset = harvest_dataset(&value, &mut BTreeSet::new(), true, &mut Vec::new())
        .expect("a strict harvest reads the dataset")
        .expect("a strict harvest never skips");
    apply_owners(&value, &mut dataset, true, true, &BTreeMap::new(), &mut Vec::new());
    assert_eq!(dataset.owners(), ["ada (UNKNOWN)", "bob (UNKNOWN)", "grace (STEWARD)"]);
}
