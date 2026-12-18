//! `describe_catalog_status` takes no arguments: one the schema does not declare is refused, not
//! dropped, and the empty object still answers.

use rmcp::ServiceError;
use rmcp::model::ErrorCode;
use sutura_app::Capability;

#[tokio::test]
async fn describe_catalog_status_refuses_an_argument_it_does_not_declare() {
    let client = super::connected(super::certified_service()).await;
    let error = client
        .call_tool(super::call(
            Capability::DescribeCatalogStatus.id(),
            &serde_json::json!({ "model": "orders" }),
        ))
        .await
        .expect_err("an undeclared argument is refused, not ignored");
    let ServiceError::McpError(data) = error else {
        panic!("expected a protocol error, got {error:?}");
    };
    assert_eq!(data.code, ErrorCode::INVALID_PARAMS, "{data:?}");
    let answered = client
        .call_tool(super::call(Capability::DescribeCatalogStatus.id(), &serde_json::json!({})))
        .await
        .expect("the empty arguments object is answered");
    assert_ne!(answered.is_error, Some(true), "{answered:?}");
    drop(client.cancel().await);
}
