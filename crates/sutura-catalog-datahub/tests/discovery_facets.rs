#![forbid(unsafe_code)]

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{BufRead as _, Read as _, Write as _};
    use std::time::{Duration, Instant};

    use sutura_catalog_datahub::document::{DatasetAspect, DatasetFacets, ForeignKeyAspect, Snapshot};
    use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, ReadBounds};
    use sutura_catalog_datahub::{AspectReader, DataHubCatalog};
    use sutura_domain::identity::Secret;
    use sutura_domain::model::SourceName;
    use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};

    const ORDERS: &str = "urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.orders,DEV)";
    const CUSTOMERS: &str = "urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.customers,DEV)";

    struct Harvested(Snapshot);
    impl AspectReader for Harvested {
        fn read(&self) -> Result<Snapshot, sutura_catalog_datahub::DataHubError> {
            Ok(self.0.clone())
        }
    }

    fn schema_field(dataset: &str, path: &str) -> String {
        format!("urn:li:schemaField:({dataset},{path})")
    }

    fn dataset_page() -> serde_json::Value {
        serde_json::json!({"entities": [{
            "urn": ORDERS,
            "schemaMetadata": {"value": {
                "fields": [
                    {"fieldPath": "id", "nativeDataType": "BIGINT", "isPartOfKey": true, "nullable": false},
                    {"fieldPath": "customer_id", "nativeDataType": "BIGINT", "nullable": true},
                    {"fieldPath": "note", "nullable": true}
                ],
                "primaryKeys": ["customer_id", "no_such_column"],
                "foreignKeys": [
                    {
                        "name": "orders_customer",
                        "sourceFields": [schema_field(ORDERS, "customer_id")],
                        "foreignFields": [schema_field(CUSTOMERS, "id")],
                        "foreignDataset": CUSTOMERS
                    },
                    {
                        "name": "orders_unloaded",
                        "sourceFields": [schema_field(ORDERS, "note")],
                        "foreignFields": [schema_field("urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.absent,DEV)", "id")],
                        "foreignDataset": "urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.absent,DEV)"
                    }
                ]
            }},
            "domains": {"value": {"domains": ["urn:li:domain:finance"]}},
            "incidentsSummary": {"value": {"activeIncidentDetails": [
                {"urn": "urn:li:incident:a", "type": "FRESHNESS", "title": "free text that must never be served"},
                {"urn": "urn:li:incident:b", "type": "FRESHNESS"},
                {"urn": "urn:li:incident:c", "type": "SQL"},
                {"urn": "urn:li:incident:d", "type": "INVENTED_BY_THE_CATALOG"}
            ]}}
        }, {
            "urn": CUSTOMERS,
            "schemaMetadata": {"value": {"fields": [{"fieldPath": "id", "isPartOfKey": true, "nullable": false}]}},
            "domains": {"value": {"domains": ["urn:li:domain:unnamed"]}}
        }], "scrollId": null})
    }

    struct Stub {
        endpoint: String,
        requests: std::sync::mpsc::Receiver<Vec<String>>,
    }

    impl Stub {
        fn start(dataset_page: &serde_json::Value, domain_response: (u16, &serde_json::Value)) -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("loopback port binds");
            let endpoint = format!("http://{}", listener.local_addr().expect("listener has address"));
            listener.set_nonblocking(true).expect("listener is nonblocking");
            let dataset_page = dataset_page.to_string();
            let (domain_status, domains) = (domain_response.0, domain_response.1.to_string());
            let (sent, requests) = std::sync::mpsc::channel();
            drop(std::thread::spawn(move || {
                let mut seen = Vec::new();
                let mut gets = 0;
                let deadline = Instant::now() + Duration::from_secs(10);
                while gets < 3 && Instant::now() < deadline {
                    let stream = match listener.accept() {
                        Ok((stream, _)) => stream,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(2));
                            continue;
                        }
                        Err(_) => break,
                    };
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .expect("stub has a read timeout");
                    let mut reader = std::io::BufReader::new(stream);
                    let mut headers = (&mut reader).lines().map(|line| line.expect("stub request is readable"));
                    let request = headers.next().expect("request line is present");
                    let mut length = 0;
                    for header in headers.take_while(|line| !line.is_empty()) {
                        if let Some((name, value)) = header.split_once(':')
                            && name.eq_ignore_ascii_case("content-length")
                        {
                            length = value.trim().parse::<usize>().expect("request body length parses");
                        }
                    }
                    assert!(length <= 64 * 1024, "stub request body is bounded");
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).expect("stub request carries its body");
                    seen.push(format!("{request}\n{}", String::from_utf8_lossy(&body)));
                    let (status, response) = if request.starts_with("GET ") {
                        gets += 1;
                        let page = if request.starts_with("GET /openapi/v3/entity/dataset?") {
                            dataset_page.as_str()
                        } else {
                            r#"{"entities":[],"scrollId":null}"#
                        };
                        (200, page)
                    } else if request.starts_with("POST /openapi/v3/entity/domain/batchGet ") {
                        (domain_status, domains.as_str())
                    } else {
                        (404, "{}")
                    };
                    write!(
                        reader.get_mut(),
                        "HTTP/1.1 {status} x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                        response.len()
                    )
                    .expect("stub response is written");
                }
                drop(sent.send(seen));
            }));
            Self { endpoint, requests }
        }

        fn reader(&self) -> HttpAspectReader {
            HttpAspectReader::new(
                Endpoint::parse(&self.endpoint).expect("loopback endpoint parses"),
                String::from("sutura"),
                Secret::new(String::from("test-token")),
                ReadBounds::parse(30, 1 << 20).expect("read bounds parse"),
                None,
            )
        }

        fn finish(self) -> Vec<String> {
            self.requests
                .recv_timeout(Duration::from_secs(12))
                .unwrap_or_else(|_| panic!("stub did not finish"))
        }
    }

    fn load(snapshot: Snapshot) -> sutura_domain::pinned::PinnedDefinitions {
        DataHubCatalog::new(
            SourceName::parse("metadata").expect("source parses"),
            DefinitionVersion::parse("test").expect("version parses"),
            BTreeMap::new(),
            Harvested(snapshot),
        )
        .with_metadata_only(true)
        .load()
        .expect("metadata catalog loads")
    }

    fn serve(pinned: &sutura_domain::pinned::PinnedDefinitions, dataset: &str) -> (serde_json::Value, serde_json::Value) {
        let model = pinned
            .definitions()
            .models()
            .values()
            .find(|model| model.metadata_name().is_some_and(|name| name.as_str() == dataset))
            .expect("the dataset is a discovery model");
        (
            serde_json::to_value(model).expect("model serializes"),
            serde_json::to_value(model.table()).expect("table serializes"),
        )
    }

    fn column<'a>(table: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
        table["metadata_columns"]
            .as_array()
            .expect("metadata columns serialize")
            .iter()
            .find(|column| column["name"] == name)
            .expect("the column is served")
    }

    #[test]
    fn keys_nullability_domains_and_incidents_are_served() {
        let server = Stub::start(
            &dataset_page(),
            (
                200,
                &serde_json::json!([{"urn": "urn:li:domain:finance", "domainProperties": {"value": {"name": "Finance"}}}]),
            ),
        );
        let snapshot = server.reader().read().expect("facets load");
        let requests = server.finish();
        let pinned = load(snapshot);
        let (orders, orders_table) = serve(&pinned, "analytics.marts.orders");
        let (customers, _) = serve(&pinned, "analytics.marts.customers");

        let id = column(&orders_table, "id");
        assert_eq!(
            (id["primary_key"].as_bool(), id["nullable"].as_bool()),
            (Some(true), Some(false))
        );
        let customer_id = column(&orders_table, "customer_id");
        assert_eq!(
            (customer_id["primary_key"].as_bool(), customer_id["nullable"].as_bool()),
            (Some(true), Some(true))
        );
        let note = column(&orders_table, "note");
        assert_eq!((note.get("primary_key"), note["nullable"].as_bool()), (None, Some(true)));

        assert_eq!(orders["domains"], serde_json::json!(["Finance"]));
        assert_eq!(customers["domains"], serde_json::json!(["urn:li:domain:unnamed"]));
        assert_eq!(
            orders["active_incidents"],
            serde_json::json!([
                {"kind": "freshness", "count": 2},
                {"kind": "sql", "count": 1},
                {"kind": "other", "count": 1}
            ])
        );
        assert!(
            !orders.to_string().contains("free text"),
            "no incident text is served: {orders}"
        );
        let customers_name = pinned
            .definitions()
            .models()
            .values()
            .find(|model| {
                model
                    .metadata_name()
                    .is_some_and(|name| name.as_str() == "analytics.marts.customers")
            })
            .map(|model| model.name().as_str().to_owned())
            .expect("customers is a model");
        assert_eq!(
            orders["foreign_keys"],
            serde_json::json!([{"columns": ["customer_id"], "references": customers_name, "referenced_columns": ["id"]}])
        );

        let posts: Vec<_> = requests
            .iter()
            .filter(|request| request.starts_with("POST /openapi/v3/entity/domain/batchGet "))
            .collect();
        assert_eq!(posts.len(), 1);
        let (_, body) = posts[0].split_once('\n').expect("captured domain request body");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(body).expect("domain request parses"),
            serde_json::json!([
                {"urn": "urn:li:domain:finance", "domainProperties": {}},
                {"urn": "urn:li:domain:unnamed", "domainProperties": {}}
            ])
        );
    }

    #[test]
    fn a_failed_domain_lookup_serves_the_urn() {
        let server = Stub::start(&dataset_page(), (500, &serde_json::json!({"error": "unavailable"})));
        let (snapshot, _) = server
            .reader()
            .read_with_skips(false)
            .expect("a failed lookup keeps discovery");
        drop(server.finish());
        let (orders, _) = serve(&load(snapshot), "analytics.marts.orders");
        assert_eq!(orders["domains"], serde_json::json!(["urn:li:domain:finance"]));
    }

    #[test]
    fn switched_off_facets_are_neither_requested_nor_served() {
        let on = Stub::start(&dataset_page(), (200, &serde_json::json!([])));
        let on_snapshot = on.reader().read().expect("the default read loads");
        drop(on.finish());
        let (on_orders, _) = serve(&load(on_snapshot), "analytics.marts.orders");
        assert!(
            on_orders.get("domains").is_some() && on_orders.get("active_incidents").is_some(),
            "served while on: {on_orders}"
        );
        let server = Stub::start(&dataset_page(), (200, &serde_json::json!([])));
        let snapshot = server
            .reader()
            .with_domains(false)
            .with_incidents(false)
            .read()
            .expect("the switched-off read loads");
        let requests = server.finish();
        assert!(
            requests
                .iter()
                .all(|request| !request.contains("domains") && !request.contains("incidentsSummary")),
            "{requests:?}"
        );
        let (orders, _) = serve(&load(snapshot), "analytics.marts.orders");
        assert!(
            orders.get("domains").is_none() && orders.get("active_incidents").is_none(),
            "{orders}"
        );
    }

    #[test]
    fn a_foreign_key_to_a_dataset_that_is_not_loaded_is_dropped() {
        let absent = sutura_catalog_datahub::document::DatasetUrn::parse(
            "urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.absent,DEV)",
        )
        .expect("a dataset urn parses");
        let loaded = sutura_catalog_datahub::document::DatasetUrn::derive("dbt", "analytics.marts.customers");
        let orders = DatasetAspect::new(
            String::from("analytics.marts.orders"),
            String::from("dbt"),
            vec![String::from("customer_id")],
            String::new(),
        )
        .with_facets(DatasetFacets::default().with_foreign_keys(vec![
            ForeignKeyAspect::new(vec![String::from("customer_id")], loaded, vec![String::from("id")]),
            ForeignKeyAspect::new(vec![String::from("customer_id")], absent, vec![String::from("id")]),
        ]));
        let customers = DatasetAspect::new(
            String::from("analytics.marts.customers"),
            String::from("dbt"),
            vec![String::from("id")],
            String::new(),
        );
        let (served, _) = serve(
            &load(Snapshot::new(vec![orders, customers], Vec::new(), Vec::new())),
            "analytics.marts.orders",
        );
        let keys = served["foreign_keys"].as_array().expect("the resolvable key is served");
        assert_eq!(keys.len(), 1, "{served}");
        assert!(!served.to_string().contains("absent"), "{served}");
    }
}
