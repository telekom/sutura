use std::path::PathBuf;

use serde_json::{Value, json};
use sutura_catalog_datahub::test_support::{FakeServer, Scripted};

use crate::harness::{LOOPBACK, SINGLE_USER, TOKEN, VERSION, example_database, start_configured, v1};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entropy_serves_a_certified_metric_over_the_bound_database() {
        let case = "entropy-certified";
        let database = example_database(case);
        let endpoint = std::env::var("SUTURA_ENTROPY_TEST_ENDPOINT").ok();
        let key_file = std::env::var("SUTURA_ENTROPY_TEST_KEY_FILE").ok();
        assert_eq!(endpoint.is_some(), key_file.is_some(), "set both Entropy test settings");
        let (endpoint, key_file, fixture_server) = match (endpoint, key_file) {
            (Some(endpoint), Some(key_file)) => {
                sutura_http_client::Endpoint::parse(&endpoint).expect("valid Entropy endpoint");
                let key_file = PathBuf::from(key_file);
                assert!(key_file.is_file(), "Entropy API key file must exist");
                (endpoint, key_file, None)
            }
            (None, None) => {
                let key_file = database.with_extension("key");
                std::fs::write(&key_file, "fixture-api-key\n").expect("write fixture key");
                let index = json!([{"id":"subscriptions"}]);
                let product: Value =
                    serde_json::from_str(include_str!("../fixtures/entropy/product.json")).expect("valid product fixture");
                let contract: Value =
                    serde_json::from_str(include_str!("../fixtures/entropy/contract.json")).expect("valid contract fixture");
                let standalone: Value = serde_json::from_str(include_str!("../fixtures/entropy/standalone-contract.json"))
                    .expect("valid standalone contract fixture");
                let contract_index = json!([contract, standalone]);
                let fixture_server = FakeServer::start(
                    [
                        Scripted::ok(&index),
                        Scripted::ok(&product),
                        Scripted::ok(&contract),
                        Scripted::ok(&contract_index),
                        Scripted::ok(&index),
                        Scripted::ok(&product),
                        Scripted::ok(&contract),
                        Scripted::ok(&contract_index),
                    ]
                    .into_iter()
                    .collect(),
                );
                (fixture_server.endpoint(), key_file, Some(fixture_server))
            }
            (Some(_), None) | (None, Some(_)) => panic!("set both Entropy test settings"),
        };
        let settings = format!(
            r#"server:
{LOOPBACK}security:
{SINGLE_USER}  access_token: "{TOKEN}"
telemetry:
  format: bunyan
catalogs:
  - name: entropy
    kind: entropy
    version: "{VERSION}"
    audience: open
    endpoint: "{endpoint}"
    api_key_file: "{}"
    metric_property: sutura_metrics
    bindings:
      - match: {{ type: duckdb, database: warehouse }}
        source: warehouse
prompt:
  list_physical_schema: true
sources:
  warehouse:
    kind: duckdb
    database_file: "{}"
    posture: shared-service-user
"#,
            key_file.display(),
            database.display()
        );
        let deployment = start_configured(case, &settings);
        let reply = deployment.post(
            &v1(sutura_http::constants::base_paths::QUERY),
            Some(TOKEN),
            &json!({"metrics":["recurring_revenue"],"grain":"month",
                "range":{"start":"2026-06-01","end":"2026-07-01"}})
            .to_string(),
        );
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(reply.json()["rows"], json!([["2026-06-01", "202121"]]));
        let metadata = deployment.get(
            &format!("{}?model=standalone_orders", v1(sutura_http::constants::base_paths::CATALOG)),
            Some(TOKEN),
        );
        assert_eq!(metadata.status, 200, "{}", metadata.body);
        assert_eq!(metadata.json()["discovery_model"]["dataset"], "standalone_orders");
        assert_eq!(metadata.json()["discovery_model"]["columns"][0]["name"], "order_id");
        if let Some(fixture_server) = fixture_server {
            let requests = fixture_server.finish();
            assert_eq!(requests.len(), 8);
        }
    }
}
