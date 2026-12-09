#![forbid(unsafe_code)]
//! `upstreamLineage` and `siblings` reach the served model: the reproducer for
//! `github.com/telekom/sutura#2203`, over a real loopback `DataHub` stub.
#![cfg(all(test, feature = "http", feature = "fake"))]

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sutura_catalog_datahub::DataHubCatalog;
    use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, ReadBounds};
    use sutura_catalog_datahub::test_support::{FakeServer, Scripted};
    use sutura_domain::identity::Secret;
    use sutura_domain::model::SourceName;
    use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};

    const ORDERS_DBT: &str = "urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.orders,PROD)";
    const ORDERS_WAREHOUSE: &str = "urn:li:dataset:(urn:li:dataPlatform:bigquery,analytics.marts.orders,PROD)";
    const RAW_ORDERS: &str = "urn:li:dataset:(urn:li:dataPlatform:bigquery,proj.sales.raw_orders,PROD)";

    fn dataset_page() -> serde_json::Value {
        serde_json::json!({"entities": [
            {
                "urn": ORDERS_DBT,
                "schemaMetadata": {"value": {"fields": [{"fieldPath": "order_id"}]}},
                "upstreamLineage": {"value": {
                    "upstreams": [{"dataset": RAW_ORDERS, "type": "TRANSFORMED"}],
                    "fineGrainedLineages": [{
                        "upstreamType": "FIELD_SET",
                        "upstreams": [format!("urn:li:schemaField:({RAW_ORDERS},id)")],
                        "downstreamType": "FIELD",
                        "downstreams": [format!("urn:li:schemaField:({ORDERS_DBT},order_id)")],
                        "confidenceScore": 0.9,
                    }],
                }},
                "siblings": {"value": {"primary": true, "siblings": [ORDERS_WAREHOUSE]}},
            },
            {
                "urn": ORDERS_WAREHOUSE,
                "schemaMetadata": {"value": {"fields": [{"fieldPath": "order_id"}]}},
                "siblings": {"value": {"primary": false, "siblings": [ORDERS_DBT]}},
            },
        ], "scrollId": null})
    }

    fn served(server: &FakeServer) -> sutura_domain::pinned::PinnedDefinitions {
        let reader = HttpAspectReader::new(
            Endpoint::parse(&server.endpoint()).expect("loopback endpoint parses"),
            String::from("sutura"),
            Secret::new(String::from("test-token")),
            ReadBounds::parse(30, 1 << 20).expect("read bounds parse"),
            None,
        );
        DataHubCatalog::new(
            SourceName::parse("metadata").expect("source parses"),
            DefinitionVersion::parse("test").expect("version parses"),
            BTreeMap::new(),
            reader,
        )
        .with_metadata_only(true)
        .load()
        .expect("metadata catalog loads")
    }

    fn model_json(pinned: &sutura_domain::pinned::PinnedDefinitions, name: &str) -> serde_json::Value {
        let model = pinned
            .definitions()
            .models()
            .values()
            .find(|model| model.name().as_str() == name)
            .expect("the dataset is a loaded model");
        serde_json::to_value(model).expect("model serializes")
    }

    #[test]
    fn a_dataset_serves_its_upstream_lineage_and_siblings() {
        let empty = serde_json::json!({"entities": [], "scrollId": null});
        let server = FakeServer::start(vec![
            Scripted::ok(&dataset_page()),
            Scripted::ok(&empty),
            Scripted::ok(&empty),
        ]);
        let pinned = served(&server);
        drop(server.finish());

        let orders = model_json(&pinned, "dbt__analytics__marts__orders");
        assert_eq!(
            orders["lineage"]["upstreams"],
            serde_json::json!([{"model": "bigquery__proj__sales__raw_orders", "kind": "transformed"}]),
            "{orders}"
        );
        assert_eq!(
            orders["lineage"]["columns"],
            serde_json::json!([{
                "downstreams": ["order_id"],
                "upstreams": [{"model": "bigquery__proj__sales__raw_orders", "column": "id"}],
                "confidence": 0.9,
            }]),
            "{orders}"
        );
        assert_eq!(
            orders["siblings"],
            serde_json::json!({
                "primary": true,
                "members": [{"model": "bigquery__analytics__marts__orders", "platform": "bigquery"}],
            }),
            "{orders}"
        );

        let warehouse = model_json(&pinned, "bigquery__analytics__marts__orders");
        assert_eq!(
            warehouse["siblings"],
            serde_json::json!({
                "primary": false,
                "members": [{"model": "dbt__analytics__marts__orders", "platform": "dbt"}],
            }),
            "{warehouse}"
        );
        assert!(warehouse.get("lineage").is_none(), "{warehouse}");
    }
}
