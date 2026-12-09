#![forbid(unsafe_code)]
//! A view's subtypes, view properties, custom properties and container chain, read through the real
//! [`HttpAspectReader`] against a loopback server that routes by path and request body.
#![cfg(feature = "http")]

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::{BufRead as _, Read as _, Write as _};
    use std::time::Duration;
    use sutura_catalog_datahub::AspectReader as _;
    use sutura_catalog_datahub::DataHubCatalog;
    use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, ReadBounds};
    use sutura_domain::catalog::{ViewDefinitionCap, ViewFacetPolicy};
    use sutura_domain::identity::Secret;
    use sutura_domain::model::SourceName;
    use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};

    const VIEW_SQL: &str = "select id from sales.orders";

    struct Harvested(sutura_catalog_datahub::document::Snapshot);
    impl sutura_catalog_datahub::AspectReader for Harvested {
        fn read(&self) -> Result<sutura_catalog_datahub::document::Snapshot, sutura_catalog_datahub::DataHubError> {
            Ok(self.0.clone())
        }
    }

    fn view_page() -> serde_json::Value {
        serde_json::json!({"entities":[{
            "urn":"urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.orders_v,DEV)",
            "schemaMetadata":{"value":{"fields":[{"fieldPath":"id"}]}},
            "subTypes":{"value":{"typeNames":["View"]}},
            "viewProperties":{"value":{"materialized":false,"viewLogic":VIEW_SQL,"viewLanguage":"SQL"}},
            "datasetProperties":{"value":{"customProperties":{"is_view":"True","view_definition":VIEW_SQL}}},
            "container":{"value":{"container":"urn:li:container:schema"}}
        }],"scrollId":null})
    }

    type Requests = std::sync::mpsc::Receiver<Vec<String>>;

    struct Route {
        path: &'static str,
        body_has: &'static str,
        status: u16,
        response: serde_json::Value,
    }

    fn container_routes() -> Vec<Route> {
        vec![
            Route {
                path: "POST /openapi/v3/entity/container/batchGet ",
                body_has: "containerProperties",
                status: 200,
                response: serde_json::json!([
                    {"urn":"urn:li:container:schema","containerProperties":{"value":{"name":"marts","description":"The mart schema."}}},
                    {"urn":"urn:li:container:db","containerProperties":{"value":{"name":"analytics"}}}
                ]),
            },
            Route {
                path: "POST /openapi/v3/entity/container/batchGet ",
                body_has: "\"container\":{}",
                status: 200,
                response: serde_json::json!([
                    {"urn":"urn:li:container:schema","container":{"value":{"container":"urn:li:container:db"}}}
                ]),
            },
        ]
    }

    fn unavailable_container_routes() -> Vec<Route> {
        ["containerProperties", "\"container\":{}"]
            .into_iter()
            .map(|body_has| Route {
                path: "POST /openapi/v3/entity/container/batchGet ",
                body_has,
                status: 503,
                response: serde_json::json!({"error":"unavailable"}),
            })
            .collect()
    }

    /// The request line and the body of the one request waiting on `stream`.
    fn read_request(stream: std::net::TcpStream) -> (std::io::BufReader<std::net::TcpStream>, String, String) {
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .expect("fixture has a read timeout");
        let mut reader = std::io::BufReader::new(stream);
        let mut request = String::new();
        reader.read_line(&mut request).expect("request line is readable");
        let mut length = 0;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).expect("header is readable");
            let header = header.trim_end().to_ascii_lowercase();
            if header.is_empty() {
                break;
            }
            if let Some(value) = header.strip_prefix("content-length:") {
                length = value.trim().parse::<usize>().expect("request body length parses");
            }
        }
        assert!(length <= 64 * 1024, "fixture request body is bounded");
        let mut body = vec![0; length];
        reader.read_exact(&mut body).expect("fixture request carries its body");
        (
            reader,
            request.trim_end().to_owned(),
            String::from_utf8_lossy(&body).into_owned(),
        )
    }

    /// Answers each request from the first route whose path and body match; ends after the third
    /// scroll `GET` (datasets, relationships, metrics) and hands back every request it saw.
    fn serve(dataset: &serde_json::Value, routes: Vec<Route>) -> (String, Requests) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("loopback port binds");
        let endpoint = format!("http://{}", listener.local_addr().expect("listener has address"));
        let dataset = dataset.to_string();
        let (sent, requests) = std::sync::mpsc::channel();
        drop(std::thread::spawn(move || {
            let mut seen = Vec::new();
            let mut gets = 0;
            for stream in listener.incoming() {
                let (mut reader, request, body) = read_request(stream.expect("the reader connects"));
                let (status, response) = if request.starts_with("GET /openapi/v3/entity/dataset?") {
                    gets += 1;
                    (200, dataset.clone())
                } else if request.starts_with("GET ") {
                    gets += 1;
                    (200, String::from(r#"{"entities":[],"scrollId":null}"#))
                } else if let Some(route) = routes
                    .iter()
                    .find(|route| request.starts_with(route.path) && body.contains(route.body_has))
                {
                    (route.status, route.response.to_string())
                } else {
                    (404, String::from("{}"))
                };
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 {status} x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                )
                .expect("fixture response is written");
                seen.push(format!("{request}\n{body}"));
                if gets == 3 {
                    break;
                }
            }
            drop(sent.send(seen));
        }));
        (endpoint, requests)
    }

    /// The one served model, and every request the reader made.
    fn load(routes: Vec<Route>, policy: Option<ViewFacetPolicy>) -> (serde_json::Value, Vec<String>) {
        let (endpoint, requests) = serve(&view_page(), routes);
        let reader = HttpAspectReader::new(
            Endpoint::parse(&endpoint).expect("loopback endpoint parses"),
            String::from("sutura"),
            Secret::new(String::from("test-token")),
            ReadBounds::parse(30, 1 << 20).expect("read bounds parse"),
            None,
        );
        let reader = match policy {
            Some(policy) => reader.with_view_facets(policy),
            None => reader,
        };
        let snapshot = reader.read().expect("the view dataset loads");
        let requests = requests
            .recv_timeout(Duration::from_secs(12))
            .unwrap_or_else(|_| panic!("the stub server did not finish"));
        let pinned = DataHubCatalog::new(
            SourceName::parse("metadata").expect("source parses"),
            DefinitionVersion::parse("test").expect("version parses"),
            BTreeMap::new(),
            Harvested(snapshot),
        )
        .with_metadata_only(true)
        .load()
        .expect("metadata catalog loads");
        let model = pinned.definitions().models().values().next().expect("discovery model");
        (serde_json::to_value(model).expect("model serializes"), requests)
    }

    fn posts(requests: &[String]) -> usize {
        requests.iter().filter(|line| line.starts_with("POST ")).count()
    }

    #[test]
    fn a_view_dataset_serves_subtypes_view_properties_custom_properties_and_the_container_chain() {
        let (model, requests) = load(container_routes(), None);
        assert_eq!(model["subtypes"], serde_json::json!(["View"]));
        assert_eq!(
            model["view"],
            serde_json::json!({"language":"SQL","materialized":false,"definition":{"text":VIEW_SQL}})
        );
        assert_eq!(
            model["custom_properties"],
            serde_json::json!({"is_view":"True","view_definition":VIEW_SQL})
        );
        assert_eq!(
            model["containers"],
            serde_json::json!([
                {"urn":"urn:li:container:db","name":"analytics"},
                {"urn":"urn:li:container:schema","name":"marts","description":"The mart schema."}
            ])
        );
        assert_eq!(
            posts(&requests),
            4,
            "two levels, each asked for name and parent: {requests:?}"
        );
    }

    #[test]
    fn a_view_definition_over_the_cap_is_cut_and_marked_never_dropped_silently() {
        let policy = ViewFacetPolicy::new(Some(ViewDefinitionCap::parse(16).expect("cap parses")), true, false);
        let (model, _) = load(Vec::new(), Some(policy));
        assert_eq!(
            model["view"]["definition"],
            serde_json::json!({"text":"select id from s... [truncated: 11 bytes omitted]","omitted_bytes":11})
        );
    }

    #[test]
    fn view_definitions_off_keeps_the_kind_and_withholds_the_text_in_both_places_it_arrives() {
        let (model, _) = load(container_routes(), Some(ViewFacetPolicy::new(None, true, true)));
        assert_eq!(model["subtypes"], serde_json::json!(["View"]));
        assert_eq!(model["view"], serde_json::json!({"language":"SQL","materialized":false}));
        assert_eq!(model["custom_properties"], serde_json::json!({"is_view":"True"}));
        assert!(!model.to_string().contains(VIEW_SQL), "{model}");
    }

    #[test]
    fn custom_properties_and_containers_off_are_neither_requested_nor_served() {
        let (on, on_requests) = load(container_routes(), None);
        assert!(
            on.get("custom_properties").is_some() && on.get("containers").is_some() && posts(&on_requests) > 0,
            "the facets are served while on: {on}"
        );
        let (model, requests) = load(container_routes(), Some(ViewFacetPolicy::new(None, false, false)));
        assert!(
            model.get("custom_properties").is_none() && model.get("containers").is_none(),
            "{model}"
        );
        assert_eq!(posts(&requests), 0, "{requests:?}");
        assert!(
            !requests
                .iter()
                .any(|line| line.starts_with("GET ") && line.contains("container")),
            "{requests:?}"
        );
    }

    #[test]
    fn an_unresolvable_container_is_named_by_its_urn() {
        let (model, requests) = load(unavailable_container_routes(), None);
        assert_eq!(
            model["containers"],
            serde_json::json!([{"urn":"urn:li:container:schema","name":"urn:li:container:schema"}])
        );
        assert_eq!(posts(&requests), 2, "{requests:?}");
    }
}
