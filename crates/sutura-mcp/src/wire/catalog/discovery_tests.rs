#![cfg(test)]

use sutura_app::prompt::CatalogProse;
use sutura_domain::catalog::metadata_bundle;
use sutura_domain::pinned::view::ScopedView;

use super::CatalogContent;

#[test]
fn discovery_model_listing_keeps_raw_dataset_nested_paths_descriptions_and_tags() {
    let bundle = metadata_bundle().expect("the discovery fixture builds");
    let view = ScopedView::everything(&bundle);
    let content = CatalogContent::of_with_physical_schema(&view, CatalogProse::Quoted, None, true, None, None, None);
    let json = serde_json::to_value(&content).expect("the catalog serializes");
    assert_eq!(json["models"][0]["table"], "analytics.marts.orders");
    assert_eq!(json["models"][0]["tags"][0], "commerce");
    assert_eq!(json["models"][0]["description"], "Discovered orders.");
    assert_eq!(json["models"][0]["columns"][0]["name"], "customer.id");
    assert_eq!(json["models"][0]["columns"][0]["description"], "Customer identifier.");
    assert_eq!(json["models"][0]["columns"][0]["tags"][0], "key");
    assert_eq!(json["models"][0]["columns"][1]["name"], "customer.address.city");
    assert_eq!(json["models"][0]["columns"][1]["description"], "Customer city.");
    assert_eq!(json["models"][0]["columns"][1]["tags"][0], "location");
    assert_eq!(json["models"][0]["columns"][0]["primary_key"], true);
    assert_eq!(json["models"][0]["columns"][0]["nullable"], false);
    assert_eq!(json["models"][0]["domains"][0], "Finance");
    assert_eq!(
        json["models"][0]["active_incidents"][0],
        serde_json::json!({"kind": "freshness", "count": 2})
    );
    let text = content.as_text();
    assert!(text.contains("primary key not null"), "{text}");
    assert!(text.contains("active incidents: 2 freshness"), "{text}");
    assert!(text.contains("table \"analytics.marts.orders\""), "{text}");
    assert!(text.contains("customer.address.city"), "{text}");
    assert!(text.contains("> key"), "{text}");
}
