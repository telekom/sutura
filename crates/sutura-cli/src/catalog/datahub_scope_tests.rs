#![cfg(test)]

use super::super::datahub::{catalog_dataset_query, open_one_datahub_catalog};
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

#[test]
fn an_opted_in_bigquery_database_keeps_long_physical_names() {
    let table = "fct_customer_lifetime_value_after_discounts_and_returns_by_reporting_month";
    let column = "customer_lifetime_value_after_discounts_and_returns_in_reporting_currency";
    let dataset = json!({
        "urn": format!("urn:li:dataset:(urn:li:dataPlatform:bigquery,example-project.sales.{table},PROD)"),
        "schemaMetadata": { "value": { "fields": [{ "fieldPath": column }, { "fieldPath": "order_date" }] } }
    });
    let empty = json!({ "entities": [] });
    let mut metrics = sutura_catalog_datahub::test_support::metric_page();
    let property = &mut metrics["entities"][0]["structuredProperties"]["value"]["properties"][0]["values"][0]["string"];
    let sutura = property.as_str().expect("the fixture metric carries structured content");
    let mut sutura: Value = serde_json::from_str(sutura).expect("the fixture metric content is JSON");
    sutura["model"] = json!(sutura_catalog_datahub::model_name(
        "bigquery",
        &format!("example-project.sales.{table}")
    ));
    sutura["measure"]["simple"]["column"] = json!(column);
    sutura["required_filters"] = json!([]);
    sutura["dimensions"] = json!([]);
    *property = json!(serde_json::to_string(&sutura).expect("the updated metric content serializes"));
    let server = FakeServer::start(vec![
        Scripted::ok(&json!({ "entities": [dataset] })),
        Scripted::ok(&empty),
        Scripted::ok(&metrics),
    ]);
    let token = std::env::temp_dir().join(format!(
        "sutura-datahub-bound-{}-{}",
        std::process::id(),
        server.addr().port()
    ));
    std::fs::write(&token, "fixture-token").expect("the test token file is writable");
    let overlay = format!(
        "security:\n  identity: single-user\n  single_user_because: a test\n\
         sources:\n  warehouse:\n    posture: shared-service-user\n    kind: bigquery\n    \
         max_bytes_billed: 1073741824\n    billing:\n      service_account_project: example-project\n\
         catalogs:\n  - name: catalog\n    kind: datahub\n    dir: catalog\n    data_dir: data\n    \
         version: test-1\n    endpoint: {}\n    token_file: \"{}\"\n    metric_property: deployment_metric_document\n    \
         metadata_only: true\n    database_sources:\n      example-project.sales: warehouse\n",
        server.endpoint(),
        token.display(),
    );
    let settings = Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay))
        .expect("an explicitly bound BigQuery database parses");
    let settings = settings.catalogs().each().next().expect("the catalog is declared");
    let catalog = open_one_datahub_catalog(settings, None).expect("the reader opens");
    drop(std::fs::remove_file(token));
    let pinned = catalog.load().expect("the catalog loads");
    drop(server.finish());
    let model = pinned
        .definitions()
        .models()
        .values()
        .next()
        .expect("the bound dataset is retained");
    assert_eq!(
        model.source().map(sutura_domain::model::SourceName::as_str),
        Some("warehouse")
    );
    let path = model
        .table()
        .as_qualified()
        .expect("the bound dataset has its executable path");
    assert_eq!(path.name().as_str(), table);
    assert!(model.columns().any(|entry| entry.name().as_str() == column));

    let question = sutura_domain::query::Query::single(
        sutura_domain::model::MetricName::parse("revenue").expect("the metric is named"),
        sutura_domain::model::Grain::Month,
        sutura_domain::calendar::TimeRange::new(
            sutura_domain::calendar::Date::parse("2026-06-01").expect("the range start is a date"),
            sutura_domain::calendar::Date::parse("2026-07-01").expect("the range end is a date"),
        )
        .expect("the fixture range is ordered"),
        Vec::new(),
        Vec::new(),
    );
    let compiled = sutura_semantic::compile(
        &question,
        &sutura_domain::pinned::view::ScopedView::everything(&pinned),
        sutura_domain::plan::Ceilings::DEFAULT,
    )
    .expect("the bound long column survives the semantic query path");
    let sutura_semantic::Compiled::Planned { plan } = compiled else {
        panic!("the bound BigQuery question should plan, got {compiled:?}");
    };
    let sql = sutura_sql::generate(&plan, sutura_sql::Dialect::BigQuery).expect("the plan renders as GoogleSQL");
    assert!(sql.sql().contains(table), "the rendered statement keeps the long table name");
    assert!(
        sql.sql().contains(column),
        "the rendered statement keeps the long column name"
    );
}

fn load_with_source_owner_fixture(
    datasets: &[Value],
    relationships: &Value,
    content: &Value,
) -> sutura_domain::catalog::Definitions {
    let dataset_page = json!({ "entities": datasets });
    let mut metrics = sutura_catalog_datahub::test_support::metric_page();
    let property = &mut metrics["entities"][0]["structuredProperties"]["value"]["properties"][0]["values"][0]["string"];
    *property = json!(serde_json::to_string(content).expect("the metric content serializes"));
    let server = FakeServer::start(vec![
        Scripted::ok(&dataset_page),
        Scripted::ok(relationships),
        Scripted::ok(&metrics),
    ]);
    let token = std::env::temp_dir().join(format!(
        "sutura-datahub-owner-{}-{}",
        std::process::id(),
        server.addr().port()
    ));
    std::fs::write(&token, "fixture-token").expect("the test token file is writable");
    let overlay = format!(
        r#"security:
  identity: single-user
  single_user_because: a test
sources:
  bigquery_source:
    kind: bigquery
    posture: shared-service-user
    max_bytes_billed: 1073741824
    billing:
      service_account_project: example-project
  postgres_source:
    kind: postgres
    host: 127.0.0.1
    port: 5432
    database: example
    user: example
    password_file: "{token_path}"
    transport_mode: plaintext
    posture: shared-service-user
catalogs:
  - name: catalog
    kind: datahub
    dir: catalog
    data_dir: data
    version: test-1
    endpoint: {endpoint}
    token_file: "{token_path}"
    metric_property: deployment_metric_document
    platforms:
      bigquery: bigquery_source
      postgres: postgres_source
"#,
        endpoint = server.endpoint(),
        token_path = token.display(),
    );
    let settings = Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay))
        .expect("the two bound source kinds parse");
    let settings = settings.catalogs().each().next().expect("the catalog is declared");
    let catalog = open_one_datahub_catalog(settings, None).expect("the reader opens");
    drop(std::fs::remove_file(token));
    let definitions = catalog
        .load()
        .expect("the owner-specific identifiers load")
        .definitions()
        .clone();
    drop(server.finish());
    definitions
}

fn dataset_entity(platform: &str, table: &str, columns: &[&str]) -> Value {
    json!({
        "urn": format!("urn:li:dataset:(urn:li:dataPlatform:{platform},{table},PROD)"),
        "schemaMetadata": { "value": { "fields": columns.iter().map(|column| json!({ "fieldPath": column })).collect::<Vec<_>>() } }
    })
}

fn metric_content(model: &str, measure: &Value, dimensions: &Value) -> Value {
    json!({
        "model": model,
        "measure": measure,
        "time_column": "order_date",
        "grains": ["month"],
        "required_filters": [],
        "dimensions": dimensions,
    })
}

#[test]
fn an_explicit_term_model_owns_its_measure_column_limit() {
    let wide = "customer_lifetime_value_after_discounts_and_returns_in_reporting_currency";
    let datasets = [
        dataset_entity("postgres", "orders", &["amount_cents", "order_date"]),
        dataset_entity("bigquery", "customers", &[wide]),
    ];
    let measure = json!({ "simple": { "aggregate": "sum", "column": wide, "model": "bigquery__customers" } });
    let dimensions = json!([]);
    let content = metric_content("postgres__orders", &measure, &dimensions);
    let relationship_page = json!({ "entities": [] });
    let definitions = load_with_source_owner_fixture(&datasets, &relationship_page, &content);
    let metric = definitions
        .metric(&sutura_domain::model::MetricName::parse("revenue").expect("metric name"))
        .expect("the metric is kept");
    assert_eq!(metric.measure().expect("measure is certified").columns()[0].as_str(), wide);
}

#[test]
fn each_relationship_key_uses_its_endpoint_source_limit() {
    let wide = "customer_lifetime_value_after_discounts_and_returns_in_reporting_currency";
    let bigquery_urn = "urn:li:dataset:(urn:li:dataPlatform:bigquery,customers,PROD)";
    let postgres_urn = "urn:li:dataset:(urn:li:dataPlatform:postgres,orders,PROD)";
    let datasets = [
        dataset_entity("postgres", "orders", &["customer_id", "order_date"]),
        dataset_entity("bigquery", "customers", &["customer_id", wide]),
    ];
    let relationship = |name: &str, from: &str, from_column: &str, to: &str, to_column: &str| {
        json!({
            "urn": format!("urn:li:semanticModel:(urn:li:dataPlatform:postgres,PROD,{name})"),
            "semanticModelInfo": { "value": { "name": name, "relationships": [{
                "name": name,
                "from": from,
                "fromColumns": [from_column],
                "to": to,
                "toColumns": [to_column],
                "cardinality": "ONE_ONE"
            }] } }
        })
    };
    let relationship_page = json!({ "entities": [
        relationship("bq_to_pg", bigquery_urn, wide, postgres_urn, "customer_id"),
        relationship("pg_to_bq", postgres_urn, "customer_id", bigquery_urn, wide),
    ] });
    let measure = json!({ "simple": { "aggregate": "count", "column": "customer_id" } });
    let dimensions = json!([]);
    let content = metric_content("postgres__orders", &measure, &dimensions);
    let definitions = load_with_source_owner_fixture(&datasets, &relationship_page, &content);
    assert_eq!(definitions.relationships().len(), 2);
}

#[test]
fn a_dimension_column_uses_the_final_via_targets_source_limit() {
    let wide = "customer_lifetime_value_after_discounts_and_returns_in_reporting_currency";
    let bigquery_urn = "urn:li:dataset:(urn:li:dataPlatform:bigquery,customers,PROD)";
    let postgres_urn = "urn:li:dataset:(urn:li:dataPlatform:postgres,orders,PROD)";
    let datasets = [
        dataset_entity("postgres", "orders", &["amount_cents", "order_date", "customer_id"]),
        dataset_entity("bigquery", "customers", &["customer_id", wide]),
    ];
    let relationships = json!({ "entities": [{
        "urn": "urn:li:semanticModel:(urn:li:dataPlatform:postgres,PROD,orders_to_customer)",
        "semanticModelInfo": { "value": { "name": "orders_to_customer", "relationships": [{
            "name": "orders_to_customer",
            "from": postgres_urn,
            "fromColumns": ["customer_id"],
            "to": bigquery_urn,
            "toColumns": ["customer_id"],
            "cardinality": "N_ONE"
        }] } }
    }] });
    let measure = json!({ "simple": { "aggregate": "sum", "column": "amount_cents" } });
    let dimensions = json!([{ "name": "lifetime_value", "column": wide, "via": "orders_to_customer" }]);
    let content = metric_content("postgres__orders", &measure, &dimensions);
    let definitions = load_with_source_owner_fixture(&datasets, &relationships, &content);
    let metric = definitions
        .metric(&sutura_domain::model::MetricName::parse("revenue").expect("metric name"))
        .expect("the metric is kept");
    assert_eq!(
        metric
            .dimensions()
            .values()
            .next()
            .expect("the dimension is kept")
            .column()
            .as_str(),
        wide
    );
}
