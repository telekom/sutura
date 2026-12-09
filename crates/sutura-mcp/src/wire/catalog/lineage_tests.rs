#![cfg(test)]

use sutura_app::prompt::CatalogProse;
use sutura_domain::catalog::{GrantedAudiences, lineage_bundle};
use sutura_domain::pinned::view::ScopedView;

use super::CatalogContent;

fn orders(view: &ScopedView<'_>) -> (serde_json::Value, String) {
    let content = CatalogContent::of_with_physical_schema(view, CatalogProse::Omitted, None, true, None, None, None);
    let json = serde_json::to_value(&content).expect("the catalog serializes");
    let model = json["models"]
        .as_array()
        .and_then(|models| models.iter().find(|model| model["name"] == "orders"))
        .expect("orders is listed")
        .clone();
    (model, content.as_text())
}

#[test]
fn a_listed_model_carries_its_lineage_and_siblings_without_naming_a_withheld_model() {
    let bundle = lineage_bundle().expect("the lineage fixture builds");
    let (model, text) = orders(&ScopedView::granted_by(&bundle, GrantedAudiences::none()));
    assert_eq!(
        model["lineage"]["upstreams"],
        serde_json::json!([
            {"model": "raw_orders", "kind": "copy"},
            {"model": "outside_scope", "kind": "transformed"},
        ])
    );
    assert_eq!(
        model["lineage"]["columns"],
        serde_json::json!([{
            "downstreams": ["id"],
            "upstreams": [{"model": "raw_orders", "column": "id"}],
            "confidence": 0.5,
        }])
    );
    assert_eq!(
        model["siblings"],
        serde_json::json!({"primary": true, "members": [{"model": "raw_orders", "platform": "bigquery"}]})
    );
    assert!(text.contains("upstream raw_orders (copy)"), "{text}");
    assert!(text.contains("upstream outside_scope (transformed)"), "{text}");
    assert!(
        text.contains("column lineage \"id\" <- raw_orders.\"id\" (confidence 0.5)"),
        "{text}"
    );
    assert!(text.contains("siblings (primary): raw_orders (bigquery)"), "{text}");
    assert!(
        !text.contains("finance_ledger") && !model.to_string().contains("finance_ledger"),
        "{text}"
    );
}

#[test]
fn the_whole_bundle_view_names_every_upstream_and_sibling() {
    let bundle = lineage_bundle().expect("the lineage fixture builds");
    let (model, text) = orders(&ScopedView::everything(&bundle));
    assert_eq!(model["lineage"]["upstreams"].as_array().map(Vec::len), Some(3));
    assert_eq!(model["siblings"]["members"].as_array().map(Vec::len), Some(2));
    assert!(text.contains("upstream finance_ledger (view)"), "{text}");
}
