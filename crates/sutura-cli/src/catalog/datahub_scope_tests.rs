#![cfg(test)]

use super::super::{catalog_dataset_query, open_one_datahub_catalog};
use serde_json::{Value, json};
use sutura_catalog_datahub::test_support::{FakeServer, Scripted};
use sutura_config::{Environment, Settings, Sources};
use sutura_domain::pinned::SemanticCatalog as _;

const KEPT: &str = "urn:li:dataset:(urn:li:dataPlatform:postgres,fixture.db.public.orders,PROD)";
const OUTSIDE: &str = "urn:li:dataset:(urn:li:dataPlatform:postgres,other.db.public.orders,PROD)";

fn load_scoped_fixture(
    filter: &str,
    datasets: [&Value; 3],
    metric_page: &Value,
) -> (String, sutura_catalog_datahub::LoadReport, Option<String>) {
    let empty = json!({ "entities": [] });
    let server = FakeServer::start(vec![
        Scripted::ok(&json!({ "entities": datasets })),
        Scripted::ok(&empty),
        Scripted::ok(metric_page),
    ]);
    let token = std::env::temp_dir().join(format!(
        "sutura-datahub-scope-{}-{}",
        std::process::id(),
        server.addr().port()
    ));
    std::fs::write(&token, "fixture-token").expect("the test token file is writable");
    let overlay = format!(
        "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: catalog\n    kind: datahub\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         endpoint: {}\n    token_file: \"{}\"\n    metric_property: deployment_metric_document\n    metadata_only: true\n{filter}\n",
        server.endpoint(),
        token.display(),
    );
    let settings = Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay))
        .expect("a scoped metadata-only catalog parses without a source");
    let settings = settings.catalogs().each().next().expect("the catalog is declared");
    let query = catalog_dataset_query(settings, &[]).expect("the scoped query fits");
    let catalog = open_one_datahub_catalog(settings, None).expect("the reader opens");
    drop(std::fs::remove_file(token));
    let pinned = catalog.load().expect("an in-scope model loads");
    assert_eq!(pinned.definitions().models().len(), 1);
    let request = server.finish()[0].request_line().to_owned();
    (request, catalog.last_report().expect("load records its report"), query)
}

#[test]
fn metadata_only_scope_queries_the_indexed_instance_without_a_source() {
    let instance =
        |name| json!({"value": { "instance": format!("urn:li:dataPlatformInstance:(urn:li:dataPlatform:postgres,{name})") }});
    let kept = json!({
        "urn": KEPT,
        "dataPlatformInstance": instance("fixture"),
        "schemaMetadata": { "value": { "fields": [{ "fieldPath": "id" }] } }
    });
    let outside = json!({ "urn": OUTSIDE, "dataPlatformInstance": instance("other") });
    let (request, report, query) = load_scoped_fixture(
        "    platform_scope:\n      postgres: [fixture]\n      bigquery: []\n    environments: [PROD]",
        [&kept, &outside, &json!({"urn": "malformed"})],
        &sutura_catalog_datahub::test_support::metric_page(),
    );
    assert_eq!(
        query.as_deref(),
        Some(
            r"origin:PROD AND (platform:bigquery OR (platform:postgres AND platformInstance:urn\:li\:dataPlatformInstance\:\(urn\:li\:dataPlatform\:postgres,fixture\)))"
        )
    );
    assert!(
        request.contains("query=") && request.contains("platformInstance") && request.contains("aspects=dataPlatformInstance")
    );
    let counts = report.counts();
    assert_eq!(counts.get("out_of_scope"), Some(&1));
    assert_eq!(counts.get("metric_out_of_scope_model"), Some(&1));
    assert_eq!(
        counts.get("malformed_entity"),
        Some(&1),
        "only the entity with the invalid urn is malformed"
    );
}

#[test]
fn a_client_urn_prefix_excludes_a_dataset_before_its_schema_is_validated() {
    let kept = json!({
        "urn": KEPT,
        "schemaMetadata": { "value": { "fields": [{ "fieldPath": "id" }] } }
    });
    let outside = json!({ "urn": OUTSIDE });
    let (request, report, _) = load_scoped_fixture(
        "    urn_prefixes: ['urn:li:dataset:(urn:li:dataPlatform:postgres,fixture.']",
        [&kept, &outside, &json!({"urn": "malformed"})],
        &json!({"entities": []}),
    );
    assert!(!request.contains("query="), "arbitrary URN prefixes remain client-side");
    let counts = report.counts();
    assert_eq!(counts.get("out_of_scope"), Some(&1));
    assert_eq!(
        counts.get("malformed_entity"),
        Some(&1),
        "only the entity with the invalid urn is malformed"
    );
}
