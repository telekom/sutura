//! A request naming its payer on two `Sutura-Bill-To` lines is refused, never answered for the first.

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode};
use sutura_config::Environment;

use super::{app, settings};
use crate::testing::{A_QUESTION, call, request};

#[tokio::test]
async fn two_payer_lines_are_refused_rather_than_the_first_being_billed() {
    let app = app(settings(Environment::Development, ""));
    let mut repeated = request("POST", "/v1/query", None, Body::from(A_QUESTION));
    for payer in ["caller-pays-1", "caller-pays-2"] {
        repeated
            .headers_mut()
            .append("sutura-bill-to", HeaderValue::from_static(payer));
    }
    let (status, body) = call(&app, repeated).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(body.contains(r#""code":"unusable_bill_to""#), "{body}");
    assert!(body.contains("more than once"), "{body}");
    assert!(!body.contains("caller-pays"), "{body}");
}
