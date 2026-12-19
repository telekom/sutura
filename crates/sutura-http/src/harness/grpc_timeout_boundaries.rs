//! Each byte that may follow `application/grpc` and still be gRPC: a parameter, whitespace or a suffix.

use axum::http::StatusCode;

use super::grpc_timeout::{never_answering, timed_out};

#[tokio::test]
async fn every_separator_after_the_grpc_media_type_gets_the_status_with_no_body() {
    let app = never_answering();
    let (parameter, suffix, space, tab) = tokio::join!(
        timed_out(&app, "application/grpc;charset=utf-8"),
        timed_out(&app, "application/grpc-web"),
        timed_out(&app, "application/grpc x"),
        timed_out(&app, "application/grpc\tx"),
    );
    for (separator, (status, body)) in [("`;`", parameter), ("`-`", suffix), ("space", space), ("tab", tab)] {
        assert_eq!(status, StatusCode::REQUEST_TIMEOUT, "{separator}: {body}");
        assert_eq!(body, "", "{separator}: a gRPC client was sent a JSON body");
    }
}
