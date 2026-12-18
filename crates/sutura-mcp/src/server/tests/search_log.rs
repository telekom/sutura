//! A catalog search the service cannot answer leaves a log line naming why, and the tool result says
//! only that it failed.

use sutura_config::{LogFilter, LogFormat, ServiceName, TelemetrySettings};

use super::{call, connected};
use crate::testing;

#[test]
fn a_search_the_service_cannot_answer_is_logged_and_its_cause_stays_out_of_the_result() {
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

    let result = tracing::subscriber::with_default(subscriber, || {
        runtime.block_on(async {
            let client = connected(testing::FailingSurface::new()).await;
            let result = client
                .call_tool(call("search_catalog", &serde_json::json!({"limit": 10})))
                .await
                .expect("a failed search is a tool result");
            drop(client.cancel().await);
            result
        })
    });

    assert_eq!(result.is_error, Some(true));
    let rendered = capture.contents();
    assert!(
        rendered.contains("the catalog search could not answer") && rendered.contains("catalog search is unavailable"),
        "{rendered}"
    );
    assert!(!super::text_of(&result).contains("catalog search is unavailable"));
}
