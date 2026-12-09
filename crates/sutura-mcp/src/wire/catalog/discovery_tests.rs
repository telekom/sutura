#![cfg(test)]

use sutura_app::prompt::CatalogProse;
use sutura_domain::catalog::{GrantedAudiences, lineage_bundle, metadata_bundle};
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
    let text = content.as_text();
    assert!(text.contains("table \"analytics.marts.orders\""), "{text}");
    assert!(text.contains("customer.address.city"), "{text}");
    assert!(text.contains("> key"), "{text}");
}

#[test]
fn facets_are_listed_and_rendered_as_untrusted_prose_when_prose_is_quoted() {
    let bundle = metadata_bundle().expect("the discovery fixture builds");
    let view = ScopedView::everything(&bundle);
    let quoted = CatalogContent::of_with_physical_schema(&view, CatalogProse::Quoted, None, true, None, None, None);
    let json = serde_json::to_value(&quoted).expect("the catalog serializes");
    assert_eq!(json["models"][0]["subtypes"][0], "View");
    assert_eq!(json["models"][0]["view"]["definition"]["text"], "select 1");
    assert_eq!(json["models"][0]["containers"][0]["name"], "marts");
    assert_eq!(json["models"][0]["domains"][0], "Finance");
    assert_eq!(
        json["models"][0]["active_incidents"][0],
        serde_json::json!({"kind": "freshness", "count": 2})
    );
    assert_eq!(json["models"][0]["columns"][0]["primary_key"], true);
    assert_eq!(json["models"][0]["columns"][0]["nullable"], false);
    let text = quoted.as_text();
    assert!(
        text.contains("view definition (untrusted catalog prose):\n> select 1"),
        "{text}"
    );
    assert!(
        text.contains("containers, outermost first (untrusted catalog prose):\n> marts"),
        "{text}"
    );
    assert!(text.contains("domains (untrusted catalog prose):\n> Finance"), "{text}");
    assert!(text.contains("active incidents: 2 freshness"), "{text}");
    assert!(text.contains("column \"customer.id\" primary key not null"), "{text}");
}

#[test]
fn facets_keep_the_kind_but_carry_no_text_when_prose_is_omitted() {
    let bundle = metadata_bundle().expect("the discovery fixture builds");
    let view = ScopedView::everything(&bundle);
    let omitted = CatalogContent::of_with_physical_schema(&view, CatalogProse::Omitted, None, true, None, None, None);
    let json = serde_json::to_value(&omitted).expect("the catalog serializes");
    assert_eq!(json["models"][0]["subtypes"][0], "View");
    assert!(json["models"][0]["view"].get("definition").is_none(), "{json}");
    assert!(json["models"][0].get("custom_properties").is_none(), "{json}");
    assert_eq!(json["models"][0]["containers"][0]["name"], "urn:li:container:marts", "{json}");
    assert!(json["models"][0].get("domains").is_none(), "{json}");
    assert_eq!(json["models"][0]["active_incidents"][0]["count"], 2, "{json}");
    assert_eq!(json["models"][0]["columns"][0]["primary_key"], true, "{json}");
    assert_eq!(json["models"][0]["columns"][0]["nullable"], false, "{json}");
    let text = omitted.as_text();
    assert!(!text.contains("view definition"), "{text}");
    assert!(!text.contains("> marts"), "{text}");
    assert!(!text.contains("Finance"), "{text}");
    assert!(text.contains("active incidents: 2 freshness"), "{text}");
    assert!(text.contains("column \"customer.id\" primary key not null"), "{text}");
}

#[test]
fn discovery_model_serves_structured_properties_only_where_prose_is_quoted() {
    let bundle = metadata_bundle().expect("the discovery fixture builds");
    let view = ScopedView::everything(&bundle);
    let quoted = CatalogContent::of_with_physical_schema(&view, CatalogProse::Quoted, None, true, None, None, None);
    let json = serde_json::to_value(&quoted).expect("the catalog serializes");
    assert_eq!(
        json["models"][0]["structured_properties"],
        serde_json::json!([{ "name": "Contract status", "values": ["ACTIVE"] }])
    );
    let text = quoted.as_text();
    assert!(text.contains("> Contract status:\n> ACTIVE"), "{text}");

    let omitted = CatalogContent::of_with_physical_schema(&view, CatalogProse::Omitted, None, true, None, None, None);
    let json = serde_json::to_value(&omitted).expect("the catalog serializes");
    assert!(json["models"][0].get("structured_properties").is_none(), "{json}");
    assert!(!omitted.as_text().contains("structured property"));
}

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
    assert_eq!(
        model["foreign_keys"],
        serde_json::json!([{"columns": ["id"], "references": "raw_orders", "referenced_columns": ["id"]}])
    );
    assert!(text.contains("foreign key ([\"id\"]) -> raw_orders ([\"id\"])"), "{text}");
    assert!(
        !text.contains("finance_ledger") && !model.to_string().contains("finance_ledger"),
        "{text}"
    );
}

#[test]
fn the_whole_bundle_view_names_every_upstream_sibling_and_key() {
    let bundle = lineage_bundle().expect("the lineage fixture builds");
    let (model, text) = orders(&ScopedView::everything(&bundle));
    assert_eq!(model["lineage"]["upstreams"].as_array().map(Vec::len), Some(3));
    assert_eq!(model["siblings"]["members"].as_array().map(Vec::len), Some(2));
    assert_eq!(model["foreign_keys"].as_array().map(Vec::len), Some(2));
    assert!(text.contains("upstream finance_ledger (view)"), "{text}");
}
