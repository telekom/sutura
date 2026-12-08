#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use sutura_catalog_datahub::DataHubCatalog;
    use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, ReadBounds};
    use sutura_catalog_datahub::{
        AspectReader as _,
        test_support::{FakeServer, Scripted},
    };
    use sutura_domain::identity::Secret;
    use sutura_domain::model::SourceName;
    use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};

    struct Harvested(sutura_catalog_datahub::document::Snapshot);
    impl sutura_catalog_datahub::AspectReader for Harvested {
        fn read(&self) -> Result<sutura_catalog_datahub::document::Snapshot, sutura_catalog_datahub::DataHubError> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn discovery_harvests_curated_metadata_and_native_types() {
        let entity = serde_json::json!({
            "urn": "urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.orders,DEV)",
            "schemaMetadata": { "value": { "fields": [{
                "fieldPath": "ordered_at", "nativeDataType": "TIMESTAMP", "description": "Ingested.",
                "globalTags": { "tags": [{ "tag": "urn:li:tag:pii" }, { "tag": "urn:li:tag:Data Class 1C" }] },
                "glossaryTerms": { "terms": [{ "urn": "urn:li:glossaryTerm:OrderNumber" }] }
            }, { "fieldPath": "bare_field" }] } },
            "datasetProperties": { "value": { "description": "Ingested dataset." } },
            "editableDatasetProperties": { "value": { "description": "Curated dataset." } },
            "editableSchemaMetadata": { "value": { "editableSchemaFieldInfo": [{
                "fieldPath": "ordered_at", "description": "Curated field.",
                "globalTags": { "tags": [{ "tag": "urn:li:tag:event-time" }] },
                "glossaryTerms": { "terms": [{ "urn": "urn:li:glossaryTerm:CuratedTerm" }] }
            }, {
                "fieldPath": "bare_field", "description": "Curated bare field.",
                "globalTags": { "tags": [{ "tag": "urn:li:tag:bare-tag" }] },
                "glossaryTerms": { "terms": [{ "urn": "urn:li:glossaryTerm:BareTerm" }] }
            }] } },
            "globalTags": { "value": { "tags": [{ "tag": "urn:li:tag:Class 1C" }] } },
            "glossaryTerms": { "value": { "terms": [{ "urn": "urn:li:glossaryTerm:Revenue" }] } },
            "ownership": { "value": { "owners": [
                { "owner": "urn:li:corpuser:analyst", "type": "DATAOWNER" },
                { "owner": "urn:li:corpGroup:analytics", "type": "STEWARD" }
            ] } }
        });
        let server = FakeServer::start(vec![
            Scripted::ok(&serde_json::json!({ "entities": [entity], "scrollId": null })),
            Scripted::ok(
                &serde_json::json!([{"urn":"urn:li:corpuser:analyst","corpUserInfo":{"value":{"displayName":"Analyst"}}}]),
            ),
            Scripted::ok(
                &serde_json::json!([{"urn":"urn:li:corpGroup:analytics","corpGroupInfo":{"value":{"displayName":"Analytics group"}}}]),
            ),
            Scripted::ok(&serde_json::json!({ "entities": [], "scrollId": null })),
            Scripted::ok(&serde_json::json!({ "entities": [], "scrollId": null })),
        ]);
        let reader = HttpAspectReader::new(
            Endpoint::parse(&server.endpoint()).expect("loopback endpoint parses"),
            String::from("sutura"),
            Secret::new(String::from("test-token")),
            ReadBounds::parse(30, 1 << 20).expect("read bounds parse"),
            None,
        );
        let snapshot = reader.read().expect("discovery aspect loads");
        let requests = server.finish();
        assert!(
            requests[1]
                .request_line()
                .starts_with("POST /openapi/v3/entity/corpuser/batchGet ")
        );
        assert!(requests[1].body().contains("corpUserInfo"));
        assert!(requests[1].body().contains("urn:li:corpuser:analyst"));
        assert!(
            requests[2]
                .request_line()
                .starts_with("POST /openapi/v3/entity/corpGroup/batchGet ")
        );
        assert!(requests[2].body().contains("corpGroupInfo"));
        let catalog = DataHubCatalog::new(
            SourceName::parse("metadata").expect("source parses"),
            DefinitionVersion::parse("test").expect("version parses"),
            BTreeMap::new(),
            Harvested(snapshot),
        )
        .with_metadata_only(true);
        let pinned = catalog.load().expect("metadata catalog loads");
        let model = pinned.definitions().models().values().next().expect("discovery model");
        let serialized = serde_json::to_value(model).expect("model serializes");
        let table = serde_json::to_value(model.table()).expect("table serializes");
        assert_eq!(model.description(), "Curated dataset.");
        assert_eq!(model.tags().collect::<Vec<_>>(), ["urn:li:tag:Class 1C"]);
        assert_eq!(serialized["terms"][0], "Revenue");
        assert_eq!(
            serialized["owners"],
            serde_json::json!(["analyst (Analyst) (DATAOWNER)", "analytics (Analytics group) (STEWARD)"])
        );
        let columns = table["metadata_columns"].as_array().expect("metadata columns serialize");
        let ordered_at = columns
            .iter()
            .find(|column| column["name"] == "ordered_at")
            .expect("ordered_at metadata");
        assert_eq!(ordered_at["data_type"], "TIMESTAMP");
        assert_eq!(ordered_at["description"], "Curated field.");
        assert_eq!(ordered_at["tags"], serde_json::json!(["pii", "Data Class 1C", "event-time"]));
        assert_eq!(ordered_at["terms"], serde_json::json!(["OrderNumber", "CuratedTerm"]));
        let bare = columns
            .iter()
            .find(|column| column["name"] == "bare_field")
            .expect("editable metadata on bare field");
        assert_eq!(bare["description"], "Curated bare field.");
        assert_eq!(bare["tags"], serde_json::json!(["bare-tag"]));
        assert_eq!(bare["terms"], serde_json::json!(["BareTerm"]));
    }

    fn ownership_page() -> serde_json::Value {
        serde_json::json!({"entities":[{
            "urn":"urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.orders,DEV)",
            "schemaMetadata":{"value":{"fields":[{"fieldPath":"ordered_at"}]}},
            "ownership":{"value":{"owners":[
                {"owner":"urn:li:corpuser:first","type":"DATAOWNER"},
                {"owner":"urn:li:corpuser:second","type":"STEWARD"},
                {"owner":"urn:li:corpGroup:analytics","type":"STEWARD"}
            ]}}
        }],"scrollId":null})
    }

    #[test]
    fn failed_profile_batch_keeps_urn_keys_and_other_profile_names() {
        let server = FakeServer::start(vec![
            Scripted::ok(&ownership_page()),
            Scripted::status(503, "unavailable"),
            Scripted::ok(
                &serde_json::json!([{"urn":"urn:li:corpGroup:analytics","corpGroupInfo":{"value":{"displayName":"Analytics group"}}}]),
            ),
            Scripted::ok(&serde_json::json!({"entities":[],"scrollId":null})),
            Scripted::ok(&serde_json::json!({"entities":[],"scrollId":null})),
        ]);
        let reader = HttpAspectReader::new(
            Endpoint::parse(&server.endpoint()).expect("loopback endpoint parses"),
            String::from("sutura"),
            Secret::new(String::from("test-token")),
            ReadBounds::parse(30, 1 << 20).expect("read bounds parse"),
            None,
        );
        let (snapshot, _) = reader
            .read_with_skips(false)
            .expect("profile failure keeps discovery available");
        let requests = server.finish();
        assert_eq!(
            snapshot.datasets()[0].owners(),
            [
                "first (DATAOWNER)",
                "second (STEWARD)",
                "analytics (Analytics group) (STEWARD)"
            ]
        );
        assert!(
            requests[1]
                .request_line()
                .starts_with("POST /openapi/v3/entity/corpuser/batchGet ")
        );
        assert!(
            requests[2]
                .request_line()
                .starts_with("POST /openapi/v3/entity/corpGroup/batchGet ")
        );
    }
}
