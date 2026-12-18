//! A tag, an owner and a glossary term reach the agent prompt, so none may hold a hidden character.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::{apply_owners, harvest_dataset};
use crate::http::owner_profiles::display_name;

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
fn a_tag_or_term_name_holding_a_hidden_character_is_not_harvested() {
    let value = entity(&json!({
        "globalTags": { "value": { "tags": [
            { "tag": "urn:li:tag:sales\u{202E}" },
            { "tag": "urn:li:tag:pii\u{E0041}" },
            { "tag": "urn:li:tag:finance" }
        ] } },
        "glossaryTerms": { "value": { "terms": [
            { "urn": "urn:li:glossaryTerm:Revenue\u{200B}" },
            { "urn": "urn:li:glossaryTerm:Margin" }
        ] } }
    }));
    let dataset = harvest_dataset(&value, &mut BTreeSet::new(), true, &mut Vec::new())
        .expect("a strict harvest reads the dataset")
        .expect("a strict harvest never skips");
    assert_eq!(dataset.tags(), ["urn:li:tag:finance"]);
    assert_eq!(dataset.terms(), ["Margin"]);
}

#[test]
fn a_profile_name_holding_a_hidden_character_is_not_a_display_name() {
    let profile = |name: &str| json!({"urn": "urn:li:corpuser:ada", "corpUserInfo": {"value": {"displayName": name}}});
    for name in ["Ada\u{202E}", "Ada\u{200B}Lovelace", "Ada\u{E0041}"] {
        let held = profile(name);
        assert_eq!(display_name(&held, "corpUserInfo", "displayName"), None, "{name:?}");
    }
    let plain = profile("Ada Lovelace");
    assert_eq!(display_name(&plain, "corpUserInfo", "displayName"), Some("Ada Lovelace"));
}

#[test]
fn an_owner_key_holding_a_hidden_character_is_not_listed() {
    let value = entity(&json!({
        "ownership": { "value": { "owners": [
            { "owner": "urn:li:corpuser:ada\u{202E}", "type": "DATAOWNER" },
            { "owner": "urn:li:corpuser:grace", "type": "DATAOWNER" }
        ] } }
    }));
    let mut dataset = harvest_dataset(&value, &mut BTreeSet::new(), true, &mut Vec::new())
        .expect("a strict harvest reads the dataset")
        .expect("a strict harvest never skips");
    apply_owners(&value, &mut dataset, true, true, &BTreeMap::new(), &mut Vec::new());
    assert_eq!(dataset.owners(), ["grace (DATAOWNER)"]);
}
