//! How many whole metrics a listing keeps is a function of the bytes each one costs, to the byte.

use sutura_app::prompt::CatalogProse;
use sutura_domain::pinned::view::ScopedView;

use super::CatalogContent;

/// The metrics kept of 200 uniform ones, each described at `description` bytes.
fn kept(description: usize) -> usize {
    let bundle = crate::testing::bundle_with_many_metrics(200, description);
    let view = ScopedView::everything(&bundle);
    let json = serde_json::to_value(CatalogContent::of(&view, CatalogProse::Quoted, None)).expect("the catalog serializes");
    json["metrics"].as_array().expect("metrics is a list").len()
}

/// 1343 is the last description size that keeps 41 metrics and 1344 the first that keeps 40: the
/// two sit either side of the budget's own edge, so a per-metric charge off by a couple of bytes
/// moves one of them.
#[test]
fn a_metric_is_charged_its_exact_serialised_and_rendered_bytes() {
    assert_eq!(kept(1343), 41);
    assert_eq!(kept(1344), 40);
}
