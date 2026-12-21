//! How many whole metrics a listing keeps is a function of the bytes each one costs, to the byte.

use sutura_domain::pinned::view::ScopedView;

use super::{CatalogBody, bundle_with_many_metrics};

/// The metrics kept of 400 uniform ones, each described at `description` bytes.
fn kept(description: usize) -> usize {
    let bundle = bundle_with_many_metrics(400, description);
    let view = ScopedView::everything(&bundle);
    let body = CatalogBody::of(&view, sutura_config::CatalogProse::Quoted, None, None, None);
    let json = serde_json::to_value(&body).expect("the catalog body serializes");
    json["metrics"].as_array().expect("metrics is a list").len()
}

/// 1348 is the last description size that keeps 85 metrics and 1349 the first that keeps 84: the
/// two sit either side of the budget's own edge, so a per-metric charge off by a byte moves one
/// of them.
#[test]
fn a_metric_is_charged_its_exact_serialised_bytes_in_the_http_listing() {
    assert_eq!(kept(1348), 85);
    assert_eq!(kept(1349), 84);
}
