#![forbid(unsafe_code)]
//! A dataset's `structuredProperties` aspect, read over HTTP and served as named, bounded values
//! under a deployment's allow and deny lists.

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::{Value, json};
    use sutura_catalog_datahub::AspectReader as _;
    use sutura_catalog_datahub::DataHubCatalog;
    use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, ReadBounds};
    use sutura_domain::catalog::{StructuredPropertyName, StructuredPropertyPolicy};
    use sutura_domain::identity::Secret;
    use sutura_domain::model::SourceName;
    use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};

    const GIT_PATH: &str = "git@example.com:team/contracts.git//orders/contract.yaml";
    const TRUNCATED: &str = " [truncated]";

    type Captured = std::sync::mpsc::Receiver<Vec<String>>;
    type Property = (String, Vec<String>);

    struct Harvested(sutura_catalog_datahub::document::Snapshot);

    impl sutura_catalog_datahub::AspectReader for Harvested {
        fn read(&self) -> Result<sutura_catalog_datahub::document::Snapshot, sutura_catalog_datahub::DataHubError> {
            Ok(self.0.clone())
        }
    }

    fn property(key: &str, value: &str) -> Value {
        json!({ "propertyUrn": format!("urn:li:structuredProperty:{key}"), "values": [{ "string": value }] })
    }

    fn contract_page() -> Value {
        let markdown = format!("# Contract\n{}", "x".repeat(6 * 1024));
        json!({ "entities": [{
            "urn": "urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.orders,DEV)",
            "schemaMetadata": { "value": { "fields": [{ "fieldPath": "ordered_at" }] } },
            "structuredProperties": { "value": { "properties": [
                property("io.contract.status", "ACTIVE"),
                property("io.contract.uuid", "5f0c2f0e-6a52-4b4e-9f64-0d1b5f3d9a11"),
                property("io.contract.gitPath", GIT_PATH),
                property("io.contract.markdown", &markdown),
            ] } },
        }], "scrollId": null })
    }

    fn definitions() -> Value {
        json!([
            { "urn": "urn:li:structuredProperty:io.contract.status", "propertyDefinition": { "value": {
                "qualifiedName": "io.contract.status", "displayName": "Contract status" } } },
            { "urn": "urn:li:structuredProperty:io.contract.uuid", "propertyDefinition": { "value": {
                "qualifiedName": "io.contract.uuid" } } },
            { "urn": "urn:li:structuredProperty:io.contract.gitPath", "propertyDefinition": { "value": {
                "qualifiedName": "io.contract.gitPath", "displayName": "Git location" } } },
            { "urn": "urn:li:structuredProperty:io.contract.markdown", "propertyDefinition": { "value": {
                "qualifiedName": "io.contract.markdown", "displayName": "Contract (markdown)" } } },
        ])
    }

    /// One dataset carrying `properties`, with the same schema and entity shape as `contract_page`.
    fn page_of(properties: &[Value]) -> Value {
        json!({ "entities": [{
            "urn": "urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.orders,DEV)",
            "schemaMetadata": { "value": { "fields": [{ "fieldPath": "ordered_at" }] } },
            "structuredProperties": { "value": { "properties": properties } },
        }], "scrollId": null })
    }

    /// Three properties keyed by opaque urns, so a list can match them only by their qualified name.
    /// The third has no definition row at all: the lookup answers it with a row that names nothing.
    fn keyed_page() -> Value {
        page_of(&[
            property("3f2a9c1e-0b7d-4c55-8a1e-9d2f6b7c4e10", "data-platform"),
            property("8e4b1d7a-2c9f-4e3b-b6d5-1a7f0c9e2b44", "gold"),
            property("c01e7a55-9d3b-4f6a-8e21-7b4d2a9f0c63", "hidden"),
        ])
    }

    fn keyed_definitions() -> Value {
        json!([
            { "urn": "urn:li:structuredProperty:3f2a9c1e-0b7d-4c55-8a1e-9d2f6b7c4e10", "propertyDefinition": { "value": {
                "qualifiedName": "io.contract.owner_team", "displayName": "Owner team" } } },
            { "urn": "urn:li:structuredProperty:8e4b1d7a-2c9f-4e3b-b6d5-1a7f0c9e2b44", "propertyDefinition": { "value": {
                "qualifiedName": "io.contract.tier", "displayName": "Tier" } } },
            { "urn": "urn:li:structuredProperty:c01e7a55-9d3b-4f6a-8e21-7b4d2a9f0c63" },
        ])
    }

    fn policy(allow: &[&str], deny: &[&str], value_bytes: usize, model_bytes: usize) -> StructuredPropertyPolicy {
        let names = |written: &[&str]| {
            written
                .iter()
                .map(|name| StructuredPropertyName::parse(name).expect("a test name parses"))
                .collect::<Vec<_>>()
        };
        StructuredPropertyPolicy::new(names(allow), names(deny), value_bytes, model_bytes).expect("a test policy is usable")
    }

    /// Reads one HTTP request whole: its head, then as many body bytes as `Content-Length` promises.
    fn read_request(stream: &mut std::net::TcpStream) -> (String, String) {
        use std::io::Read as _;

        let mut received = Vec::new();
        let mut chunk = [0_u8; 4096];
        loop {
            let count = stream.read(&mut chunk).expect("fixture request is readable");
            received.extend_from_slice(chunk.get(..count).unwrap_or_default());
            if let Some(end) = received.windows(4).position(|window| window == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(received.get(..end).unwrap_or_default()).into_owned();
                let length = head
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                    .map_or(0, |(_, value)| value.trim().parse::<usize>().expect("body length parses"));
                assert!(length <= 64 * 1024, "fixture request body is bounded");
                if received.len() >= end + 4 + length || count == 0 {
                    let body = String::from_utf8_lossy(received.get(end + 4..).unwrap_or_default()).into_owned();
                    return (head.lines().next().unwrap_or_default().to_owned(), body);
                }
            }
            assert!(count > 0, "fixture request ended before its head did");
        }
    }

    /// Serves one dataset page and answers the property definition batch with `lookup`.
    fn serve(page: &Value, lookup: (u16, Value)) -> (String, Captured) {
        use std::io::Write as _;

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("loopback port binds");
        let endpoint = format!("http://{}", listener.local_addr().expect("listener has address"));
        listener.set_nonblocking(true).expect("listener is nonblocking");
        let page = page.to_string();
        let (status, lookup) = lookup;
        let lookup = lookup.to_string();
        let (sent, requests) = std::sync::mpsc::channel();
        drop(std::thread::spawn(move || {
            let mut seen = Vec::new();
            let mut gets = 0;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while gets < 3 && std::time::Instant::now() < deadline {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                };
                stream.set_nonblocking(false).expect("accepted stream blocks");
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                    .expect("fixture has a read timeout");
                let (request, body) = read_request(&mut stream);
                let (code, response) = match request.split_whitespace().take(2).collect::<Vec<_>>().as_slice() {
                    ["GET", path] => {
                        gets += 1;
                        (
                            200,
                            if path.starts_with("/openapi/v3/entity/dataset?") {
                                page.as_str()
                            } else {
                                r#"{"entities":[],"scrollId":null}"#
                            },
                        )
                    }
                    ["POST", "/openapi/v3/entity/structuredproperty/batchGet"] => (status, lookup.as_str()),
                    _ => (404, "{}"),
                };
                write!(
                    stream,
                    "HTTP/1.1 {code} x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                )
                .expect("fixture response is written");
                seen.push(format!("{request}\n{body}"));
            }
            drop(sent.send(seen));
        }));
        (endpoint, requests)
    }

    struct Served {
        model: Value,
        requests: Vec<String>,
    }

    impl Served {
        fn properties(&self) -> Vec<Property> {
            self.model["structured_properties"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|property| {
                    let values = property["values"].as_array().expect("values serialize");
                    (
                        property["name"].as_str().expect("name serializes").to_owned(),
                        values
                            .iter()
                            .map(|value| value.as_str().expect("value is text").to_owned())
                            .collect(),
                    )
                })
                .collect()
        }

        fn names(&self) -> Vec<String> {
            self.properties().into_iter().map(|(name, _)| name).collect()
        }

        fn lookup_bodies(&self) -> Vec<Value> {
            self.requests
                .iter()
                .filter(|request| request.starts_with("POST /openapi/v3/entity/structuredproperty/batchGet "))
                .map(|request| {
                    let (_, body) = request.split_once('\n').expect("captured request body");
                    serde_json::from_str(body).expect("lookup body parses")
                })
                .collect()
        }
    }

    fn load(policy: Option<StructuredPropertyPolicy>, lookup: (u16, Value)) -> Served {
        load_page(&contract_page(), policy, lookup)
    }

    fn load_page(page: &Value, policy: Option<StructuredPropertyPolicy>, lookup: (u16, Value)) -> Served {
        let (endpoint, requests) = serve(page, lookup);
        let reader = HttpAspectReader::new(
            Endpoint::parse(&endpoint).expect("loopback endpoint parses"),
            String::from("sutura"),
            Secret::new(String::from("test-token")),
            ReadBounds::parse(30, 1 << 20).expect("read bounds parse"),
            None,
        )
        .with_structured_properties(policy);
        let snapshot = reader.read().expect("the dataset page loads");
        let requests = requests
            .recv_timeout(std::time::Duration::from_secs(12))
            .expect("fixture server finished");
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
        Served {
            model: serde_json::to_value(model).expect("model serializes"),
            requests,
        }
    }

    #[test]
    fn structured_properties_are_named_bounded_and_the_denied_one_is_removed() {
        let served = load(
            Some(policy(&[], &["io.contract.gitPath"], 1024, 8 * 1024)),
            (200, definitions()),
        );
        assert_eq!(served.names(), ["Contract status", "io.contract.uuid", "Contract (markdown)"]);
        let properties = served.properties();
        assert_eq!(properties[0].1, ["ACTIVE"]);
        assert_eq!(properties[1].1, ["5f0c2f0e-6a52-4b4e-9f64-0d1b5f3d9a11"]);
        let markdown = &properties[2].1[0];
        assert!(markdown.starts_with("# Contract\n"), "{markdown}");
        assert!(markdown.ends_with(TRUNCATED), "{markdown}");
        assert_eq!(markdown.len(), 1024);
        let serialized = served.model.to_string();
        assert!(!serialized.contains("contracts.git"), "{serialized}");
        assert!(!serialized.contains("Git location"), "{serialized}");
        let lookups = served.lookup_bodies();
        assert_eq!(lookups.len(), 1);
        assert_eq!(lookups[0].as_array().expect("lookup is a list").len(), 3, "{lookups:?}");
        assert!(!lookups[0].to_string().contains("gitPath"), "{lookups:?}");
    }

    #[test]
    fn without_a_deny_list_every_property_is_served_and_long_values_are_cut_at_the_default() {
        let served = load(Some(StructuredPropertyPolicy::default()), (200, definitions()));
        assert_eq!(
            served.names(),
            ["Contract status", "io.contract.uuid", "Git location", "Contract (markdown)"]
        );
        let properties = served.properties();
        assert_eq!(properties[2].1, [GIT_PATH]);
        let markdown = &properties[3].1[0];
        assert!(markdown.ends_with(TRUNCATED), "{markdown}");
        assert_eq!(markdown.len(), StructuredPropertyPolicy::DEFAULT_MAX_VALUE_BYTES);
    }

    #[test]
    fn a_deny_on_the_display_name_removes_the_property() {
        let served = load(Some(policy(&[], &["Git location"], 1024, 8 * 1024)), (200, definitions()));
        assert!(
            !served.names().contains(&String::from("Git location")),
            "{:?}",
            served.names()
        );
        assert!(!served.model.to_string().contains("contracts.git"));
        assert_eq!(served.names().len(), 3);
    }

    #[test]
    fn an_allow_list_serves_only_the_named_properties() {
        let served = load(
            Some(policy(&["io.contract.status"], &[], 1024, 8 * 1024)),
            (200, definitions()),
        );
        assert_eq!(served.names(), ["Contract status"]);
    }

    #[test]
    fn a_deny_wins_over_an_allow_of_the_same_property() {
        let served = load(
            Some(policy(
                &["io.contract.status", "io.contract.gitPath"],
                &["io.contract.gitPath"],
                1024,
                8 * 1024,
            )),
            (200, definitions()),
        );
        assert_eq!(served.names(), ["Contract status"]);
    }

    #[test]
    fn properties_whose_definitions_cannot_be_read_are_withheld_when_a_list_is_set() {
        let open = load(
            Some(StructuredPropertyPolicy::default()),
            (500, json!({ "error": "unavailable" })),
        );
        assert!(!open.names().is_empty(), "served while no list is set: {}", open.model);
        let served = load(
            Some(policy(&[], &["io.contract.other"], 1024, 8 * 1024)),
            (500, json!({ "error": "unavailable" })),
        );
        assert_eq!(served.names(), Vec::<String>::new());
        assert!(!served.model.to_string().contains("contracts.git"));
    }

    #[test]
    fn properties_whose_definitions_cannot_be_read_keep_their_urn_key_without_lists() {
        let served = load(
            Some(StructuredPropertyPolicy::default()),
            (500, json!({ "error": "unavailable" })),
        );
        assert_eq!(
            served.names(),
            [
                "io.contract.status",
                "io.contract.uuid",
                "io.contract.gitPath",
                "io.contract.markdown"
            ]
        );
    }

    #[test]
    fn the_model_cap_cuts_a_value_and_counts_the_properties_it_leaves_out() {
        let served = load(Some(policy(&[], &[], 64, 90)), (200, definitions()));
        let properties = served.properties();
        assert_eq!(properties.len(), 4, "{properties:?}");
        let path = &properties[2].1[0];
        assert!(path.ends_with(TRUNCATED), "{path}");
        assert_eq!(path.len(), 90 - "ACTIVE".len() - 36);
        assert_eq!(properties[3].0, "structured_properties");
        assert_eq!(
            properties[3].1,
            ["[truncated] 1 more structured properties omitted: model cap reached"]
        );
    }

    #[test]
    fn a_deny_on_a_qualified_name_removes_a_property_keyed_by_an_opaque_urn() {
        let served = load_page(
            &keyed_page(),
            Some(policy(&[], &["io.contract.owner_team"], 1024, 8 * 1024)),
            (200, keyed_definitions()),
        );
        assert_eq!(served.names(), ["Tier"], "{:?}", served.names());
        assert!(!served.model.to_string().contains("data-platform"), "{}", served.model);
    }

    #[test]
    fn an_allow_on_a_qualified_name_serves_a_property_keyed_by_an_opaque_urn() {
        let served = load_page(
            &keyed_page(),
            Some(policy(&["io.contract.owner_team"], &[], 1024, 8 * 1024)),
            (200, keyed_definitions()),
        );
        assert_eq!(served.names(), ["Owner team"], "{:?}", served.names());
    }

    #[test]
    fn a_property_whose_definition_names_nothing_is_withheld_only_when_a_list_is_set() {
        let withheld = load_page(
            &keyed_page(),
            Some(policy(&[], &["io.contract.other"], 1024, 8 * 1024)),
            (200, keyed_definitions()),
        );
        assert_eq!(withheld.names(), ["Owner team", "Tier"], "{:?}", withheld.names());
        assert!(!withheld.model.to_string().contains("hidden"), "{}", withheld.model);

        let unlisted = load_page(
            &keyed_page(),
            Some(StructuredPropertyPolicy::default()),
            (200, keyed_definitions()),
        );
        assert_eq!(
            unlisted.names(),
            ["Owner team", "Tier", "c01e7a55-9d3b-4f6a-8e21-7b4d2a9f0c63"],
            "{:?}",
            unlisted.names()
        );
    }

    #[test]
    fn a_property_with_many_values_is_bounded_by_the_model_cap_not_by_its_count() {
        let values = (0..40)
            .map(|index| json!({ "string": format!("{index:02}{}", "v".repeat(58)) }))
            .collect::<Vec<_>>();
        let page = page_of(&[json!({ "propertyUrn": "urn:li:structuredProperty:io.contract.tags", "values": values })]);
        let definitions = json!([{ "urn": "urn:li:structuredProperty:io.contract.tags", "propertyDefinition": { "value": {
            "qualifiedName": "io.contract.tags", "displayName": "Tags" } } }]);
        let served = load_page(&page, Some(policy(&[], &[], 64, 100)), (200, definitions));
        let properties = served.properties();
        assert_eq!(properties.len(), 1, "{properties:?}");
        let served_values = &properties[0].1;
        assert_eq!(served_values.len(), 3, "{served_values:?}");
        assert_eq!(served_values[0].len(), 60);
        assert_eq!(served_values[1].len(), 40);
        assert!(served_values[1].ends_with(TRUNCATED), "{served_values:?}");
        assert_eq!(served_values[2], "[truncated] 38 more values omitted: model cap reached");
    }

    #[test]
    fn the_aspect_is_not_requested_unless_a_policy_is_set() {
        let enabled = load(Some(StructuredPropertyPolicy::default()), (200, definitions()));
        assert!(!enabled.names().is_empty(), "served once a policy is set: {}", enabled.model);
        let served = load(None, (200, definitions()));
        assert!(served.model.get("structured_properties").is_none(), "{}", served.model);
        assert_eq!(served.lookup_bodies(), Vec::<Value>::new());
        assert!(
            served
                .requests
                .iter()
                .filter(|request| request.starts_with("GET /openapi/v3/entity/dataset?"))
                .all(|request| !request.contains("structuredProperties")),
            "{:?}",
            served.requests
        );
    }
}
