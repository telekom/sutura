//! `github.com/telekom/sutura#2138` item 8 - the full `DataHubCatalog::load()` pipeline's
//! graceful-skip behaviour over the REAL HTTP reader, not a unit-level stub: an empty-fields
//! dataset, an unmapped-platform dataset, and the acceptance scenario combining both with a
//! still-loading valid dataset and the captured startup log. Split out of `http_reader.rs` itself
//! (`xtask max-lines`) rather than folded into `graceful_skips.rs`, because these cells exercise
//! `load()` end to end (and so need `DataHubCatalog`, a captured subscriber, and the report),
//! while `graceful_skips.rs` stays at the reader's own `read_with_skips` level.
//!
//! This file's own copies of `http_reader.rs`'s `tests::GENEROUS_CAP`/`tests::source_name`/
//! `tests::version`/`tests::reader`, kept local so causality's base reconstruction reverts no
//! line any other cell in that file relies on - the same reasoning `graceful_skips.rs`'s own
//! header gives for its copies.

use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, ReadBounds};
use sutura_catalog_datahub::test_support::{DEPLOYMENT_PROPERTY, FakeServer, Scripted, dataset_page};
use sutura_catalog_datahub::{DataHubCatalog, SkipReason};
use sutura_domain::identity::Secret;
use sutura_domain::model::SourceName;
use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};

/// A generous default so a test that is not exercising the cap does not have to think about it -
/// this file's own copy of `http_reader.rs`'s `tests::GENEROUS_CAP`.
const GENEROUS_CAP: u64 = 1 << 20;

/// This file's own copy of `http_reader.rs`'s `tests::source_name`.
fn source_name() -> SourceName {
    SourceName::parse("local").expect("a test source name is a name")
}

/// This file's own copy of `http_reader.rs`'s `tests::version`.
fn version() -> DefinitionVersion {
    DefinitionVersion::parse("test").expect("a test version is a version")
}

/// This file's own copy of `http_reader.rs`'s `tests::reader`.
fn reader(server: &FakeServer, timeout_seconds: u64, cap: u64) -> HttpAspectReader {
    HttpAspectReader::new(
        Endpoint::parse(&server.endpoint()).expect("a loopback fake server's own endpoint is a usable one"),
        String::from(DEPLOYMENT_PROPERTY),
        Secret::new(String::from("pat-under-test")),
        ReadBounds::parse(timeout_seconds, cap).expect("a positive timeout and cap are usable bounds"),
        None,
    )
}

/// The log-capture writer for the acceptance cell below - the same `sutura_runtime::testing::Capture`
/// and `sutura_runtime::telemetry::subscriber` pairing `src/tests/skip_and_report.rs`'s own
/// `captured` uses, not a second writer.
fn captured() -> (
    sutura_runtime::testing::Capture,
    impl tracing::Subscriber + Send + Sync + 'static,
) {
    let sink = sutura_runtime::testing::Capture::new();
    let telemetry = sutura_config::TelemetrySettings::new(
        sutura_config::ServiceName::parse("sutura-test").expect("a test service name is a name"),
        sutura_config::LogFilter::parse("info").expect("a test directive is a directive"),
        sutura_config::LogFormat::Bunyan,
        true,
    );
    let subscriber =
        sutura_runtime::telemetry::subscriber(&telemetry, sink.clone()).expect("a valid directive builds a subscriber");
    (sink, subscriber)
}

/// **A dataset with no readable fields is skipped, not fatal, over the REAL reader.** `fields`
/// is a well-formed, present, empty JSON array - `src/http/harvest.rs` reads it fine and
/// produces zero columns, so this never reaches `SkipReason::MalformedEntity` at the wire-parse
/// layer; it is `DataHubCatalog::convert_model`'s own `columns.is_empty()` check, reachable only
/// through the full `load()` pipeline, that drops it as [`SkipReason::NoFields`].
///
/// RED/GREEN mutation: in `convert.rs::convert_model`, delete the `if columns.is_empty()` branch
/// (always treat zero columns as a model) - this cell's `NoFields` assertion goes red, and
/// `orders` would spuriously "load" with no columns instead of being reported dropped.
#[test]
fn an_empty_fields_array_over_http_is_skipped_as_no_fields_not_fatal() {
    let mut dataset = dataset_page();
    dataset["entities"][0]["schemaMetadata"]["value"]["fields"] = serde_json::json!([]);
    // No relationship or metric page here: the happy-path fixtures both name `orders`, and
    // `DataHubCatalog::assemble`'s cascade would turn one reference into a SECOND skip
    // (`RelationshipDroppedModel`/`MetricDroppedModel`) - this cell is about the single,
    // direct `NoFields` skip, so the other two aspects are served empty.
    let empty = serde_json::json!({ "entities": [] });
    let server = FakeServer::start(vec![Scripted::ok(&dataset), Scripted::ok(&empty), Scripted::ok(&empty)]);
    let mut sources = std::collections::BTreeMap::new();
    drop(sources.insert(String::from("bigquery"), source_name()));
    let catalog = DataHubCatalog::new(source_name(), version(), sources, reader(&server, 10, GENEROUS_CAP));
    let bundle = catalog
        .load()
        .expect("a fieldless dataset is dropped, not fatal, in non-strict mode");
    drop(server.finish());

    assert!(
        bundle
            .definitions()
            .models()
            .get(&sutura_domain::model::ModelName::parse("bigquery__orders").expect("a fixture model is a model"))
            .is_none(),
        "the fieldless dataset must not surface as a model"
    );
    let report = catalog.last_report().expect("a load that skipped something leaves a report");
    assert_eq!(report.len(), 1, "{:?}", report.skips());
    assert_eq!(report.skips()[0].reason(), &SkipReason::NoFields, "{:?}", report.skips()[0]);
}

/// **A dataset on a platform this catalog declares no source for is skipped, not fatal, in
/// non-strict mode** - the mirror of `http_reader.rs`'s own
/// `a_postgres_platform_dataset_is_refused_with_unknown_platform`, which is the `strict: true`
/// half of the same scenario.
///
/// RED/GREEN mutation: in `convert.rs::convert_model`, change the non-strict branch to `return
/// Ok(None)` without pushing a `Skip` - this cell's `report.skips().iter().any(...)` assertion
/// goes red (an empty `[]`) even though the load itself still "succeeds".
#[test]
fn an_unmapped_platform_dataset_over_http_is_skipped_as_unmapped_platform_not_fatal() {
    let mut dataset = dataset_page();
    dataset["entities"][0]["urn"] = serde_json::json!("urn:li:dataset:(urn:li:dataPlatform:postgres,orders,PROD)");
    // No relationship or metric page here: the happy-path metric page names
    // `bigquery,orders`, which this mutation makes an unknown model rather than a dropped one
    // (no dataset offers that name any more) - `Definitions::assemble_bounded` refuses an
    // unknown model as a content defect even in non-strict mode, which would fail this load
    // outright rather than skip gracefully. Served empty so this cell stays isolated to the
    // one direct `UnmappedPlatform` skip it is about.
    let empty = serde_json::json!({ "entities": [] });
    let server = FakeServer::start(vec![Scripted::ok(&dataset), Scripted::ok(&empty), Scripted::ok(&empty)]);
    let mut sources = std::collections::BTreeMap::new();
    drop(sources.insert(String::from("bigquery"), source_name()));
    let catalog = DataHubCatalog::new(source_name(), version(), sources, reader(&server, 10, GENEROUS_CAP));
    let bundle = catalog
        .load()
        .expect("an unmapped-platform dataset is dropped, not fatal, in non-strict mode");
    drop(server.finish());

    assert!(
        bundle
            .definitions()
            .models()
            .get(&sutura_domain::model::ModelName::parse("postgres__orders").expect("a model name is a name"))
            .is_none(),
        "the unmapped-platform dataset must not surface as a model"
    );
    let report = catalog.last_report().expect("a load that skipped something leaves a report");
    assert!(
        report
            .skips()
            .iter()
            .any(|skip| matches!(skip.reason(), SkipReason::UnmappedPlatform { platform } if platform == "postgres")),
        "{:?}",
        report.skips()
    );
}

/// **The acceptance scenario `github.com/telekom/sutura#2138` was filed over: an empty-fields
/// dataset AND an unmapped-platform dataset are both named, with their own urn and reason, in the
/// startup log - and the one remaining valid dataset still loads and serves.** Through the real
/// reader, the full `load()` pipeline, and the same captured-log pattern
/// `src/tests/skip_and_report.rs` uses for the unit-level cells, not a unit-level stub.
///
/// RED/GREEN mutation: in `report.rs::log_startup`, replace `shown.iter().map(ToString::to_string)`
/// with a line naming only `self.label` (dropping `Display`'s urn) - this cell's
/// `urn:li:dataset:...` substring assertions go red while the test otherwise still passes.
#[test]
fn fields_empty_and_unmapped_platform_both_named_by_urn_while_the_valid_dataset_still_loads() {
    let mut dataset = dataset_page();
    // entities[0] is `orders` (bigquery) - give it no readable fields.
    dataset["entities"][0]["schemaMetadata"]["value"]["fields"] = serde_json::json!([]);
    // entities[1] is `customers` - move it onto a platform this catalog never maps.
    dataset["entities"][1]["urn"] = serde_json::json!("urn:li:dataset:(urn:li:dataPlatform:postgres,customers,PROD)");
    // Add a third, valid dataset so the acceptance scenario proves a good model still serves
    // alongside the two skips, rather than only that the load as a whole does not refuse.
    dataset["entities"]
        .as_array_mut()
        .expect("entities is an array")
        .push(serde_json::json!({
            "urn": "urn:li:dataset:(urn:li:dataPlatform:bigquery,valid_model,PROD)",
            "schemaMetadata": { "value": { "fields": [{"fieldPath": "id"}] } },
        }));
    // No relationships or metrics in this page set: both `orders` and `customers` end up as
    // dropped model names (`DataHubCatalog::assemble`'s own `dropped_models` cascade treats an
    // unmapped-platform drop exactly like any other), so a relationship or metric naming either
    // one here would add its OWN cascade skip (`RelationshipDroppedModel`/`MetricDroppedModel`)
    // and the report would carry three skips, not the two this acceptance scenario is about.
    let empty = serde_json::json!({ "entities": [] });

    let server = FakeServer::start(vec![Scripted::ok(&dataset), Scripted::ok(&empty), Scripted::ok(&empty)]);
    let mut sources = std::collections::BTreeMap::new();
    drop(sources.insert(String::from("bigquery"), source_name()));
    let catalog = DataHubCatalog::new(source_name(), version(), sources, reader(&server, 10, GENEROUS_CAP));

    let (sink, subscriber) = captured();
    let bundle = tracing::subscriber::with_default(subscriber, || {
        catalog
            .load()
            .expect("two gracefully-dropped datasets must not refuse the whole load")
    });
    drop(server.finish());

    let valid = sutura_domain::model::ModelName::parse("bigquery__valid_model").expect("a fixture model is a model");
    assert!(
        bundle.definitions().models().get(&valid).is_some(),
        "the valid dataset still serves"
    );

    let report = catalog.last_report().expect("a load that skipped something leaves a report");
    assert_eq!(report.len(), 2, "{:?}", report.skips());

    let rendered = sink.contents();
    let line = rendered
        .lines()
        .find(|line| line.contains("DataHub catalog loaded with skipped elements"))
        .expect("the startup line is logged");
    // Each skip is named by its urn and carries its own reason next to it, not just the summary
    // `counts = {...}` field (which holds the reason codes whether or not the entries do).
    assert!(
        line.contains("[urn:li:dataset:(urn:li:dataPlatform:bigquery,orders,PROD)]: no readable fields remained"),
        "the no-fields skip's own offender entry must carry its reason: {line}"
    );
    assert!(
        line.contains("[urn:li:dataset:(urn:li:dataPlatform:postgres,customers,PROD)]: platform postgres has no declared source"),
        "the unmapped-platform skip's own offender entry must carry its reason: {line}"
    );
}
