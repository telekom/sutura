//! A tag, an owner and a glossary term reach the agent prompt, so none may hold a hidden character.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::{Value, json};
use sutura_domain::identity::Secret;
use sutura_http_client::test_support::{FakeServer, Scripted};

use crate::http::harvest::{apply_owners, harvest_dataset};
use crate::http::{Budget, Endpoint, HttpAspectReader, OwnerProfileAspect, ReadBounds};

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
    let profile = |urn: &str, name: &str| json!({"urn": urn, "corpUserInfo": {"value": {"displayName": name}}});
    let server = FakeServer::start(vec![Scripted::ok(&json!([
        profile("urn:li:corpuser:ada", "Ada\u{202E}"),
        profile("urn:li:corpuser:bob", "Bob\u{200B}Smith"),
        profile("urn:li:corpuser:cat", "Cat\u{E0041}"),
        profile("urn:li:corpuser:grace", "Grace Hopper"),
    ]))]);
    let reader = HttpAspectReader::new(
        Endpoint::parse(&server.endpoint()).expect("a loopback endpoint parses"),
        String::from("metric-property"),
        Secret::new("token"),
        ReadBounds::parse(5, 0x0001_0000).expect("read bounds parse"),
        None,
    );
    let urns: Vec<String> = ["ada", "bob", "cat", "grace"]
        .iter()
        .map(|key| format!("urn:li:corpuser:{key}"))
        .collect();
    let names = reader
        .read_owner_profiles(Budget::opened(Duration::from_secs(5)), &urns, OwnerProfileAspect::User)
        .expect("the profiles are read");
    assert_eq!(
        names,
        BTreeMap::from([(String::from("urn:li:corpuser:grace"), String::from("Grace Hopper"))])
    );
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
