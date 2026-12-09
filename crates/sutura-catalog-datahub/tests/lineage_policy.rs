#![forbid(unsafe_code)]
//! What a deployment may switch off, and what a malformed `upstreamLineage` or `siblings` edge costs:
//! the policy and refusal cells for `github.com/telekom/sutura#2203`.
#![cfg(all(test, feature = "http", feature = "fake"))]

#[cfg(test)]
mod tests {
    use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, HttpReaderError, ReadBounds};
    use sutura_catalog_datahub::test_support::{CapturedAuthorizations, FakeServer, Scripted};
    use sutura_catalog_datahub::{AspectReader as _, DataHubError, ElementPath, SkipReason};
    use sutura_domain::identity::Secret;

    const ORDERS: &str = "urn:li:dataset:(urn:li:dataPlatform:dbt,analytics.marts.orders,PROD)";
    const RAW_ORDERS: &str = "urn:li:dataset:(urn:li:dataPlatform:bigquery,proj.sales.raw_orders,PROD)";
    const UPSTREAMS: &str = "upstreamLineage.value.upstreams[]";
    const FINE_GRAINED: &str = "upstreamLineage.value.fineGrainedLineages[]";

    fn reader(server: &FakeServer) -> HttpAspectReader {
        HttpAspectReader::new(
            Endpoint::parse(&server.endpoint()).expect("loopback endpoint parses"),
            String::from("sutura"),
            Secret::new(String::from("test-token")),
            ReadBounds::parse(30, 1 << 20).expect("read bounds parse"),
            None,
        )
    }

    fn page(upstreams: &serde_json::Value, fine_grained: &serde_json::Value) -> serde_json::Value {
        serde_json::json!({"entities": [{
            "urn": ORDERS,
            "schemaMetadata": {"value": {"fields": [{"fieldPath": "order_id"}]}},
            "upstreamLineage": {"value": {"upstreams": upstreams, "fineGrainedLineages": fine_grained}},
            "siblings": {"value": {"primary": false, "siblings": []}},
        }], "scrollId": null})
    }

    fn well_formed() -> serde_json::Value {
        page(
            &serde_json::json!([{"dataset": RAW_ORDERS, "type": "COPY"}]),
            &serde_json::json!([]),
        )
    }

    fn three_pages(dataset: &serde_json::Value) -> Vec<Scripted> {
        let empty = serde_json::json!({"entities": [], "scrollId": null});
        vec![Scripted::ok(dataset), Scripted::ok(&empty), Scripted::ok(&empty)]
    }

    fn dataset_request(requests: &CapturedAuthorizations) -> &str {
        requests
            .iter()
            .find(|request| request.request_line().contains("/entity/dataset"))
            .expect("the dataset page was requested")
            .request_line()
    }

    #[test]
    fn a_deployment_can_switch_lineage_and_siblings_off_independently() {
        for (lineage, siblings) in [(true, true), (true, false), (false, true), (false, false)] {
            let server = FakeServer::start(three_pages(&well_formed()));
            let snapshot = reader(&server)
                .with_links(lineage, siblings)
                .read()
                .expect("the dataset page reads");
            let requests = server.finish();
            let request = dataset_request(&requests);
            assert_eq!(request.contains("aspects=upstreamLineage"), lineage, "{request}");
            assert_eq!(request.contains("aspects=siblings"), siblings, "{request}");
            let dataset = snapshot.datasets().first().expect("one dataset");
            assert_eq!(
                dataset.lineage().upstreams().len(),
                usize::from(lineage),
                "{lineage} {siblings}"
            );
        }
    }

    #[test]
    fn a_malformed_edge_is_skipped_and_reported_and_the_rest_is_kept() {
        let page = page(
            &serde_json::json!([
                {"dataset": "not-a-urn", "type": "COPY"},
                {"dataset": RAW_ORDERS, "type": "MIRROR"},
                {"dataset": RAW_ORDERS, "type": "VIEW"},
            ]),
            &serde_json::json!([
                {"downstreams": [format!("urn:li:schemaField:({ORDERS},order_id)")], "upstreams": [], "confidenceScore": 7.0},
                {"downstreams": [format!("urn:li:schemaField:({RAW_ORDERS},id)")], "upstreams": []},
                {"downstreams": [format!("urn:li:schemaField:({ORDERS},order_id)")], "upstreams": []},
            ]),
        );
        let server = FakeServer::start(three_pages(&page));
        let (snapshot, skips) = reader(&server)
            .read_with_skips(false)
            .expect("a malformed edge does not refuse the read");
        drop(server.finish());

        let dataset = snapshot.datasets().first().expect("the dataset is kept");
        assert_eq!(dataset.lineage().upstreams().len(), 1);
        assert_eq!(dataset.lineage().columns().len(), 1);
        let elements: Vec<_> = skips.iter().map(|skip| skip.element().map(ElementPath::as_str)).collect();
        assert_eq!(
            elements,
            [Some(UPSTREAMS), Some(UPSTREAMS), Some(FINE_GRAINED), Some(FINE_GRAINED)]
        );
        assert!(
            skips
                .iter()
                .all(|skip| matches!(skip.reason(), SkipReason::MalformedEntity { entity: "dataset", .. })),
            "{skips:?}"
        );
    }

    #[test]
    fn strict_refuses_a_malformed_edge_by_name() {
        let page = page(
            &serde_json::json!([{"dataset": RAW_ORDERS, "type": "MIRROR"}]),
            &serde_json::json!([]),
        );
        let server = FakeServer::start(vec![Scripted::ok(&page)]);
        let error = reader(&server)
            .read_with_skips(true)
            .expect_err("strict refuses a lineage edge of an unknown kind");
        drop(server.finish());
        let DataHubError::Read { cause } = &error else {
            panic!("a reader failure reaches the catalog as DataHubError::Read: {error}");
        };
        let cause = cause
            .downcast_ref::<HttpReaderError>()
            .unwrap_or_else(|| panic!("the cause is this reader's own error: {cause}"));
        assert!(
            matches!(
                cause,
                HttpReaderError::UnexpectedShape {
                    entity: "dataset",
                    field: UPSTREAMS,
                    ..
                }
            ),
            "{cause}"
        );
    }
}
