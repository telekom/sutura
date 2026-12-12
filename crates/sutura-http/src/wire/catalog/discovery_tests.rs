#![cfg(test)]

use sutura_app::catalog_budget::MAX_CATALOG_LISTING_BYTES;
use sutura_domain::catalog::{GrantedAudiences, lineage_bundle, metadata_bundle};
use sutura_domain::model::ModelName;
use sutura_domain::pinned::view::ScopedView;

use super::CatalogBody;

#[test]
fn discovery_model_lookup_returns_raw_dataset_nested_paths_descriptions_and_tags_under_the_bound() {
    let bundle = metadata_bundle().expect("the discovery fixture builds");
    let view = ScopedView::everything(&bundle);
    let model = ModelName::parse("orders").expect("a test model is a model");
    let body = CatalogBody::of(&view, sutura_config::CatalogProse::Quoted, Some(&model), None, None);
    let json = serde_json::to_value(&body).expect("the catalog body serializes");
    assert_eq!(json["discovery_model"]["dataset"], "analytics.marts.orders");
    assert_eq!(json["discovery_model"]["tags"][0], "commerce");
    assert_eq!(json["discovery_model"]["description"], "Discovered orders.");
    assert_eq!(json["discovery_model"]["columns"][0]["name"], "customer.id");
    assert_eq!(json["discovery_model"]["columns"][0]["description"], "Customer identifier.");
    assert_eq!(json["discovery_model"]["columns"][0]["tags"][0], "key");
    assert_eq!(json["discovery_model"]["columns"][1]["name"], "customer.address.city");
    assert_eq!(json["discovery_model"]["columns"][1]["description"], "Customer city.");
    assert_eq!(json["discovery_model"]["columns"][1]["tags"][0], "location");
    assert_eq!(json["discovery_model"]["columns"][0]["primary_key"], true);
    assert_eq!(json["discovery_model"]["columns"][0]["nullable"], false);
    assert!(json["discovery_model"]["columns"][1].get("primary_key").is_none(), "{json}");
    assert_eq!(json["discovery_model"]["domains"][0], "Finance");
    assert_eq!(
        json["discovery_model"]["active_incidents"][0],
        serde_json::json!({"kind": "freshness", "count": 2})
    );
    assert!(json.get("discovery_model_omitted").is_none(), "{json}");
    let bytes = serde_json::to_vec(&body).expect("the catalog body serializes").len();
    assert!(bytes <= MAX_CATALOG_LISTING_BYTES, "response used {bytes} bytes");

    let omitted = CatalogBody::of(&view, sutura_config::CatalogProse::Omitted, Some(&model), None, None);
    let omitted = serde_json::to_value(omitted).expect("the catalog body serializes");
    assert!(omitted["discovery_model"].get("description").is_none(), "{omitted}");
    assert!(
        omitted["discovery_model"]["columns"][0].get("description").is_none(),
        "{omitted}"
    );
    assert_eq!(omitted["discovery_model"]["columns"][0]["tags"][0], "key");
    assert!(omitted["discovery_model"].get("domains").is_none(), "{omitted}");
    assert_eq!(omitted["discovery_model"]["active_incidents"][0]["count"], 2);
}

#[test]
fn discovery_model_lookup_serves_structured_properties_only_where_prose_is_quoted() {
    let bundle = metadata_bundle().expect("the discovery fixture builds");
    let view = ScopedView::everything(&bundle);
    let model = ModelName::parse("orders").expect("a test model is a model");
    let quoted = CatalogBody::of(&view, sutura_config::CatalogProse::Quoted, Some(&model), None, None);
    let json = serde_json::to_value(&quoted).expect("the catalog body serializes");
    assert_eq!(
        json["discovery_model"]["structured_properties"],
        serde_json::json!([{ "name": "Contract status", "values": ["ACTIVE"] }])
    );
    let omitted = CatalogBody::of(&view, sutura_config::CatalogProse::Omitted, Some(&model), None, None);
    let json = serde_json::to_value(&omitted).expect("the catalog body serializes");
    assert!(json["discovery_model"].get("structured_properties").is_none(), "{json}");
}

fn discovery_model(view: &ScopedView<'_>) -> serde_json::Value {
    let model = ModelName::parse("orders").expect("a test model is a model");
    let body = CatalogBody::of(view, sutura_config::CatalogProse::Omitted, Some(&model), None, None);
    serde_json::to_value(body).expect("the catalog body serializes")["discovery_model"].clone()
}

#[test]
fn a_model_lookup_carries_lineage_and_siblings_without_naming_a_withheld_model() {
    let bundle = lineage_bundle().expect("the lineage fixture builds");
    let served = discovery_model(&ScopedView::granted_by(&bundle, GrantedAudiences::none()));
    assert_eq!(
        served["lineage"]["upstreams"],
        serde_json::json!([
            {"model": "raw_orders", "kind": "copy"},
            {"model": "outside_scope", "kind": "transformed"},
        ])
    );
    assert_eq!(served["lineage"]["columns"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        served["siblings"],
        serde_json::json!({"primary": true, "members": [{"model": "raw_orders", "platform": "bigquery"}]})
    );
    assert_eq!(
        served["foreign_keys"],
        serde_json::json!([{"columns": ["id"], "references": "raw_orders", "referenced_columns": ["id"]}])
    );
    assert!(!served.to_string().contains("finance_ledger"), "{served}");
}

#[test]
fn the_whole_bundle_view_names_every_upstream_sibling_and_key() {
    let bundle = lineage_bundle().expect("the lineage fixture builds");
    let served = discovery_model(&ScopedView::everything(&bundle));
    assert_eq!(served["lineage"]["upstreams"].as_array().map(Vec::len), Some(3));
    assert_eq!(served["siblings"]["members"].as_array().map(Vec::len), Some(2));
    assert_eq!(served["foreign_keys"].as_array().map(Vec::len), Some(2));
}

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
