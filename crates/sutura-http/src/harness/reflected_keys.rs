//! A `400` detail never carries caller text from an unrecognised key or tag value, whatever shape the text has.

use axum::body::Body;
use axum::http::StatusCode;
use sutura_config::Environment;

use super::{app, settings};
use crate::testing::{call, request};

const BIDI: &str = "\u{202E}";

async fn post_query(extra: &str) -> (StatusCode, String) {
    let app = app(settings(Environment::Development, ""));
    let body = format!(r#"{{"metrics":["revenue"],"grain":"month","range":{{"start":"2026-06-01","end":"2026-07-01"}}{extra}}}"#);
    call(&app, request("POST", "/v1/query", None, Body::from(body))).await
}

fn assert_not_echoed(status: StatusCode, body: &str, canary: &str) {
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(!body.contains(canary), "caller text was echoed: {body}");
}

#[tokio::test]
async fn a_key_that_opens_with_a_quote_character_is_not_echoed() {
    let (status, body) = post_query(&format!(r#","`canary{BIDI}key":1"#)).await;
    assert_not_echoed(status, &body, "canary");
}

#[tokio::test]
async fn a_key_with_a_quote_character_after_an_identifier_is_not_echoed() {
    let (status, body) = post_query(r#","a`canary":1"#).await;
    assert_not_echoed(status, &body, "canary");
}

#[tokio::test]
async fn a_key_that_imitates_the_expected_list_is_not_echoed() {
    let (status, body) = post_query(r#","a`, expected one of `canary":1"#).await;
    assert_not_echoed(status, &body, "canary");
}

#[tokio::test]
async fn an_unknown_filter_operator_is_not_echoed() {
    let (status, body) = post_query(&format!(r#","filters":[{{"op":"canary{BIDI}op"}}]"#)).await;
    assert_not_echoed(status, &body, "canary");
}

#[tokio::test]
async fn a_catalog_query_key_with_a_quote_character_is_not_echoed() {
    let app = app(settings(Environment::Development, ""));
    let (status, body) = call(&app, request("GET", "/v1/catalog?%60canary=1", None, Body::empty())).await;
    assert_not_echoed(status, &body, "canary");
}
