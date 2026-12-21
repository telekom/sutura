//! A dataset's subtypes, view text, custom properties and containers are shown to a reader, so none
//! may hold a hidden character.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use sutura_domain::catalog::ViewFacetPolicy;
use sutura_domain::identity::Secret;
use sutura_http_client::test_support::{FakeServer, Scripted};

use crate::http::view_facets::{Containers, container_urn, harvest};
use crate::http::{Budget, Endpoint, HttpAspectReader, ReadBounds};

fn dataset(extra: &Value) -> Value {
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
fn a_subtype_view_text_or_custom_property_holding_a_hidden_character_is_not_served() {
    let entity = dataset(&json!({
        "subTypes": { "value": { "typeNames": ["View\u{202E}", "Table\u{E0041}", "Dataset"] } },
        "viewProperties": { "value": {
            "viewLanguage": "SQL\u{200B}",
            "viewLogic": "SELECT 1\u{E0041}",
            "materialized": true
        } },
        "datasetProperties": { "value": { "customProperties": {
            "team\u{202E}": "finance",
            "owner": "team\u{200B}a",
            "tier": "gold",
            "note": "line one\nline two"
        } } },
    }));
    let facets = harvest(&entity, &ViewFacetPolicy::ALL, &Containers::default());
    assert_eq!(facets.subtypes(), ["Dataset"]);
    let view = facets.view().expect("the view's kind is still served");
    assert_eq!(view.language(), None);
    assert!(view.definition().is_none());
    assert!(view.materialized());
    let kept: BTreeMap<&str, &str> = facets
        .custom_properties()
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    assert_eq!(kept, BTreeMap::from([("tier", "gold"), ("note", "line one\nline two")]));
}

#[test]
fn a_container_urn_or_name_holding_a_hidden_character_is_not_served() {
    let leaf = "urn:li:container:schema_a";
    let clean = "urn:li:container:schema_b";
    let hidden_leaf = "urn:li:container:schema\u{202E}";
    let profile = |urn: &str, aspect: &str, value: &Value| json!({ "urn": urn, aspect: { "value": value } });
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([
            profile(
                leaf,
                "containerProperties",
                &json!({ "name": "sales\u{202E}", "description": "layer\u{E0041}" })
            ),
            profile(
                clean,
                "containerProperties",
                &json!({ "name": "Sales", "description": "The sales layer" })
            ),
        ])),
        Scripted::ok(&json!([
            profile(leaf, "container", &json!({ "container": "urn:li:container:up\u{200B}" })),
            profile(clean, "container", &json!({})),
        ])),
    ]);
    let reader = HttpAspectReader::new(
        Endpoint::parse(&server.endpoint()).expect("a loopback endpoint parses"),
        String::from("metric-property"),
        Secret::new("token"),
        ReadBounds::parse(5, 0x0001_0000).expect("read bounds parse"),
        None,
    );
    let mut containers = Containers::default();
    containers.resolve(&reader, Budget::opened(Duration::from_secs(5)), [leaf, clean]);
    let chain_of = |urn: &str| {
        let entity = dataset(&json!({ "container": { "value": { "container": urn } } }));
        harvest(&entity, &ViewFacetPolicy::ALL, &containers)
            .containers()
            .iter()
            .map(|container| {
                (
                    container.urn().to_owned(),
                    container.name().to_owned(),
                    container.description().map(str::to_owned),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        chain_of(leaf),
        [(leaf.to_owned(), leaf.to_owned(), None)],
        "a name or description holding one is withheld and a parent holding one is not followed"
    );
    assert_eq!(
        chain_of(clean),
        [(clean.to_owned(), String::from("Sales"), Some(String::from("The sales layer")))]
    );
    assert_eq!(
        container_urn(&dataset(&json!({ "container": { "value": { "container": hidden_leaf } } }))),
        None
    );
}
