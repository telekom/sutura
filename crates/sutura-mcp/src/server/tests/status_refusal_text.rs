//! The sentence `describe_catalog_status` refuses an argument with names the tool and not the key.

use rmcp::ServiceError;
use sutura_app::Capability;

#[tokio::test]
async fn describe_catalog_status_says_it_takes_no_arguments_and_does_not_echo_the_key() {
    let client = super::connected(super::certified_service()).await;
    let error = client
        .call_tool(super::call(
            Capability::DescribeCatalogStatus.id(),
            &serde_json::json!({ "undeclared_key_9d1f": "orders" }),
        ))
        .await
        .expect_err("an undeclared argument is refused");
    drop(client.cancel().await);
    let ServiceError::McpError(data) = error else {
        panic!("expected a protocol error, got {error:?}");
    };
    assert_eq!(data.message, "this tool takes no arguments", "{data:?}");
    assert!(!data.message.contains("undeclared_key_9d1f"), "{data:?}");
}
