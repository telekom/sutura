//! Byte-cap halving-retry cells for `github.com/telekom/sutura#2143`: a page over
//! `max_response_bytes` is retried at half the requested count, down to a floor of one entity,
//! before `HttpReaderError::TooLarge` names that floor's page size and the cap.

use sutura_catalog_datahub::AspectReader as _;
use sutura_catalog_datahub::DataHubError;
use sutura_catalog_datahub::http::{DEFAULT_MAX_ENTITIES, Endpoint, HttpAspectReader, HttpReaderError, PageLimits, ReadBounds};
use sutura_catalog_datahub::test_support::{DEPLOYMENT_PROPERTY, FakeServer, Scripted};
use sutura_domain::identity::Secret;

/// This file's own copy of `http_reader.rs`'s `tests::http_cause`, for the same reason `reader`
/// above is duplicated rather than imported - see its doc comment.
fn http_cause(error: &DataHubError) -> &HttpReaderError {
    let DataHubError::Read { cause } = error else {
        panic!("a reader failure reaches DataHubCatalog as DataHubError::Read: {error}");
    };
    cause
        .downcast_ref::<HttpReaderError>()
        .unwrap_or_else(|| panic!("the boxed cause is this reader's own error type: {cause}"))
}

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

/// **The halved page size STICKS for the rest of the scroll** - `github.com/telekom/sutura#2143`.
/// Page 1 (configured size 2) is oversized and halves to 1; page 2 is requested at size 1 directly,
/// with no second oversized round trip, rather than restarting at the full configured size.
#[test]
fn a_halved_page_size_carries_into_the_next_page_of_the_same_scroll() {
    const CAP: u64 = 256;
    let oversized = Scripted::raw(
        200,
        vec![b'x'; usize::try_from(CAP + 1).expect("a small test constant fits in usize")],
    );
    let page_one = Scripted::ok(&serde_json::json!({
        "entities": datasets_of(&["d1"])["entities"],
        "scrollId": "page-2",
    }));
    let page_two = Scripted::ok(&datasets_of(&["d2"]));
    let empty_page = serde_json::json!({ "entities": [], "scrollId": null });
    let server = FakeServer::start(vec![
        oversized,
        page_one,
        page_two,
        Scripted::ok(&empty_page),
        Scripted::ok(&empty_page),
    ]);
    let snapshot = reader(&server, 10, CAP)
        .with_page_limits(two_per_page())
        .read()
        .expect("the halved retry fits the cap on every page of the scroll");
    let requests = server.finish();
    assert_eq!(
        requests.len(),
        5,
        "page 1 at count=2 (oversized), its retry at count=1, page 2 at count=1, then relationships and metrics read empty"
    );
    assert!(
        requests[1].request_line().contains("count=1&") || requests[1].request_line().contains("count=1 "),
        "page 1's halved retry asked for count=1 exactly, got: {}",
        requests[1].request_line()
    );
    assert!(
        requests[2].request_line().contains("count=1&") || requests[2].request_line().contains("count=1 "),
        "page 2 started at the carried-over halved count=1 exactly, got: {}",
        requests[2].request_line()
    );
    assert_eq!(snapshot.datasets().len(), 2, "both pages' one dataset each was read");
}

/// **The halving floor and its refusal are not tied to the default `max_response_bytes`** - a
/// deployment-declared cap, far below the shipped default, halves and refuses exactly the same way.
#[test]
fn halving_works_for_a_declared_cap_other_than_the_default() {
    const CAP: u64 = 64;
    let oversized = || Scripted::raw(200, vec![b'x'; usize::try_from(CAP + 1).expect("CAP + 1 fits usize")]);
    let server = FakeServer::start(vec![oversized(), oversized()]);
    let error = reader(&server, 10, CAP)
        .with_page_limits(two_per_page())
        .read()
        .expect_err("an oversized page is refused even at the halved floor, for a non-default cap");
    assert_eq!(server.finish().len(), 2, "the loop halved once before refusing at the floor");
    assert!(
        matches!(http_cause(&error), HttpReaderError::TooLarge { entity: "dataset", .. }),
        "expected a dataset TooLarge refusal, got: {}",
        http_cause(&error)
    );
    let text = format!("{}", http_cause(&error));
    assert!(text.contains(&format!("{CAP}-byte max_response_bytes")), "got: {text}");
    assert!(text.contains("page size of 1"), "got: {text}");
    assert!(
        text.contains("deadline_seconds"),
        "the refusal must name deadline_seconds literally, got: {text}"
    );
}
