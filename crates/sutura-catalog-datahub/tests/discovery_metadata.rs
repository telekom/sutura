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
        });
        let server = FakeServer::start(vec![
            Scripted::ok(&serde_json::json!({ "entities": [entity], "scrollId": null })),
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
        assert_eq!(requests.len(), 3);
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

    struct RoutedProfileServer {
        endpoint: String,
        requests: std::sync::mpsc::Receiver<Vec<String>>,
    }

    impl RoutedProfileServer {
        fn start() -> Self {
            use std::net::TcpListener;
            use std::sync::mpsc::channel;
            use std::thread;
            use std::time::{Duration, Instant};

            let listener = TcpListener::bind("127.0.0.1:0").expect("loopback port binds");
            let endpoint = format!("http://{}", listener.local_addr().expect("listener has address"));
            listener.set_nonblocking(true).expect("listener is nonblocking");
            let (sent, requests) = channel();
            drop(thread::spawn(move || {
                let mut seen = Vec::new();
                let mut gets = 0;
                let deadline = Instant::now() + Duration::from_secs(10);
                while gets < 3 && Instant::now() < deadline {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            drop(stream.set_read_timeout(Some(Duration::from_secs(3))));
                            let mut reader = std::io::BufReader::new(&mut stream);
                            let mut line = String::new();
                            if std::io::BufRead::read_line(&mut reader, &mut line).is_err() || line.is_empty() {
                                break;
                            }
                            let request_line = line.trim_end().to_owned();
                            let mut content_length = 0;
                            loop {
                                line.clear();
                                if std::io::BufRead::read_line(&mut reader, &mut line).is_err() || line.is_empty() {
                                    break;
                                }
                                if line == "\r\n" || line == "\n" {
                                    break;
                                }
                                if let Some(length) = line
                                    .to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|length| length.trim().parse::<usize>().ok())
                                {
                                    content_length = length;
                                }
                            }
                            if content_length > 64 * 1024 {
                                break;
                            }
                            let mut request_body = vec![0; content_length];
                            if std::io::Read::read_exact(&mut reader, &mut request_body).is_err() {
                                break;
                            }
                            seen.push(request_line.clone());
                            let (status, response) = if request_line.starts_with("GET /openapi/v3/entity/dataset?") {
                                gets += 1;
                                (200, ownership_page())
                            } else if request_line.starts_with("GET ") {
                                gets += 1;
                                (200, serde_json::json!({"entities": [], "scrollId": null}))
                            } else if request_line.starts_with("POST /openapi/v3/entity/corpuser/batchGet ") {
                                (503, serde_json::json!({"error": "unavailable"}))
                            } else if request_line.starts_with("POST /openapi/v3/entity/corpGroup/batchGet ") {
                                (
                                    200,
                                    serde_json::json!([{"urn":"urn:li:corpGroup:analytics","corpGroupInfo":{"value":{"displayName":"Analytics group"}}}]),
                                )
                            } else {
                                (404, serde_json::json!({"error": "unexpected request"}))
                            };
                            let response = response.to_string();
                            let head = format!(
                                "HTTP/1.1 {status} x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                response.len()
                            );
                            let stream = reader.get_mut();
                            drop(std::io::Write::write_all(stream, head.as_bytes()));
                            drop(std::io::Write::write_all(stream, response.as_bytes()));
                            drop(std::io::Write::flush(stream));
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(2)),
                        Err(_) => break,
                    }
                }
                drop(sent.send(seen));
            }));
            Self { endpoint, requests }
        }

        fn endpoint(&self) -> &str {
            &self.endpoint
        }

        fn finish(self) -> Vec<String> {
            self.requests
                .recv_timeout(std::time::Duration::from_secs(12))
                .unwrap_or_else(|_| panic!("routed profile server did not finish"))
        }
    }

    #[test]
    fn failed_profile_batch_keeps_urn_keys_and_other_profile_names() {
        let server = RoutedProfileServer::start();
        let reader = HttpAspectReader::new(
            Endpoint::parse(server.endpoint()).expect("loopback endpoint parses"),
            String::from("sutura"),
            Secret::new(String::from("test-token")),
            ReadBounds::parse(30, 1 << 20).expect("read bounds parse"),
            None,
        );
        let (snapshot, _) = reader
            .read_with_skips(false)
            .expect("profile failure keeps discovery available");
        let requests = server.finish();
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
        assert_eq!(
            serialized["owners"],
            serde_json::json!([
                "first (DATAOWNER)",
                "second (STEWARD)",
                "analytics (Analytics group) (STEWARD)"
            ])
        );
        assert!(
            requests
                .iter()
                .any(|line| line.starts_with("POST /openapi/v3/entity/corpuser/batchGet "))
        );
        assert!(
            requests
                .iter()
                .any(|line| line.starts_with("POST /openapi/v3/entity/corpGroup/batchGet "))
        );
    }
}
