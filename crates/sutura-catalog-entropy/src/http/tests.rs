use serde_json::json;
use sutura_domain::identity::Secret;
use sutura_http_client::delegation::{ExchangeClient, TokenEndpoint};
use sutura_http_client::test_support::{FakeServer, Scripted};
use sutura_http_client::token::{ClientAuth, ClientCredentials, Scopes};

use super::*;

#[test]
fn product_details_resolve_a_shared_contract_once_on_the_configured_origin() {
    let ports = json!([{"name": "a", "contractId": "schema:1"}, {"name": "b", "contractId": "schema:1"}]);
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "p"}])),
        Scripted::ok(&json!({"id": "p", "kind": "DataProduct", "apiVersion": "v1.0.0", "outputPorts": ports})),
        Scripted::ok(&json!({"id": "schema:1", "kind": "DataContract", "apiVersion": "v3.1.0"})),
        Scripted::ok(&json!([])),
    ]);
    let bounds = ReadBounds::parse(5, 0x0001_0000).expect("positive bounds");
    let reader = Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        sutura_http_client::fixed(bounds, None),
        TokenSource::fixed(Secret::new("fixture-token")).expect("a bearer value"),
        bounds,
    );
    let snapshot = reader.snapshot().expect("the product and its contract are readable");
    assert_eq!(snapshot.products()[0].output_ports().len(), 2);
    assert_eq!(snapshot.contracts().len(), 1);
    let requests = server.finish();
    assert_eq!(requests[0].request_line(), "GET /api/dataproducts?p=0 HTTP/1.1");
    assert_eq!(requests[1].request_line(), "GET /api/dataproducts/p HTTP/1.1");
    assert_eq!(requests[2].request_line(), "GET /api/datacontracts/schema%3A1 HTTP/1.1");
    assert_eq!(requests[2].authorization(), Some("Bearer fixture-token"));
    assert_eq!(requests[3].request_line(), "GET /api/datacontracts?p=0 HTTP/1.1");
}

#[test]
fn the_next_relation_controls_continuation() {
    assert!(advertises_next(
        "</api/dataproducts?p=0>; rel=\"prev\", </api/dataproducts?p=2>; rel=\"next\""
    ));
    assert!(!advertises_next("</api/dataproducts?p=0>; rel=\"prev\""));
}

#[test]
fn product_index_follows_the_public_link_and_keeps_discovering_products() {
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "first"}])).with_header("Link", r#"</api/dataproducts?p=1>; rel="next""#),
        Scripted::ok(&json!([{"id": "second"}])),
        Scripted::ok(&json!({"id": "first", "kind": "DataProduct", "apiVersion": "v1.0.0"})),
        Scripted::ok(&json!({"id": "second", "kind": "DataProduct", "apiVersion": "v1.0.0"})),
        Scripted::ok(&json!([])),
    ]);
    let bounds = ReadBounds::parse(5, 0x0001_0000).expect("positive bounds");
    let reader = Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        sutura_http_client::fixed(bounds, None),
        TokenSource::fixed(Secret::new("fixture-token")).expect("a bearer value"),
        bounds,
    );
    let snapshot = reader.snapshot().expect("both public index pages and details are read");
    assert_eq!(snapshot.products.len(), 2);
    let requests = server.finish();
    assert_eq!(requests[0].request_line(), "GET /api/dataproducts?p=0 HTTP/1.1");
    assert_eq!(requests[1].request_line(), "GET /api/dataproducts?p=1 HTTP/1.1");
    assert_eq!(requests[2].request_line(), "GET /api/dataproducts/first HTTP/1.1");
    assert_eq!(requests[3].request_line(), "GET /api/dataproducts/second HTTP/1.1");
    assert_eq!(requests[4].request_line(), "GET /api/datacontracts?p=0 HTTP/1.1");
}

#[test]
fn contract_index_discovers_standalone_documents_and_deduplicates_linked_ids() {
    let contract = |id: &str| {
        json!({
            "id": id,
            "kind": "DataContract",
            "apiVersion": "v3.1.0",
            "schema": []
        })
    };
    let linked = contract("linked");
    let standalone = contract("standalone");
    let second = contract("second");
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "product"}])),
        Scripted::ok(&json!({
            "id": "product",
            "kind": "DataProduct",
            "apiVersion": "v1.0.0",
            "outputPorts": [{"name": "linked", "contractId": "linked"}]
        })),
        Scripted::ok(&linked),
        Scripted::ok(&json!([linked, standalone.clone()])).with_header("Link", r#"</api/datacontracts?p=1>; rel="next""#),
        Scripted::ok(&json!([standalone, second])),
    ]);
    let bounds = ReadBounds::parse(5, 0x0001_0000).expect("positive bounds");
    let reader = Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        sutura_http_client::fixed(bounds, None),
        TokenSource::fixed(Secret::new("fixture-token")).expect("a bearer value"),
        bounds,
    );

    let snapshot = reader.snapshot().expect("linked and standalone contract pages are readable");
    assert_eq!(snapshot.contracts().len(), 1);
    assert_eq!(snapshot.unreferenced_contracts().len(), 2);
    assert!(snapshot.unreferenced_contracts().contains_key("standalone"));
    assert!(snapshot.unreferenced_contracts().contains_key("second"));
    let requests = server.finish();
    assert_eq!(requests[3].request_line(), "GET /api/datacontracts?p=0 HTTP/1.1");
    assert_eq!(requests[4].request_line(), "GET /api/datacontracts?p=1 HTTP/1.1");
}

#[test]
fn a_token_minted_at_another_origin_authorizes_every_read() {
    let identity = FakeServer::start(vec![Scripted::ok(&json!({
        "access_token": "minted-token", "token_type": "Bearer", "expires_in": 3600
    }))]);
    let api = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "p"}])),
        Scripted::ok(&json!({"id": "p", "kind": "DataProduct", "apiVersion": "v1.0.0"})),
        Scripted::ok(&json!([])),
    ]);
    let bounds = ReadBounds::parse(5, 0x0001_0000).expect("positive bounds");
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
    reader.snapshot().expect("the minted token reads the snapshot");
    assert_eq!(identity.finish().len(), 1, "the token was minted once for the whole snapshot");
    let requests = api.finish();
    assert_eq!(requests.len(), 3);
    assert!(
        requests
            .iter()
            .all(|request| request.authorization() == Some("Bearer minted-token"))
    );
}

#[test]
fn a_refused_client_stops_the_read_before_any_api_request() {
    let identity = FakeServer::start(vec![Scripted::status(401, r#"{"error":"invalid_client"}"#)]);
    let api = FakeServer::start(Vec::new());
    let bounds = ReadBounds::parse(5, 0x0001_0000).expect("positive bounds");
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
    let refused = reader.snapshot().err().expect("a refused client reads nothing");
    assert!(matches!(refused, ReadError::Credentials(_)), "{refused:?}");
    drop(identity.finish());
    assert!(api.finish().is_empty(), "the API was asked without a token");
}

mod concepts;

mod limits;
