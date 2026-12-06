//! A served `DataHub` model over PostgreSQL, including exact planned reads of unbounded `NUMERIC` and `UUID`.

use std::path::PathBuf;
use sutura_catalog_datahub::test_support::{FakeServer, Scripted};
use sutura_domain::model::SourceName;
use sutura_exec_postgres::adbc::{Channel, FixtureAdmin, PostgresDriver};
use sutura_exec_postgres::fixture::FixtureCredential;
use sutura_tls::Anchors;

use crate::harness::{
    LOOPBACK, SINGLE_USER, TOKEN, VERSION, config_path, derived_beside, load_into_tier, source_entry, try_start_configured, v1,
};

const CASE: &str = "postgres-datahub-planned-types";

fn answers(table: &str) -> Vec<Scripted> {
    let dataset = serde_json::json!({
        "entities": [{
            "urn": format!("urn:li:dataset:(urn:li:dataPlatform:postgres,public.{table},PROD)"),
            "schemaMetadata": {"value": {"fields": [
                {"fieldPath": "whole", "nativeDataType": "NUMERIC"},
                {"fieldPath": "precise", "nativeDataType": "NUMERIC"},
                {"fieldPath": "integer_value", "nativeDataType": "BIGINT"},
                {"fieldPath": "identifier", "nativeDataType": "UUID"}
            ]}},
            "datasetProperties": {"value": {"description": "Exact PostgreSQL type fixture."}}
        }]
    });
    let empty = serde_json::json!({"entities": []});
    [
        Scripted::ok(&dataset),
        Scripted::ok(&empty),
        Scripted::ok(&empty),
        Scripted::ok(&dataset),
        Scripted::ok(&empty),
        Scripted::ok(&empty),
    ]
    .into()
}

#[test]
fn served_datahub_run_sql_reads_integral_and_high_precision_numeric_and_uuid_exactly() {
    let Some(loaded) = load_into_tier(CASE, "fixture") else {
        return;
    };
    let table = format!("planned_types_{}", std::process::id());
    let fixture_source = SourceName::parse("fixture").expect("fixture source is valid");
    let credential = FixtureCredential::from_env().unwrap_or_else(|cause| panic!("{cause}"));
    let anchors = Anchors::Bundle(PathBuf::from(&loaded.anchor));
    let conninfo = credential
        .conninfo(&fixture_source, "127.0.0.1", loaded.port, Channel::Verified(&anchors))
        .expect("the fixture tier connection is valid");
    let driver = PostgresDriver::from_host().expect("the provisioned tier has its driver");
    let mut admin = FixtureAdmin::open(&driver, &conninfo).expect("the fixture tier accepts an admin connection");
    admin
        .run(&format!(
            "DROP TABLE IF EXISTS public.{table}; CREATE TABLE public.{table} (whole NUMERIC, precise NUMERIC, integer_value BIGINT, identifier UUID); \
             INSERT INTO public.{table} VALUES (1::NUMERIC, '12345678901234567890123456789012345678901234567890.0000000001'::NUMERIC, \
             1, '00112233-4455-6677-8899-aabbccddeeff'::UUID)"
        ))
        .expect("the exact-value table is created and populated");

    let endpoint = FakeServer::start(answers(&table));
    let config_dir = config_path(CASE);
    let token_file = derived_beside(&config_dir).join("datahub-token");
    std::fs::create_dir_all(token_file.parent().expect("the token has a parent"))
        .expect("the derived fixture directory is creatable");
    std::fs::write(&token_file, "fixture-token\n").expect("the DataHub token fixture is writable");
    let sources = source_entry(
        "pg",
        loaded.port,
        &loaded.database,
        &loaded.user,
        &loaded.password_file,
        &loaded.anchor,
    )
    .replace(
        "    posture: \"shared-service-user\"",
        "    unbounded_number: \"utf8\"\n    posture: \"shared-service-user\"",
    );
    let settings = format!(
        concat!(
            "server:\n{loopback}security:\n{single_user}  access_token: \"{token}\"\n",
            "telemetry:\n  format: \"bunyan\"\n",
            "catalogs:\n  - name: \"catalog\"\n    kind: \"datahub\"\n    dir: \"/unused\"\n    data_dir: \"/unused\"\n",
            "    version: \"{version}\"\n    endpoint: \"{endpoint}\"\n    token_file: \"{token_file}\"\n",
            "    metric_property: \"deployment_metric_document\"\n    platforms:\n      postgres: \"pg\"\n",
            "sources:\n{sources}tools:\n  run_sql:\n    enabled: true\n    sources: [\"pg\"]\n",
        ),
        loopback = LOOPBACK,
        single_user = SINGLE_USER,
        token = TOKEN,
        version = VERSION,
        endpoint = endpoint.endpoint(),
        token_file = token_file.display(),
        sources = sources,
    );
    let served = try_start_configured(CASE, &settings)
        .unwrap_or_else(|log| panic!("the opted-in PostgreSQL catalog should start: {}", log.join("\n")));
    let reply = served.post(
        &v1(sutura_http::constants::base_paths::RUN_SQL),
        Some(TOKEN),
        &serde_json::json!({"statement": format!("select whole, precise, identifier from public.{table}")}).to_string(),
    );
    assert_eq!(reply.status, 200, "{}", reply.body);
    let body = reply.json();
    assert_eq!(body["outcome"], "raw_rows", "{}", reply.body);
    assert_eq!(body["columns"], serde_json::json!(["whole", "precise", "identifier"]));
    assert_eq!(
        body["rows"],
        serde_json::json!([[
            "1",
            "12345678901234567890123456789012345678901234567890.0000000001",
            "00112233-4455-6677-8899-aabbccddeeff"
        ]]),
        "{}",
        reply.body
    );
    let aggregate = served.post(
        &v1(sutura_http::constants::base_paths::RUN_SQL),
        Some(TOKEN),
        &serde_json::json!({"statement": format!("select sum(integer_value) as integer_sum from public.{table}")}).to_string(),
    );
    assert_eq!(aggregate.status, 200, "{}", aggregate.body);
    assert_eq!(aggregate.json()["rows"], serde_json::json!([["1"]]));
    assert!(
        served
            .startup
            .iter()
            .all(|line| !line.contains("models excluded from planned run_sql"))
    );
    admin
        .run(&format!("DROP TABLE public.{table}"))
        .expect("the fixture table is removed");
}
