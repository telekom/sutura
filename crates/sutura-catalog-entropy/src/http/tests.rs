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
        Scripted::ok(&json!([])),
        Scripted::ok(&json!({"id": "p", "kind": "DataProduct", "apiVersion": "v1.0.0", "outputPorts": ports})),
        Scripted::ok(&json!({"id": "schema:1", "kind": "DataContract", "apiVersion": "v3.1.0"})),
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
    assert_eq!(requests[1].request_line(), "GET /api/datacontracts?p=0 HTTP/1.1");
    assert_eq!(requests[2].request_line(), "GET /api/dataproducts/p HTTP/1.1");
    assert_eq!(requests[3].request_line(), "GET /api/datacontracts/schema%3A1 HTTP/1.1");
    assert_eq!(requests[3].authorization(), Some("Bearer fixture-token"));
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
        Scripted::ok(&json!([])),
        Scripted::ok(&json!({"id": "first", "kind": "DataProduct", "apiVersion": "v1.0.0"})),
        Scripted::ok(&json!({"id": "second", "kind": "DataProduct", "apiVersion": "v1.0.0"})),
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
    assert_eq!(requests[2].request_line(), "GET /api/datacontracts?p=0 HTTP/1.1");
    assert_eq!(requests[3].request_line(), "GET /api/dataproducts/first HTTP/1.1");
    assert_eq!(requests[4].request_line(), "GET /api/dataproducts/second HTTP/1.1");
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
        Scripted::ok(&json!([linked, standalone.clone()])).with_header("Link", r#"</api/datacontracts?p=1>; rel="next""#),
        Scripted::ok(&json!([standalone, second])),
        Scripted::ok(&json!({
            "id": "product",
            "kind": "DataProduct",
            "apiVersion": "v1.0.0",
            "outputPorts": [{"name": "linked", "contractId": "linked"}]
        })),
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
    assert_eq!(requests[1].request_line(), "GET /api/datacontracts?p=0 HTTP/1.1");
    assert_eq!(requests[2].request_line(), "GET /api/datacontracts?p=1 HTTP/1.1");
    assert_eq!(requests.len(), 4, "the linked contract came from the list: no request by ID");
}

#[test]
fn a_token_minted_at_another_origin_authorizes_every_read() {
    let identity = FakeServer::start(vec![Scripted::ok(&json!({
        "access_token": "minted-token", "token_type": "Bearer", "expires_in": 3600
    }))]);
    let api = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "p"}])),
        Scripted::ok(&json!([])),
        Scripted::ok(&json!({"id": "p", "kind": "DataProduct", "apiVersion": "v1.0.0"})),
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
    let refused = reader.snapshot().expect_err("a refused client reads nothing");
    assert!(matches!(refused, ReadError::Credentials(_)), "{refused:?}");
    drop(identity.finish());
    assert!(api.finish().is_empty(), "the API was asked without a token");
}

mod concepts;

mod limits;

fn full_contract(id: &str) -> serde_json::Value {
    json!({"id": id, "kind": "DataContract", "apiVersion": "v3.1.0", "schema": [{"name": "orders"}]})
}

fn full_product(id: &str, contract: &str) -> serde_json::Value {
    json!({"id": id, "kind": "DataProduct", "apiVersion": "v1.0.0", "outputPorts": [{"name": "orders", "contractId": contract}]})
}

fn reader_for(server: &FakeServer) -> Reader {
    let bounds = ReadBounds::parse(5, 0x0001_0000).expect("positive bounds");
    Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        sutura_http_client::fixed(bounds, None),
        TokenSource::fixed(Secret::new("fixture-token")).expect("a bearer value"),
        bounds,
    )
}

#[test]
fn full_list_entries_are_read_without_a_request_per_item() {
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([full_product("a", "ca"), full_product("b", "cb")])),
        Scripted::ok(&json!([full_contract("ca"), full_contract("cb")])),
    ]);
    let snapshot = reader_for(&server).snapshot().expect("the lists carry every document");
    assert_eq!(snapshot.products().len(), 2);
    assert_eq!(snapshot.contracts().len(), 2);
    assert!(snapshot.unreferenced_contracts().is_empty());
    let requests = server.finish();
    assert_eq!(
        requests
            .iter()
            .map(|request| request.request_line().to_owned())
            .collect::<Vec<_>>(),
        ["GET /api/dataproducts?p=0 HTTP/1.1", "GET /api/datacontracts?p=0 HTTP/1.1"],
        "two list requests and nothing by ID"
    );
}

#[test]
fn a_snapshot_from_lists_equals_a_snapshot_from_details() {
    let products = [full_product("a", "ca"), full_product("b", "cb")];
    let contracts = [full_contract("ca"), full_contract("cb"), full_contract("loose")];
    let from_lists = FakeServer::start(vec![Scripted::ok(&json!(products)), Scripted::ok(&json!(contracts))]);
    let listed = reader_for(&from_lists).snapshot().expect("list read");
    drop(from_lists.finish());
    let bare = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "a"}, {"id": "b"}])),
        Scripted::ok(&json!([{"id": "ca"}, {"id": "cb"}, full_contract("loose")])),
        Scripted::ok(&products[0]),
        Scripted::ok(&contracts[0]),
        Scripted::ok(&products[1]),
        Scripted::ok(&contracts[1]),
    ]);
    let detailed = reader_for(&bare).snapshot().expect("detail read");
    assert_eq!(bare.finish().len(), 6);
    assert_eq!(
        format!("{listed:#?}"),
        format!("{detailed:#?}"),
        "the same snapshot either way"
    );
}

#[test]
fn a_bare_list_entry_is_still_fetched_by_id() {
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([full_product("a", "ca"), {"id": "b"}])),
        Scripted::ok(&json!([full_contract("ca"), {"id": "cb"}])),
        Scripted::ok(&full_product("b", "cb")),
        Scripted::ok(&full_contract("cb")),
    ]);
    let snapshot = reader_for(&server)
        .snapshot()
        .expect("bare entries fall back to their own documents");
    assert_eq!(snapshot.products().len(), 2);
    assert_eq!(snapshot.contracts().len(), 2);
    let requests = server.finish();
    assert_eq!(requests[2].request_line(), "GET /api/dataproducts/b HTTP/1.1");
    assert_eq!(requests[3].request_line(), "GET /api/datacontracts/cb HTTP/1.1");
}

#[test]
fn a_list_entry_without_output_ports_is_fetched_by_id() {
    let mut cut_down = full_product("a", "ca");
    cut_down.as_object_mut().expect("an object").remove("outputPorts");
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([cut_down])),
        Scripted::ok(&json!([full_contract("ca")])),
        Scripted::ok(&full_product("a", "ca")),
    ]);
    let snapshot = reader_for(&server)
        .snapshot()
        .expect("a cut-down entry falls back to its own document");
    assert_eq!(snapshot.products()[0].output_ports().len(), 1);
    assert_eq!(snapshot.contracts().len(), 1);
    let requests = server.finish();
    assert_eq!(requests[2].request_line(), "GET /api/dataproducts/a HTTP/1.1");
}

#[test]
fn a_contract_list_entry_without_a_schema_is_fetched_by_id() {
    let cut_down = json!({"id": "ca", "kind": "DataContract", "apiVersion": "v3.1.0"});
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([full_product("a", "ca")])),
        Scripted::ok(&json!([cut_down])),
        Scripted::ok(&full_contract("ca")),
    ]);
    let snapshot = reader_for(&server)
        .snapshot()
        .expect("a cut-down entry falls back to its own document");
    assert_eq!(snapshot.contracts()["ca"].schema().len(), 1);
    let requests = server.finish();
    assert_eq!(requests[2].request_line(), "GET /api/datacontracts/ca HTTP/1.1");
}

#[test]
fn a_list_entry_is_held_to_the_same_specification_check_and_skipped() {
    let mut legacy = full_contract("ca");
    legacy["apiVersion"] = json!("v2.0.0");
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([full_product("a", "ca"), full_product("b", "cb")])),
        Scripted::ok(&json!([legacy, full_contract("cb")])),
    ]);
    let snapshot = reader_for(&server)
        .snapshot()
        .expect("one unsupported contract does not refuse the read");
    assert_eq!(snapshot.products().len(), 2);
    assert_eq!(snapshot.contracts().keys().map(String::as_str).collect::<Vec<_>>(), ["cb"]);
    insta::assert_debug_snapshot!(skips(&snapshot), @r#"
    [
        (
            "unsupported_contract",
            "ca",
            None,
        ),
    ]
    "#);
    assert_eq!(server.finish().len(), 2, "the refused contract was not fetched again");
}

#[test]
fn a_product_that_fails_its_check_is_skipped_and_the_others_are_read() {
    let mut legacy = full_product("old", "ca");
    legacy["apiVersion"] = json!("v0.9.0");
    let mut dps = full_product("dps", "ca");
    dps["dataProductSpecification"] = json!("0.0.1");
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([legacy, dps, full_product("good", "cb")])),
        Scripted::ok(&json!([full_contract("ca"), full_contract("cb")])),
    ]);
    let snapshot = reader_for(&server)
        .snapshot()
        .expect("a bad product does not refuse the read");
    assert_eq!(snapshot.products().iter().map(Product::id).collect::<Vec<_>>(), ["good"]);
    insta::assert_debug_snapshot!(skips(&snapshot), @r#"
    [
        (
            "legacy_product",
            "dps",
            None,
        ),
        (
            "unsupported_product",
            "old",
            None,
        ),
    ]
    "#);
    assert_eq!(
        snapshot
            .unreferenced_contracts()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["ca"],
        "a contract only a skipped product linked is listed as standalone metadata, with no route"
    );
    drop(server.finish());
}

#[test]
fn a_list_entry_that_does_not_parse_is_skipped_and_the_others_are_read() {
    let mut product = full_product("bad-product", "ca");
    product["outputPorts"] = json!("not a list");
    let mut contract = full_contract("bad-contract");
    contract["schema"] = json!({"not": "a list"});
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([product, full_product("good", "ca"), 7])),
        Scripted::ok(&json!([full_contract("ca"), contract, "text"])),
    ]);
    let snapshot = reader_for(&server)
        .snapshot()
        .expect("one entry that does not parse does not refuse the read");
    assert_eq!(snapshot.products().iter().map(Product::id).collect::<Vec<_>>(), ["good"]);
    assert_eq!(snapshot.contracts().keys().map(String::as_str).collect::<Vec<_>>(), ["ca"]);
    insta::assert_debug_snapshot!(skips(&snapshot), @r#"
    [
        (
            "invalid_contract",
            "bad-contract",
            None,
        ),
        (
            "invalid_contract_id",
            "(unnamed)",
            None,
        ),
        (
            "invalid_product",
            "bad-product",
            None,
        ),
        (
            "invalid_product_id",
            "(unnamed)",
            None,
        ),
    ]
    "#);
    drop(server.finish());
}

#[test]
fn a_repeated_id_refuses_the_read_even_when_the_entry_does_not_parse() {
    let mut broken = full_product("p", "ca");
    broken["outputPorts"] = json!("not a list");
    let server = FakeServer::start(vec![Scripted::ok(&json!([broken, full_product("p", "ca")]))]);
    let cause = reader_for(&server).snapshot().expect_err("the repeated id is fatal");
    assert!(matches!(cause, ReadError::RepeatedProduct), "{cause:?}");
    drop(server.finish());
}

#[test]
fn linked_and_standalone_contracts_share_one_entity_cap() {
    within_entities(3, 2, 5).expect("under the cap");
    assert!(matches!(within_entities(3, 3, 5), Err(ReadError::Entities)));
    assert!(matches!(within_entities(6, 0, 5), Err(ReadError::Entities)));
    assert!(matches!(within_entities(usize::MAX, 1, 5), Err(ReadError::Entities)));
}

type Offender = (&'static str, String, Option<String>);

/// The retained offenders of a snapshot as `(reason code, owner, element)`.
fn skips(snapshot: &Snapshot) -> Vec<Offender> {
    snapshot
        .skipped()
        .offenders()
        .map(|skip| (skip.reason().code(), skip.urn().to_owned(), skip.element().map(str::to_owned)))
        .collect()
}
