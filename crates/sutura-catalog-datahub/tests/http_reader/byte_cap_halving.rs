//! Byte-cap halving-retry cells for `github.com/telekom/sutura#2143`: a page over
//! `max_response_bytes` is retried at half the requested count, down to a floor of one entity,
//! before `HttpReaderError::TooLarge` names that floor's page size and the cap.

use sutura_catalog_datahub::AspectReader as _;
use sutura_catalog_datahub::http::{DEFAULT_MAX_ENTITIES, Endpoint, HttpAspectReader, PageLimits, ReadBounds};
use sutura_catalog_datahub::test_support::{DEPLOYMENT_PROPERTY, FakeServer, Scripted};
use sutura_domain::identity::Secret;

/// This file's own copy of `http_reader.rs`'s `tests::reader`, for the same reason its other
/// submodules each hold one: causality's base reconstruction then reverts no line any other cell
/// relies on.
fn reader(server: &FakeServer, timeout_seconds: u64, cap: u64) -> HttpAspectReader {
    HttpAspectReader::new(
        Endpoint::parse(&server.endpoint()).expect("a loopback fake server's own endpoint is a usable one"),
        String::from(DEPLOYMENT_PROPERTY),
        Secret::new(String::from("pat-under-test")),
        ReadBounds::parse(timeout_seconds, cap).expect("a positive timeout and cap are usable bounds"),
        None,
    )
}

/// The page size this file's cells force, so a halving step is a single, exact retry.
fn two_per_page() -> PageLimits {
    PageLimits::parse(2, DEFAULT_MAX_ENTITIES).expect("a page size of two is usable")
}

/// One `dataset` page of bare datasets named `names`, `scroll_id` naming the next page. The two
/// cells this file kept name-collide with `http_reader.rs`'s own `datasets_of` (which this
/// submodule, by design, never imports - see `reader`'s doc comment), so this stays a one-arg,
/// no-scroll helper rather than growing to match it.
fn datasets_of(names: &[&str]) -> serde_json::Value {
    let entities: Vec<_> = names
        .iter()
        .map(|name| {
            serde_json::json!({
                "urn": format!("urn:li:dataset:(urn:li:dataPlatform:bigquery,{name},PROD)"),
                "schemaMetadata": { "value": { "fields": [{"fieldPath": "id"}] } },
            })
        })
        .collect();
    serde_json::json!({ "entities": entities, "scrollId": null })
}

/// **Halving the page size rescues a read whose full-size page would not fit.** The first request
/// (at the configured page size, 2) comes back oversized; the retry at the halved size (1) is small
/// enough to fit the cap and is read normally, rather than refused outright.
#[test]
fn a_page_too_large_at_the_configured_size_is_read_after_halving() {
    const CAP: u64 = 256;
    let oversized = Scripted::raw(
        200,
        vec![b'x'; usize::try_from(CAP + 1).expect("a small test constant fits in usize")],
    );
    let rescued = Scripted::ok(&datasets_of(&["d1"]));
    let empty_page = serde_json::json!({ "entities": [], "scrollId": null });
    let server = FakeServer::start(vec![oversized, rescued, Scripted::ok(&empty_page), Scripted::ok(&empty_page)]);
    let snapshot = reader(&server, 10, CAP)
        .with_page_limits(two_per_page())
        .read()
        .expect("the halved retry fits the cap");
    assert_eq!(
        server.finish().len(),
        4,
        "the oversized page at size 2 was retried once at size 1, then relationships and metrics read empty"
    );
    assert_eq!(snapshot.datasets().len(), 1, "the rescued page's one dataset was read");
}
