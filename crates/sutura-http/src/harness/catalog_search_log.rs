//! A catalog search the service cannot answer leaves a log line naming why, and the body says only
//! that search is unavailable.

use super::fixtures::{app, captured, settings};
use super::*;

#[test]
fn a_search_the_service_cannot_answer_is_logged_and_its_cause_stays_out_of_the_body() {
    let app = app(settings(Environment::Development, ""));
    let (status, body, rendered) = captured(
        sutura_config::LogFormat::Bunyan,
        &app,
        request("POST", "/v1/catalog/search", None, Body::from(r#"{"limit":10}"#)),
    );
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert!(
        rendered.contains("the catalog search could not answer") && rendered.contains("catalog search is unavailable"),
        "{rendered}"
    );
    assert!(!body.contains("catalog search is unavailable"), "{body}");
}
