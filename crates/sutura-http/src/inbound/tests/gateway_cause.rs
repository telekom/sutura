//! What a request is told when the gateway assertion `requires_gateway` pairs it with fails: the
//! boxed cause decides the answer, not the box. Each cell hands `refused` the wrapped refusal the gate
//! produces and reads the response.

use axum::http::{HeaderMap, StatusCode, Uri, header::WWW_AUTHENTICATE};

use super::IDENTITY_UNAVAILABLE;
use crate::inbound::gate::refused;
use crate::inbound::keys::KeyUnavailable;
use crate::inbound::tests::fixtures::jwt_neighbour;
use crate::inbound::token::TokenRejected;

/// The status, the challenge if any, and the body `refused` gives a caller whose gateway assertion failed with `cause`.
async fn answer(cause: TokenRejected) -> (StatusCode, Option<String>, String) {
    let (gate, _token) = jwt_neighbour();
    let rejected = TokenRejected::GatewayAssertionRequired(Box::new(cause));
    let response = refused(&gate, None, &rejected, &Uri::from_static("/guarded"), &HeaderMap::new());
    let status = response.status();
    let challenge = response
        .headers()
        .get(WWW_AUTHENTICATE)
        .and_then(|value| value.to_str().ok())
        .map(String::from);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("a problem body reads");
    (status, challenge, String::from_utf8_lossy(&body).into_owned())
}

async fn is_identity_unavailable(cause: TokenRejected) {
    let (status, challenge, body) = answer(cause).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body, IDENTITY_UNAVAILABLE);
    assert_eq!(challenge, None, "an outage carries no challenge to present a different token");
}

#[tokio::test]
async fn a_gateway_key_source_that_did_not_answer_is_503_identity_unavailable() {
    let cause = std::sync::Arc::new(std::io::Error::other("the key set source is down"));
    is_identity_unavailable(TokenRejected::NoKey {
        cause: KeyUnavailable::SourceUnavailable { cause },
    })
    .await;
}

#[tokio::test]
async fn a_gateway_key_set_unconfirmed_past_the_ceiling_is_503_identity_unavailable() {
    is_identity_unavailable(TokenRejected::NoKey {
        cause: KeyUnavailable::Unconfirmed {
            stale_for_ms: 3_600_000,
            ceiling_ms: 3_600_000,
        },
    })
    .await;
}

#[tokio::test]
async fn a_full_store_of_seen_gateway_assertions_is_503_identity_unavailable() {
    is_identity_unavailable(TokenRejected::SeenStoreFull).await;
}

#[tokio::test]
async fn an_oversize_gateway_assertion_is_the_token_too_long_answer_with_its_challenge() {
    let (status, challenge, body) = answer(TokenRejected::TooLong {
        found: 9000,
        limit: 8192,
    })
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert!(body.contains("token is 9000 bytes") && body.contains("is 8192"), "{body}");
    assert!(challenge.is_some_and(|challenge| challenge.contains("invalid_token")));
}
