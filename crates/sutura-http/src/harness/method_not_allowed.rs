//! A wrong method on a governed route is the caller's mistake: `405` with `Allow`, no error logged.
//!
//! **The defect**: the capability layer sat on the method router's own mismatch and read the missing
//! `(method, route)` row as an ungoverned route - `500 internal` and an ERROR line per client typo.
//! The fail-closed `500` stays for a route NO row names, and the last cell holds that.

use sutura_app::Capability;
use sutura_dev::issuer::{PublishedKeySet, Token};

use super::fixtures::{app, captured, json_lines, settings};
use super::*;
use crate::testing::{
    an_issuer, broker, bundle, call, declared_inbound, direct_overlay, fake_warehouse, request, serving, settings_with,
};

const WRONG_METHODS: [&str; 7] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

/// What each governed route answers, written out and not derived from the table under test.
fn allowed(route: &str) -> &'static str {
    match route {
        "/v1/catalog" | "/v1/catalog/status" | "/v1/catalog/status/detail" => "GET, HEAD",
        "/v1/catalog/search" | "/v1/query" | "/v1/sql/run" => "POST",
        other => panic!("a governed route this table does not list: {other}"),
    }
}

#[test]
fn every_governed_route_answers_405_with_allow_to_every_other_method_and_logs_no_error() {
    let app = app(settings(Environment::Development, ""));
    let mut rows = Vec::new();
    for governed in crate::capability::governed() {
        let route = governed.route();
        let allow = allowed(route);
        for method in WRONG_METHODS {
            if allow.split(", ").any(|served| served == method) {
                continue;
            }
            let request = crate::testing::request(method, route, None, Body::empty());
            let (status, body, log) = captured(sutura_config::LogFormat::Bunyan, &app, request);
            assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED, "{method} {route}: {body}");
            let levels: Vec<u64> = json_lines(&log).iter().filter_map(|line| line["level"].as_u64()).collect();
            assert!(
                levels.iter().all(|level| *level < 50),
                "{method} {route} logged an error: {log}"
            );
            let rendered = if method == "HEAD" { String::new() } else { body };
            rows.push(format!("{method} {route} -> {allow} | {rendered}"));
        }
    }
    let table = rows.join("\n");
    let search_get = format!(
        "GET /v1/catalog/search -> POST | {}",
        r#"{"code":"method_not_allowed","status":405,"detail":"this route answers only: POST"}"#
    );
    assert!(table.contains(&search_get), "{table}");
    // 3 GET routes x 5 other methods, 3 POST routes x 6 other methods.
    assert_eq!(rows.len(), 3 * 5 + 3 * 6, "{table}");
}

#[tokio::test]
async fn the_allow_header_is_present_and_the_body_is_the_problem_shape() {
    let app = app(settings(Environment::Development, ""));
    let answered = crate::testing::answer(
        &app,
        crate::testing::request("GET", "/v1/catalog/search", None, Body::empty()),
    )
    .await;
    assert_eq!(answered.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(
        answered.headers.get("allow").and_then(|value| value.to_str().ok()),
        Some("POST")
    );
    let body: serde_json::Value = serde_json::from_str(&answered.body).expect("the body is JSON");
    assert_eq!(body["code"], "method_not_allowed");
    assert_eq!(body["status"], 405);
}

/// `HEAD` on a route governed under `GET` is answered by the `GET` handler, so it is held to the
/// `GET` capability: the same scope admits it and the same missing scope refuses it.
#[tokio::test]
async fn head_on_a_governed_get_route_runs_under_the_get_capability() {
    let issuer = an_issuer();
    let published = PublishedKeySet::of(&issuer, "head-capability").expect("the key set publishes");
    let settings = settings_with(&direct_overlay(&issuer, &published.path().to_string_lossy()));
    let gate = crate::InboundGate::from_declaration(&declared_inbound(&settings)).expect("a published key set builds a gate");
    let app = serving(bundle(), fake_warehouse(), broker(), settings, Some(gate));
    let head = |granting: Capability| {
        let token = issuer
            .mint(&Token::for_subject("someone@example.com").granting(granting.scope()))
            .expect("the issuer signs a token");
        request("HEAD", "/v1/catalog", Some(&token), Body::empty())
    };
    let (status, body) = call(&app, head(Capability::DescribeCatalog)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _) = call(&app, head(Capability::AskMetric)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
