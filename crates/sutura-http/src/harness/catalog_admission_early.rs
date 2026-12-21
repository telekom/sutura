//! `GET /v1/catalog` over a deployment whose catalog is narrowed per caller by a source it must dial:
//! a cursor, a metric or a model that no view could match is refused before that dial.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use axum::body::Body;
use axum::http::StatusCode;
use sutura_config::Environment;

use super::catalog_admission::{Listing, narrowed_by};
use super::fixtures::settings;
use crate::testing::{call, request};

/// `GET target` against a source-narrowed deployment: the status, the body and how often the source
/// was dialled.
async fn refused_before_dialling(target: &str) -> (StatusCode, String, usize) {
    let calls = Arc::new(AtomicUsize::new(0));
    let app = narrowed_by(
        Listing {
            calls: Arc::clone(&calls),
            held: Arc::new(AtomicBool::new(false)),
        },
        settings(Environment::Development, ""),
    );
    let (status, body) = call(&app, request("GET", target, None, Body::empty())).await;
    (status, body, calls.load(Ordering::SeqCst))
}

#[tokio::test]
async fn a_malformed_names_cursor_dials_no_source() {
    let (status, body, dials) = refused_before_dialling("/v1/catalog?names=true&after=not-a-cursor").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(dials, 0, "a malformed cursor dialled the source");
}

#[tokio::test]
async fn a_malformed_metric_name_dials_no_source() {
    let (status, body, dials) = refused_before_dialling("/v1/catalog?metric=not%20a%20name").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(dials, 0, "a malformed metric name dialled the source");
}

#[tokio::test]
async fn a_model_no_view_could_match_dials_no_source() {
    let (status, body, dials) = refused_before_dialling("/v1/catalog?model=not%20a%20name").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(dials, 0, "a model name that is no name dialled the source");
}
