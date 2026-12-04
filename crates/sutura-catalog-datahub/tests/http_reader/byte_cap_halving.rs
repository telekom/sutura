//! Byte-cap halving-retry cells for `github.com/telekom/sutura#2143`: a page over
//! `max_response_bytes` is retried at half the requested count, down to a floor of one entity,
//! before `HttpReaderError::TooLarge` names that floor's page size and the cap.

use sutura_catalog_datahub::http::{DEFAULT_MAX_ENTITIES, Endpoint, HttpAspectReader, HttpReaderError, PageLimits, ReadBounds};
use sutura_catalog_datahub::test_support::{DEPLOYMENT_PROPERTY, FakeServer, Scripted};
use sutura_catalog_datahub::{AspectReader as _, DataHubError};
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

fn http_cause(error: &DataHubError) -> &HttpReaderError {
    let DataHubError::Read { cause } = error else {
        panic!("a reader failure reaches DataHubCatalog as DataHubError::Read: {error}");
    };
    cause
        .downcast_ref::<HttpReaderError>()
        .unwrap_or_else(|| panic!("the boxed cause is this reader's own error type: {cause}"))
}

/// The page size this file's cells force, so a halving step is a single, exact retry.
fn two_per_page() -> PageLimits {
    PageLimits::parse(2, DEFAULT_MAX_ENTITIES).expect("a page size of two is usable")
}

/// One `dataset` page of bare datasets named `names`, `scroll_id` naming the next page.
fn datasets_of(names: &[&str], scroll_id: Option<&str>) -> serde_json::Value {
    let entities: Vec<_> = names
        .iter()
        .map(|name| {
            serde_json::json!({
                "urn": format!("urn:li:dataset:(urn:li:dataPlatform:bigquery,{name},PROD)"),
                "schemaMetadata": { "value": { "fields": [{"fieldPath": "id"}] } },
            })
        })
        .collect();
    serde_json::json!({ "entities": entities, "scrollId": scroll_id })
}

/// **A response over the declared cap is refused, not decoded, once halving the page size down to
/// one entity still does not fit.**
///
/// Every scripted body is the same fixed oversized blob regardless of the `count` the retry asks
/// for, so this also proves the halving loop actually retries down to the floor rather than giving
/// up on the first oversized page: with `two_per_page()` (page size 2) the loop asks for `count=2`
/// then `count=1` before refusing, which is exactly the two scripted responses the server holds -
/// a floor reached with either more or fewer requests than that would leave the server's script
/// exhausted or unconsumed and the test red.
///
/// RED/GREEN mutation: delete the `if text.len() as u64 > cap { return Err(TooLarge ..) }` check in
/// `HttpAspectReader::fetch` - the oversized body (still within `ureq`'s own generous backstop
/// limit) would then reach `serde_json::from_str` and this assertion goes red.
#[test]
fn a_response_over_the_cap_is_refused_at_the_halved_floor() {
    const CAP: u64 = 16;
    // One byte past the declared cap - not JSON, and deliberately so: the length check in
    // `HttpAspectReader::fetch` runs BEFORE the JSON decode, so this proves the refusal fires on
    // size alone.
    let oversized = || {
        Scripted::raw(
            200,
            vec![b'x'; usize::try_from(CAP + 1).expect("a small test constant fits in usize")],
        )
    };
    let server = FakeServer::start(vec![oversized(), oversized()]);
    let error = reader(&server, 10, CAP)
        .with_page_limits(two_per_page())
        .read()
        .expect_err("an oversized page is refused even at the halved floor");
    assert_eq!(server.finish().len(), 2, "the loop halved once before refusing at the floor");
    assert!(
        matches!(
            http_cause(&error),
            HttpReaderError::TooLarge {
                entity: "dataset",
                cap: CAP,
                page_size: 1
            }
        ),
        "expected TooLarge{{entity: \"dataset\", cap: {CAP}, page_size: 1}}, got: {}",
        http_cause(&error)
    );
}

/// **A page after the first is held to the byte cap as the first is, and is halved the same way.**
///
/// The first page fits the declared cap; the second and third (the halved retry) are one byte over
/// it and are not JSON, deliberately: the length check runs before the decode, so the refusal fires
/// on size alone.
///
/// RED/GREEN mutation: in `HttpAspectReader::fetch`, check the length only for a request that
/// carries no scroll id - the second page would reach the JSON decode and be refused as
/// `NotADocument`, and this assertion goes red.
#[test]
fn a_page_after_the_first_over_the_cap_is_refused_at_the_halved_floor() {
    const CAP: u64 = 512;
    let oversized = || {
        Scripted::raw(
            200,
            vec![b'x'; usize::try_from(CAP + 1).expect("a small test constant fits in usize")],
        )
    };
    let server = FakeServer::start(vec![
        Scripted::ok(&datasets_of(&["d1", "d2"], Some("s-1"))),
        oversized(),
        oversized(),
    ]);
    let error = reader(&server, 10, CAP)
        .with_page_limits(two_per_page())
        .read()
        .expect_err("an oversized second page is refused even at the halved floor");
    assert!(
        matches!(
            http_cause(&error),
            HttpReaderError::TooLarge {
                entity: "dataset",
                cap: CAP,
                page_size: 1
            }
        ),
        "expected TooLarge{{entity: \"dataset\", cap: {CAP}, page_size: 1}}, got: {}",
        http_cause(&error)
    );
    assert_eq!(
        server.finish().len(),
        3,
        "the first page fit the cap, and the second was retried once (count 2 then 1) before refusing"
    );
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
    let rescued = Scripted::ok(&datasets_of(&["d1"], None));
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
