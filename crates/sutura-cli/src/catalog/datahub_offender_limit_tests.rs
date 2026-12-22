//! `catalogs.<name>.offenders_per_reason`, from the settings key through the open path to the
//! load report, the startup log and the merged status.

#![cfg(test)]

use super::super::open_one_datahub_catalog;
use serde_json::{Value, json};
use sutura_catalog_datahub::test_support::{FakeServer, Scripted, dataset_page, metric_page, relationship_page};
use sutura_catalog_datahub::{DataHubCatalog, http::HttpAspectReader};
use sutura_config::{Environment, Settings, Sources};
use sutura_domain::pinned::{CatalogLoadStatus, SemanticCatalog as _};

const REASON: &str = "invalid_column";

/// The recorded dataset page with `bad` more columns on `orders`, each one an unusable identifier,
/// and `scoped_out` more datasets in the `DEV` environment.
fn dataset_with(bad: usize, scoped_out: usize) -> Value {
    let mut page = dataset_page();
    let entities = page["entities"].as_array_mut().expect("the recorded page lists its entities");
    entities.extend((0..scoped_out).map(|index| {
        json!({
            "urn": format!("urn:li:dataset:(urn:li:dataPlatform:bigquery,dev_{index},DEV)"),
            "schemaMetadata": { "value": { "fields": [{ "fieldPath": "id" }] } },
        })
    }));
    let fields = page["entities"][0]["schemaMetadata"]["value"]["fields"]
        .as_array_mut()
        .expect("the recorded dataset carries its fields");
    fields.extend((0..bad).map(|index| json!({ "fieldPath": format!("bad\"col {index}") })));
    page
}

fn overlay(extra_keys: &str, endpoint: &str, token: &std::path::Path) -> String {
    format!(
        "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: catalog\n    kind: datahub\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         endpoint: {endpoint}\n    token_file: \"{}\"\n    metric_property: deployment_metric_document\n    {extra_keys}\n",
        token.display(),
    )
}

/// Opens the catalog `extra_keys` declares, over a fake whose `orders` dataset has `bad` unusable
/// columns.
fn open(extra_keys: &str, bad: usize) -> (DataHubCatalog<HttpAspectReader>, FakeServer) {
    open_with_scoped_out(extra_keys, bad, 0)
}

fn open_with_scoped_out(extra_keys: &str, bad: usize, scoped_out: usize) -> (DataHubCatalog<HttpAspectReader>, FakeServer) {
    let server = FakeServer::start(vec![
        Scripted::ok(&dataset_with(bad, scoped_out)),
        Scripted::ok(&relationship_page()),
        Scripted::ok(&metric_page()),
    ]);
    let token = std::env::temp_dir().join(format!(
        "sutura-datahub-offender-{}-{}",
        std::process::id(),
        server.addr().port()
    ));
    std::fs::write(&token, "fixture-token").expect("the test token file is writable");
    let overlay = overlay(extra_keys, &server.endpoint(), &token);
    let settings =
        Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay)).expect("the catalog settings parse");
    let settings = settings.catalogs().each().next().expect("the catalog is declared");
    let catalog = open_one_datahub_catalog(settings, None).expect("the reader opens");
    drop(std::fs::remove_file(token));
    (catalog, server)
}

fn load_logging(catalog: &DataHubCatalog<HttpAspectReader>) -> String {
    let sink = sutura_runtime::testing::Capture::new();
    let telemetry = sutura_config::TelemetrySettings::new(
        sutura_config::ServiceName::parse("sutura-test").expect("a test service name is a name"),
        sutura_config::LogFilter::parse("info").expect("a test directive is a directive"),
        sutura_config::LogFormat::Bunyan,
        true,
    );
    let subscriber =
        sutura_runtime::telemetry::subscriber(&telemetry, sink.clone()).expect("a valid directive builds a subscriber");
    tracing::subscriber::with_default(subscriber, || {
        catalog.load().expect("the bad columns are left out and the rest loads");
    });
    sink.contents()
}

/// The `offenders` list of the startup line in `log`.
fn startup_offenders(log: &str) -> Vec<String> {
    let line = log
        .lines()
        .find(|line| line.contains("DataHub catalog loaded with skipped elements"))
        .expect("the load logs a startup line");
    let parsed: Value = serde_json::from_str(line).expect("the captured line is one JSON object");
    serde_json::from_str(parsed["offenders"].as_str().expect("a string field")).expect("valid JSON")
}

fn kept(catalog: &DataHubCatalog<HttpAspectReader>) -> usize {
    catalog
        .last_report()
        .expect("the load reports")
        .skips()
        .iter()
        .filter(|skip| skip.reason().code() == REASON)
        .count()
}

#[test]
fn the_declared_limit_sets_the_examples_kept_per_reason_and_the_more_mark() {
    let (catalog, server) = open("strict: false", 40);
    let log = load_logging(&catalog);
    assert_eq!(kept(&catalog), 5, "without the key five examples are kept");
    assert_eq!(catalog.last_report().map(|report| report.len()), Some(40));
    let offenders = startup_offenders(&log);
    assert_eq!(offenders.len(), 6, "{offenders:?}");
    assert_eq!(offenders.last().map(String::as_str), Some("+35 more invalid_column"));
    drop(server.finish());

    let (catalog, server) = open("offenders_per_reason: 12", 40);
    let log = load_logging(&catalog);
    assert_eq!(kept(&catalog), 12);
    assert_eq!(
        catalog.last_report().map(|report| report.len()),
        Some(40),
        "the total stays exact"
    );
    let offenders = startup_offenders(&log);
    assert_eq!(offenders.len(), 13, "{offenders:?}");
    assert_eq!(offenders.last().map(String::as_str), Some("+28 more invalid_column"));
    assert_eq!(catalog.load_status().offenders().len(), 12);
    drop(server.finish());
}

#[test]
fn a_limit_above_the_total_keeps_every_example_and_marks_nothing_hidden() {
    let (catalog, server) = open("offenders_per_reason: 50", 40);
    let log = load_logging(&catalog);
    assert_eq!(kept(&catalog), 40);
    assert!(startup_offenders(&log).iter().all(|line| !line.starts_with('+')), "{log}");
    drop(server.finish());
}

#[test]
fn a_scoped_out_dataset_is_counted_and_no_more_marker_names_it() {
    let (catalog, server) = open_with_scoped_out("environments: [PROD]", 1, 7);
    let log = load_logging(&catalog);
    let report = catalog.last_report().expect("the load reports");
    assert_eq!(
        report.counts().get("out_of_scope"),
        Some(&7),
        "the scoped-out datasets are counted"
    );
    let offenders = startup_offenders(&log);
    assert_eq!(
        offenders.len(),
        1,
        "one bad column, and no marker for the scoped-out datasets: {offenders:?}"
    );
    assert!(offenders.iter().all(|line| !line.contains("out_of_scope")), "{offenders:?}");
    drop(server.finish());
}

fn settings_with(kind_and_keys: &str) -> Result<Settings, sutura_config::SettingsLoadError> {
    let overlay = format!(
        "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: catalog\n    {kind_and_keys}\n"
    );
    Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay))
}

#[test]
fn a_limit_outside_one_to_the_maximum_is_refused_naming_the_key_and_the_range() {
    let datahub = "kind: datahub\n    dir: catalog\n    data_dir: data\n    version: test-1\n    endpoint: https://datahub.example\n    \
                   token_file: /nowhere/token\n    metric_property: m\n";
    for written in ["1", "100"] {
        let settings = settings_with(&format!("{datahub}    offenders_per_reason: {written}")).expect("a limit in range loads");
        let shown = format!("{:?}", settings.catalogs());
        assert!(
            shown.contains(&format!("offenders_per_reason: OffenderLimit({written})")),
            "{shown}"
        );
    }
    for written in ["0", "101", "18446744073709551615", "-1"] {
        let error =
            settings_with(&format!("{datahub}    offenders_per_reason: {written}")).expect_err("a limit out of range is refused");
        let chain = chain(&error);
        assert!(chain.contains("offenders_per_reason"), "{written}: {chain}");
        assert!(written == "-1" || chain.contains("from 1 to 100"), "{written}: {chain}");
        assert!(!chain.contains("unknown field"), "{written}: {chain}");
    }

    let markdown =
        settings_with("kind: markdown\n    dir: catalog\n    data_dir: data\n    version: test-1\n    offenders_per_reason: 7")
            .expect_err("the key means nothing on a markdown catalog");
    assert!(format!("{markdown:?}").contains("FacetKeyOnOtherKind"), "{markdown:?}");
}

/// `error` and every cause under it, as one text.
fn chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(next) = cause {
        text.push_str(" <- ");
        text.push_str(&next.to_string());
        cause = next.source();
    }
    text
}

/// What `catalog` reports, folded into an empty status the way the composition root folds it.
fn merged(catalogs: &[&DataHubCatalog<HttpAspectReader>]) -> CatalogLoadStatus {
    let mut status = CatalogLoadStatus::default();
    for catalog in catalogs {
        status.merge(&catalog.load_status());
    }
    status
}

#[test]
fn a_merged_status_keeps_the_larger_of_twenty_and_the_declared_limit() {
    let (low_a, server_a) = open("offenders_per_reason: 15", 40);
    let (low_b, server_b) = open("offenders_per_reason: 15", 40);
    drop(low_a.load().expect("loads"));
    drop(low_b.load().expect("loads"));
    assert_eq!(merged(&[&low_a]).offenders().len(), 15, "one catalog keeps what it kept");
    assert_eq!(
        merged(&[&low_a, &low_b]).offenders().len(),
        20,
        "two catalogs at 15 keep the merged default of twenty"
    );
    drop(server_a.finish());
    drop(server_b.finish());

    let (high_a, server_a) = open("offenders_per_reason: 30", 40);
    let (high_b, server_b) = open("offenders_per_reason: 30", 40);
    drop(high_a.load().expect("loads"));
    drop(high_b.load().expect("loads"));
    assert_eq!(
        merged(&[&high_a]).offenders().len(),
        30,
        "a declared limit above twenty is not cut to twenty"
    );
    assert_eq!(
        merged(&[&high_a, &high_b]).offenders().len(),
        30,
        "and it is the cap of the merge"
    );
    drop(server_a.finish());
    drop(server_b.finish());

    let (default_a, server_a) = open("strict: false", 40);
    let (default_b, server_b) = open("strict: false", 40);
    drop(default_a.load().expect("loads"));
    drop(default_b.load().expect("loads"));
    assert_eq!(merged(&[&default_a, &default_b]).offenders().len(), 10);
    assert_eq!(
        merged(&[&high_a, &default_a]).offenders().len(),
        30,
        "the higher limit first is still the cap, and the lower one second does not lower it"
    );
    assert_eq!(
        merged(&[&default_a, &high_a, &default_b]).offenders().len(),
        30,
        "the higher limit is carried into the next fold"
    );
    drop(server_a.finish());
    drop(server_b.finish());
}
