//! What bounds a read: the shared byte and time budgets, the origin, and the identifiers it accepts.

use std::time::Duration;

use super::*;

pub(super) fn reader_over(server: &FakeServer, seconds: u64, bytes: u64) -> Reader {
    let bounds = ReadBounds::parse(seconds, bytes).expect("positive bounds");
    Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        sutura_http_client::fixed(bounds, None),
        TokenSource::fixed(Secret::new("fixture-token")).expect("a bearer value"),
        bounds,
    )
}

fn product(id: &str) -> serde_json::Value {
    json!({"id": id, "kind": "DataProduct", "apiVersion": "v1.0.0"})
}

#[test]
fn the_byte_budget_is_combined_across_bodies() {
    let padded = |id: &str| {
        let mut document = product(id);
        document["description"] = json!("x".repeat(100));
        document
    };
    let answers = || {
        vec![
            Scripted::ok(&json!([{"id": "a"}, {"id": "b"}])),
            Scripted::ok(&json!([])),
            Scripted::ok(&padded("a")),
            Scripted::ok(&padded("b")),
        ]
    };
    let each = serde_json::to_vec(&padded("a")).expect("a document").len() as u64;
    let roomy = FakeServer::start(answers());
    reader_over(&roomy, 5, 4 * each)
        .snapshot()
        .expect("the same bodies fit a budget that holds them together");
    drop(roomy.finish());
    let tight = FakeServer::start(answers());
    let refused = reader_over(&tight, 5, each + 100).snapshot().err();
    assert!(
        matches!(refused, Some(ReadError::Bytes)),
        "each body fits the budget alone, not all of them together: {refused:?}"
    );
}

#[test]
fn a_slow_mint_spends_the_reads_deadline() {
    let identity = FakeServer::start(vec![Scripted::delayed(
        &json!({"access_token": "minted-token", "token_type": "Bearer", "expires_in": 3600}),
        Duration::from_millis(500),
    )]);
    let api = FakeServer::start(vec![Scripted::delayed(&json!([]), Duration::from_millis(700))]);
    let bounds = ReadBounds::parse(1, 0x0001_0000).expect("positive bounds");
    let grant = ClientCredentials::at(
        TokenEndpoint::parse(&format!("{}/oauth2/token", identity.endpoint())).expect("loopback endpoint"),
        ExchangeClient::new("agent", Secret::new("client-secret")).expect("a client id"),
        Scopes::default(),
        ClientAuth::Basic,
        sutura_http_client::fixed(bounds, None),
    );
    let reader = Reader::new(
        Endpoint::parse(&api.endpoint()).expect("loopback endpoint"),
        sutura_http_client::fixed(bounds, None),
        TokenSource::ClientCredentials(grant),
        bounds,
    );
    let refused = reader.snapshot().err();
    assert!(
        matches!(refused, Some(ReadError::Deadline)),
        "each wait fits one second, not both: {refused:?}"
    );
}

#[test]
fn a_redirect_is_not_followed_and_the_bearer_stays_on_origin() {
    let elsewhere = FakeServer::start(Vec::new());
    let api = FakeServer::start(vec![
        Scripted::status(302, "").with_header("Location", &format!("{}/api/dataproducts?p=0", elsewhere.endpoint())),
    ]);
    let refused = reader_over(&api, 5, 0x0001_0000).snapshot().err();
    assert!(
        matches!(refused, Some(ReadError::Request | ReadError::Status(302))),
        "a redirect is no answer: {refused:?}"
    );
    assert_eq!(api.finish().len(), 1);
    assert!(
        elsewhere.finish().is_empty(),
        "the redirect target was dialled, with or without the bearer"
    );
}

#[test]
fn a_repeated_product_id_is_refused() {
    let server = FakeServer::start(vec![Scripted::ok(&json!([{"id": "p"}, {"id": "p"}]))]);
    let refused = reader_over(&server, 5, 0x0001_0000).snapshot().err();
    assert!(matches!(refused, Some(ReadError::RepeatedProduct)), "{refused:?}");
    assert_eq!(server.finish().len(), 1);
}

#[test]
fn an_empty_page_advertising_next_is_refused() {
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([])).with_header("Link", r#"</api/dataproducts?p=1>; rel="next""#),
    ]);
    let refused = reader_over(&server, 5, 0x0001_0000).snapshot().err();
    assert!(
        matches!(refused, Some(ReadError::Document("product pagination"))),
        "{refused:?}"
    );
    assert_eq!(server.finish().len(), 1);
}

#[test]
fn a_detail_whose_id_differs_from_the_index_is_skipped() {
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "listed"}, {"id": "fine"}])),
        Scripted::ok(&json!([])),
        Scripted::ok(&product("fine")),
        Scripted::ok(&product("served")),
    ]);
    let snapshot = reader_over(&server, 5, 0x0001_0000)
        .snapshot()
        .expect("a mis-identified product does not refuse the read");
    assert_eq!(snapshot.products().len(), 1);
    assert_eq!(snapshot.skipped().counts().get("product_id_mismatch"), Some(&1));
    assert_eq!(server.finish().len(), 4);
}

#[test]
fn an_unsafe_resource_id_is_skipped_before_any_request_by_that_id() {
    for id in ["a/b", "..", ".", "a\\b", "line\nbreak", ""] {
        let server = FakeServer::start(vec![Scripted::ok(&json!([{"id": id}])), Scripted::ok(&json!([]))]);
        let snapshot = reader_over(&server, 5, 0x0001_0000)
            .snapshot()
            .expect("an unsafe ID is skipped, not refused");
        assert!(snapshot.products().is_empty(), "{id:?}");
        assert_eq!(snapshot.skipped().counts().get("invalid_product_id"), Some(&1), "{id:?}");
        let offender = snapshot.skipped().offenders().next().expect("retained");
        assert_eq!(offender.urn(), crate::report::UNNAMED, "{id:?} was echoed");
        assert_eq!(server.finish().len(), 2, "{id:?} reached a detail request");
    }
}

#[test]
fn a_semantic_model_list_advertising_next_is_refused() {
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([])),
        Scripted::ok(&json!([])),
        Scripted::ok(&json!([])).with_header("Link", r#"</api/insights/semantic-models?p=1>; rel="next""#),
    ]);
    let refused = reader_over(&server, 5, 0x0001_0000)
        .with_semantic_models(true)
        .snapshot()
        .err();
    assert!(matches!(refused, Some(ReadError::SemanticModelsPaged)), "{refused:?}");
    drop(server.finish());
}
