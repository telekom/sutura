use sutura_domain::catalog::metadata_bundle;
use sutura_domain::model::ModelName;
use sutura_domain::pinned::view::ScopedView;

use super::super::CatalogBody;

fn discovery_json(prose: sutura_config::CatalogProse) -> serde_json::Value {
    let bundle = metadata_bundle().expect("the discovery fixture builds");
    let view = ScopedView::everything(&bundle);
    let model = ModelName::parse("orders").expect("a test model is a model");
    let body = CatalogBody::of(&view, prose, Some(&model), None, None);
    serde_json::to_value(&body).expect("the catalog body serializes")["discovery_model"].clone()
}

#[test]
fn quoted_prose_serves_the_view_definition_properties_and_container_descriptions() {
    let model = discovery_json(sutura_config::CatalogProse::Quoted);
    assert_eq!(model["subtypes"], serde_json::json!(["View"]));
    assert_eq!(model["view"]["language"], "SQL");
    assert_eq!(model["view"]["definition"]["text"], "select 1");
    assert_eq!(model["custom_properties"]["team"], "orders");
    assert_eq!(model["containers"][0]["name"], "marts");
    assert_eq!(model["containers"][0]["description"], "The mart schema.");
}

#[test]
fn omitted_prose_keeps_the_kind_and_the_place_but_serves_no_text() {
    let model = discovery_json(sutura_config::CatalogProse::Omitted);
    assert_eq!(model["subtypes"], serde_json::json!(["View"]));
    assert_eq!(model["view"], serde_json::json!({"language":"SQL","materialized":false}));
    assert!(model.get("custom_properties").is_none(), "{model}");
    assert_eq!(model["containers"][0]["name"], "urn:li:container:marts", "{model}");
    assert!(model["containers"][0].get("description").is_none(), "{model}");
}
