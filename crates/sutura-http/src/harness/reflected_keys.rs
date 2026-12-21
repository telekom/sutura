//! A `400` detail names an unrecognised key or tag value only when it is identifier-shaped, up to the
//! domain's identifier length. Any other one is replaced by one fixed sentence.
//!
//! Limit: only an unknown field and an unknown variant are read. A rejection that quotes a caller
//! value for a wrong type is passed through, and no cell here holds it.

use axum::body::Body;
use axum::extract::Query;
use axum::http::{StatusCode, Uri};
use axum::response::IntoResponse as _;
use serde::de::Error as _;
use sutura_config::Environment;

use super::{app, settings};
use crate::testing::{call, request};

const BIDI: &str = "\u{202E}";

/// What a refused key or tag value is answered with in place of its text.
const FIXED: &str = "the request names a field or value this route does not read";

async fn post_query(extra: &str) -> (StatusCode, String) {
    let app = app(settings(Environment::Development, ""));
    let body = format!(r#"{{"metrics":["revenue"],"grain":"month","range":{{"start":"2026-06-01","end":"2026-07-01"}}{extra}}}"#);
    call(&app, request("POST", "/v1/query", None, Body::from(body))).await
}

fn assert_not_echoed(status: StatusCode, body: &str, canary: &str) {
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(!body.contains(canary), "caller text was echoed: {body}");
    assert!(body.contains(FIXED), "the fixed sentence was not given: {body}");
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

#[tokio::test]
async fn an_identifier_key_is_named_up_to_the_domain_length_and_not_beyond() {
    let longest = "a".repeat(sutura_domain::model::MAX_IDENTIFIER_LEN);
    let (status, body) = post_query(&format!(r#","{longest}":1"#)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.contains(&longest), "a key at the length cap was withheld: {body}");

    let one_over = "a".repeat(sutura_domain::model::MAX_IDENTIFIER_LEN + 1);
    let (status, body) = post_query(&format!(r#","{one_over}":1"#)).await;
    assert_not_echoed(status, &body, &one_over);
}

/// A tag value of an enum with no variants, whose message ends `there are no variants` rather than
/// with an expected list, carrying text that imitates the expected list.
#[derive(Debug)]
struct NoVariants;

impl<'de> serde::Deserialize<'de> for NoVariants {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Err(D::Error::unknown_variant(&raw, &[]))
    }
}

#[derive(Debug, serde::Deserialize)]
struct Tagged {
    #[expect(dead_code, reason = "the value is refused while it is read")]
    op: NoVariants,
}

#[tokio::test]
async fn a_tag_value_that_imitates_the_expected_list_of_an_empty_enum_is_not_echoed() {
    let uri: Uri = format!("/?op=a%60%2C%20expected%20%60canary{BIDI}")
        .parse()
        .expect("a query string");
    let rejection = Query::<Tagged>::try_from_uri(&uri).expect_err("an enum with no variants refuses every value");
    let response = crate::problem::rejected_query(&rejection).into_response();
    let body = axum::body::to_bytes(response.into_body(), 4096).await.expect("a small body");
    let body = String::from_utf8_lossy(&body);
    assert!(!body.contains("canary"), "caller text was echoed: {body}");
    assert!(body.contains(FIXED), "the fixed sentence was not given: {body}");
}
