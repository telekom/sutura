//! The outer request bound answers a gRPC request with the status alone and any other with the JSON
//! problem body.

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use sutura_config::Environment;

use super::settings;
use crate::testing::{call, request};

/// A router whose every route never answers, under the bound a deployment configures.
pub(super) fn never_answering() -> Router {
    let bound = settings(Environment::Development, "server:\n  request_timeout_seconds: 2\n")
        .server()
        .request_timeout();
    Router::new()
        .fallback(std::future::pending::<StatusCode>)
        .layer(axum::middleware::from_fn_with_state(
            bound,
            crate::middleware::enforce_timeout,
        ))
}

pub(super) async fn timed_out(app: &Router, content_type: &'static str) -> (StatusCode, String) {
    let mut held = request("POST", "/hold", None, Body::empty());
    drop(
        held.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
    );
    call(app, held).await
}

#[tokio::test]
async fn a_grpc_request_that_outruns_the_bound_gets_the_status_and_no_json_body() {
    let app = never_answering();
    let (plain, proto, json, lookalike) = tokio::join!(
        timed_out(&app, "application/grpc"),
        timed_out(&app, "Application/GRPC+proto"),
        timed_out(&app, "application/json"),
        timed_out(&app, "application/grpcfoo"),
    );
    for (status, body) in [&plain, &proto] {
        assert_eq!(*status, StatusCode::REQUEST_TIMEOUT, "{body}");
        assert_eq!(body, "", "a gRPC client was sent a JSON body");
    }
    for (status, body) in [&json, &lookalike] {
        assert_eq!(*status, StatusCode::REQUEST_TIMEOUT, "{body}");
        assert!(body.contains(r#""code":"timeout""#), "{body}");
    }
}
