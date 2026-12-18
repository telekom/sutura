//! What a failed catalog search logs: the cause chain for a failure that is the deployment's, and
//! nothing for a request the caller can correct.

use rmcp::ServiceError;
use sutura_app::catalog_search::SearchError;
use sutura_app::catalog_search_cursor::CursorError;
use sutura_config::{LogFilter, LogFormat, ServiceName, TelemetrySettings};

use super::{call, connected};
use crate::testing;

/// `search_catalog` against a service whose search fails as `error` says: whether the call came back
/// as a protocol error, and what was logged.
fn searched(error: fn() -> SearchError) -> (bool, String) {
    let capture = sutura_runtime::testing::Capture::new();
    let telemetry = TelemetrySettings::new(
        ServiceName::parse("sutura-test").expect("a test service name is a name"),
        LogFilter::parse("info").expect("a test directive is a directive"),
        LogFormat::Bunyan,
        true,
    );
    let subscriber =
        sutura_runtime::telemetry::subscriber(&telemetry, capture.clone()).expect("a valid directive builds a subscriber");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the test runtime builds");
    let protocol_error = tracing::subscriber::with_default(subscriber, || {
        runtime.block_on(async {
            let client = connected(testing::FailingSurface::failing_search(error)).await;
            let answered = client
                .call_tool(call("search_catalog", &serde_json::json!({"limit": 10})))
                .await;
            drop(client.cancel().await);
            matches!(answered, Err(ServiceError::McpError(_)))
        })
    });
    (protocol_error, capture.contents())
}

#[test]
fn an_internal_search_failure_logs_the_cause_behind_it() {
    let (protocol_error, rendered) = searched(|| SearchError::Cursor(CursorError::Entropy(getrandom::Error::UNSUPPORTED)));
    assert!(!protocol_error, "an internal failure is a tool result");
    let logged = rendered
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|line| {
            line["msg"]
                .as_str()
                .is_some_and(|msg| msg.contains("the catalog search could not answer"))
        })
        .unwrap_or_else(|| panic!("the failure was not logged: {rendered}"));
    let deepest = getrandom::Error::UNSUPPORTED.to_string();
    assert!(
        logged["causes"].as_str().is_some_and(|causes| causes.contains(&deepest)),
        "the chain behind the error was not logged: {logged}"
    );
}

#[test]
fn a_search_request_the_caller_can_correct_logs_no_error_on_mcp() {
    let (protocol_error, rendered) = searched(|| SearchError::InvalidRequest);
    assert!(protocol_error, "a correctable request is a protocol error");
    assert!(!rendered.contains("could not answer"), "{rendered}");
}
