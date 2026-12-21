//! `describe_catalog` names the column a labelled metric or dimension answers under, on both halves
//! of its result, and leaves every other entry's text and JSON exactly as it was.

use sutura_app::prompt::CatalogProse;
use sutura_domain::catalog::answer_label_bundle;
use sutura_domain::pinned::view::ScopedView;

use crate::wire::CatalogContent;

#[test]
fn a_labelled_entry_names_its_answer_column_and_an_unlabelled_one_is_unchanged() {
    let pinned = answer_label_bundle().expect("the fixture bundle loads");
    let content = CatalogContent::of(&ScopedView::everything(&pinned), CatalogProse::Quoted, None);

    let text = content.as_text();
    assert!(
        text.contains("\nperiod\n  model: subscriptions\n  answered as period_value\n  grains: month\n"),
        "{text}"
    );
    assert!(
        text.contains("\n  dimension period (groupable, any value, answered as period_kind)"),
        "{text}"
    );
    assert!(
        text.contains("\nrevenue\n  model: subscriptions\n  grains: month\n  dimension region (groupable, any value)\n"),
        "{text}"
    );
    assert_eq!(text.matches("answered as").count(), 2, "{text}");

    let json = serde_json::to_value(&content).expect("the catalog serializes");
    let entry = |name: &str| {
        json["metrics"]
            .as_array()
            .expect("metrics is a list")
            .iter()
            .find(|metric| metric["name"] == name)
            .unwrap_or_else(|| panic!("{name} is listed: {json}"))
    };
    let period = entry("period");
    assert_eq!(period["answer_label"], "period_value", "{json}");
    assert_eq!(period["dimensions"][0]["answer_label"], "period_kind", "{json}");
    assert!(period["dimensions"][1].get("answer_label").is_none(), "{json}");
    assert!(entry("revenue").get("answer_label").is_none(), "{json}");
    assert!(entry("revenue")["dimensions"][0].get("answer_label").is_none(), "{json}");
}
