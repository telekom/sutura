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
    let text = quoted.as_text();
    assert!(
        text.contains("view definition (untrusted catalog prose):\n> select 1"),
        "{text}"
    );
    assert!(
        text.contains("containers, outermost first (untrusted catalog prose):\n> marts"),
        "{text}"
    );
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
    let text = omitted.as_text();
    assert!(!text.contains("view definition"), "{text}");
    assert!(!text.contains("> marts"), "{text}");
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
