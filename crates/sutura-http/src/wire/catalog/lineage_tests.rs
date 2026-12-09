#![cfg(test)]

use sutura_domain::catalog::{GrantedAudiences, lineage_bundle};
use sutura_domain::model::ModelName;
use sutura_domain::pinned::view::ScopedView;

use super::CatalogBody;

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
    assert!(!served.to_string().contains("finance_ledger"), "{served}");
}

#[test]
fn the_whole_bundle_view_names_every_upstream_and_sibling() {
    let bundle = lineage_bundle().expect("the lineage fixture builds");
    let served = discovery_model(&ScopedView::everything(&bundle));
    assert_eq!(served["lineage"]["upstreams"].as_array().map(Vec::len), Some(3));
    assert_eq!(served["siblings"]["members"].as_array().map(Vec::len), Some(2));
}
