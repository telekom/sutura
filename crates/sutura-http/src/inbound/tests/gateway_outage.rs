//! What a request is told when the gateway assertion `requires_gateway` pairs it with fails because of
//! this process rather than the caller: the key source did not answer, no look has confirmed the key
//! set for the declared ceiling, or the assertion is over the size bound. Each cell drives the paired
//! gate through the layer, the way a request reaches it.
//!
//! A full store of seen assertions is the fourth such cause and has no cell here: it takes 2^18
//! distinct signed assertions to fill, and no seam on this gate says otherwise.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::middleware;
use sutura_config::KeyFamily;
use sutura_dev::issuer::{MockIssuer, Token};
use tower::ServiceExt as _;

use super::IDENTITY_UNAVAILABLE;
use super::fixtures::{
    StubSource, cache_around, claims, gate_over, jwks, key_pair, paired, paired_direct, short_lived_assertion, signed,
};
use crate::inbound::gate::InboundGate;
use crate::inbound::keys::{MAX_KEY_SET_AGE, MIN_REFETCH_INTERVAL};
use crate::inbound::token::MAX_TOKEN_BYTES;
use crate::testing::{ISSUER, KID, RESOURCE};

const TOKEN_HEADER: &str = "x-user-token";

/// The gateway's declaration, read from `Authorization` as a pairing requires, with `seconds` as its
/// `key_set_max_stale_seconds`.
fn gateway_identity(seconds: u64) -> sutura_config::InboundIdentity {
    let overlay = format!(
        "security:\n  inbound:\n    mode: \"behind-gateway\"\n    transit_header: \"authorization\"\n    \
         transit_issuer: \"{ISSUER}\"\n    transit_audience: \"{RESOURCE}\"\n    key_set_file: \"/unread.json\"\n    \
         algorithms: [\"ES256\"]\n    transit_token_type: \"at+jwt\"\n    key_set_max_stale_seconds: {seconds}\n"
    );
    let settings = crate::testing::settings_with(&overlay);
    crate::testing::declared_inbound(&settings)
}

/// A `direct` gate paired with `gateway`, and the headers of a caller whose own token is valid and
/// whose assertion is `assertion`.
fn paired_with(gateway: InboundGate, assertion: &str) -> (Arc<InboundGate>, HeaderMap) {
    let caller = MockIssuer::generating(ISSUER, RESOURCE, "caller-key").expect("a fixture issuer generates a key");
    let token = caller
        .mint(&Token::for_subject("someone@example.com").living_for(60))
        .expect("a fixture signs");
    let gate =
        gate_over(&paired_direct("/unread/caller.json", TOKEN_HEADER), caller.key_set().as_str()).with_required_gateway(gateway);
    (Arc::new(gate), paired(TOKEN_HEADER, &token, assertion))
}

/// The status, the challenge if any, and the body a route behind `gate` answers `headers`.
async fn answer(gate: &Arc<InboundGate>, headers: HeaderMap) -> (StatusCode, Option<String>, String) {
    let app = axum::Router::new()
        .fallback(|| async { StatusCode::NO_CONTENT })
        .layer(middleware::from_fn_with_state(
            Arc::clone(gate),
            crate::inbound::require_verified_caller,
        ));
    let mut request = Request::builder()
        .uri("/guarded")
        .body(Body::empty())
        .expect("the test request builds");
    *request.headers_mut() = headers;
    let response = app.oneshot(request).await.expect("the infallible router answers");
    let status = response.status();
    let challenge = response
        .headers()
        .get(axum::http::header::WWW_AUTHENTICATE)
        .and_then(|value| value.to_str().ok())
        .map(String::from);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("a problem body reads");
    (status, challenge, String::from_utf8_lossy(&body).into_owned())
}

async fn is_identity_unavailable(gate: &Arc<InboundGate>, headers: HeaderMap) {
    let (status, challenge, body) = answer(gate, headers).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body, IDENTITY_UNAVAILABLE);
    assert_eq!(challenge, None, "an outage carries no challenge to present a different token");
}

#[tokio::test]
async fn a_gateway_key_source_that_did_not_answer_is_503_identity_unavailable() {
    let pair = key_pair();
    let (cache, _source) = cache_around(
        StubSource::scripted(vec![Some(jwks(KID, &pair)), None], None),
        KeyFamily::EllipticCurve,
        Duration::ZERO,
        Duration::ZERO,
        Instant::now(),
    );
    let unknown = signed(
        &pair,
        "a-key-not-yet-read",
        &claims("someone@example.com", RESOURCE, ISSUER, ""),
    );
    let (gate, headers) = paired_with(InboundGate::over(&gateway_identity(3600), cache), &unknown);
    is_identity_unavailable(&gate, headers).await;
}

#[tokio::test]
async fn a_gateway_key_set_unconfirmed_past_its_ceiling_is_503_identity_unavailable() {
    // The layer reads the real clock, so the boot read is placed 301 seconds back for a 300-second
    // ceiling. On a host up for less than that the cell fails, never passes.
    let pair = key_pair();
    let booted = Instant::now()
        .checked_sub(Duration::from_secs(301))
        .expect("this host has been up for more than 301 seconds");
    let (cache, _source) = cache_around(
        StubSource::scripted(vec![Some(jwks(KID, &pair)), None], None),
        KeyFamily::EllipticCurve,
        MIN_REFETCH_INTERVAL,
        MAX_KEY_SET_AGE,
        booted,
    );
    let assertion = short_lived_assertion(&pair);
    let (gate, headers) = paired_with(InboundGate::over(&gateway_identity(300), cache), &assertion);
    is_identity_unavailable(&gate, headers).await;
}

#[tokio::test]
async fn an_oversize_gateway_assertion_is_the_token_too_long_answer_with_its_challenge() {
    let pair = key_pair();
    let (cache, _source) = cache_around(
        StubSource::serving(&[jwks(KID, &pair)]),
        KeyFamily::EllipticCurve,
        MIN_REFETCH_INTERVAL,
        MAX_KEY_SET_AGE,
        Instant::now(),
    );
    let oversize = "a".repeat(MAX_TOKEN_BYTES + 1);
    let (gate, headers) = paired_with(InboundGate::over(&gateway_identity(3600), cache), &oversize);
    let (status, challenge, body) = answer(&gate, headers).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert!(body.contains(&format!("token is {} bytes", MAX_TOKEN_BYTES + 1)), "{body}");
    assert!(
        challenge.is_some_and(|challenge| challenge.contains("invalid_token")),
        "an oversize assertion carries the challenge naming the bound"
    );
}
