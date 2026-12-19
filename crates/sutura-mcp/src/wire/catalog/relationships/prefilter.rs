//! A listing narrowed by `model` or `model_prefix` carries what narrowing the whole listing would.

use serde_json::Value;
use sutura_app::prompt::CatalogProse;
use sutura_domain::pinned::view::ScopedView;

use super::{CatalogContent, bundle};

fn models(model: Option<&str>, model_prefix: Option<&str>) -> Vec<Value> {
    let bundle = bundle();
    let view = ScopedView::everything(&bundle);
    let model = model.map(|name| sutura_domain::model::ModelName::parse(name).expect("a fixture model name"));
    let content =
        CatalogContent::of_with_physical_schema(&view, CatalogProse::Omitted, None, true, model.as_ref(), None, model_prefix);
    let json = serde_json::to_value(content).expect("the catalog serializes");
    json["models"].as_array().expect("models are listed").clone()
}

fn narrowed_afterwards(keep: impl Fn(&str) -> bool) -> Vec<Value> {
    models(None, None)
        .into_iter()
        .filter(|model| model["name"].as_str().is_some_and(&keep))
        .collect()
}

#[test]
fn a_narrowed_listing_equals_the_whole_listing_narrowed_afterwards() {
    let everything = models(None, None);
    assert_eq!(everything.len(), 4, "the fixture has four models");
    for name in ["events", "apps", "hidden_origin", "missing"] {
        assert_eq!(
            models(Some(name), None),
            narrowed_afterwards(|model| model == name),
            "model {name}"
        );
    }
    for prefix in ["e", "h", "hidden_", "a", "z"] {
        assert_eq!(
            models(None, Some(prefix)),
            narrowed_afterwards(|model| model.starts_with(prefix)),
            "prefix {prefix}"
        );
    }
    let events = models(Some("events"), None);
    let listed = events.first().expect("events is listed")["relationships"]
        .as_array()
        .expect("relationships are listed")
        .len();
    assert_eq!(listed, 2, "{events:?}");
}
