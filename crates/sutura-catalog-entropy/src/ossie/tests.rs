use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use sutura_domain::catalog::{Audience, DefinitionsByteBound};
use sutura_domain::model::{IdentifierDialect, MetricName, ModelName, SourceName};
use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};
use sutura_http_client::test_support::{FakeServer, Scripted};
use sutura_http_client::token::TokenSource;
use sutura_http_client::{Endpoint, ReadBounds, fixed};

use super::{Datasets, Document, Executable, MetricRefusal, definition};
use crate::catalog::{Backend, Binding, CatalogError, EntropyCatalog};
use crate::http::{ReadError, Reader};

fn dataset_extension(contract: &str) -> Value {
    json!([{
        "vendor_name": "ENTROPY_DATA",
        "data": json!({"data_product": "product-1", "data_contract": contract, "schema": "subscriptions"}).to_string()
    }])
}

fn field(name: &str, expression: &str) -> Value {
    json!({"name": name, "expression": {"dialects": [{"dialect": "OSSIE_SQL_2026", "expression": expression}]}, "datatype": "String"})
}

fn dataset(contract: &str) -> Value {
    json!({
        "name": "subscriptions",
        "source": "fct_subscription_monthly",
        "custom_extensions": dataset_extension(contract),
        "fields": [field("mrr_cents", "mrr_cents"), field("month", "month"), field("status", "status"), field("doubled", "mrr_cents * 2")]
    })
}

fn extension(time: &[&str], grains: Option<&[&str]>) -> Value {
    let mut data = json!({"label": "Label", "unit": "cents", "time": time});
    if let Some(grains) = grains {
        data["grains"] = json!(grains);
    }
    json!([{"vendor_name": "ENTROPY_DATA", "data": data.to_string()}])
}

fn metric(name: &str, expression: &str, extensions: Value) -> Value {
    let mut document = json!({
        "name": name,
        "description": "Sum of monthly recurring revenue",
        "datatype": "Integer",
        "expression": {"dialects": [{"dialect": "OSSIE_SQL_2026", "expression": expression}]}
    });
    document["custom_extensions"] = extensions;
    document
}

fn good(name: &str) -> Value {
    metric(
        name,
        "SUM(subscriptions.mrr_cents)",
        extension(&["subscriptions.month"], None),
    )
}

fn model(contract: &str, metrics: Vec<Value>) -> Value {
    let mut document = json!({"version": "0.2.0.dev0", "name": "fixture", "datasets": [dataset(contract)]});
    document["metrics"] = Value::Array(metrics);
    document
}

fn builtin() -> Value {
    json!({
        "version": "0.2.0.dev0",
        "name": "vendor_analytics",
        "datasets": [{"name": "events", "source": "events", "fields": [], "custom_extensions": dataset_extension("not-a-loaded-contract")}],
        "metrics": [{"name": "events_total", "expression": {"dialects": []}}]
    })
}

fn marketplace(extra_properties: Value, semantic: Scripted, bound: u64) -> (EntropyCatalog, FakeServer) {
    marketplace_with(extra_properties, semantic, bound, "db.example", |_contract| {})
}

/// `marketplace` with the binding's `host` and an edit of the one contract's JSON, so a cell can
/// leave the contract unbound or give a column a physical name.
fn marketplace_with(
    extra_properties: Value,
    semantic: Scripted,
    bound: u64,
    binding_host: &str,
    edit: impl FnOnce(&mut Value),
) -> (EntropyCatalog, FakeServer) {
    let mut contract = json!({
        "id": "contract-1",
        "kind": "DataContract",
        "apiVersion": "v3.1.0",
        "servers": [{"type": "postgres", "host": "db.example", "database": "ledger", "schema": "public"}],
        "schema": [{
            "name": "subscriptions",
            "properties": [
                {"name": "mrr_cents", "physicalType": "integer"},
                {"name": "month", "physicalType": "date"},
                {"name": "status", "physicalType": "text"}
            ]
        }]
    });
    contract["customProperties"] = extra_properties;
    edit(&mut contract);
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "product-1"}])),
        Scripted::ok(&json!([contract])),
        Scripted::ok(&json!({
            "id": "product-1",
            "kind": "DataProduct",
            "apiVersion": "v1.0.0",
            "outputPorts": [{"name": "subscriptions", "contractId": "contract-1"}]
        })),
        semantic,
    ]);
    let bounds = ReadBounds::parse(5, bound).expect("valid read bounds");
    let reader = Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        fixed(bounds, None),
        TokenSource::fixed(sutura_domain::identity::Secret::new("fixture-token")).expect("a bearer value"),
        bounds,
    )
    .with_semantic_models(true);
    let binding = Binding::new(
        Backend::Postgres,
        String::from("postgres"),
        BTreeMap::from([(String::from("host"), String::from(binding_host))]),
        SourceName::parse("warehouse").expect("valid source name"),
    )
    .expect("binding has a field beyond type");
    let catalog = EntropyCatalog::new(
        SourceName::parse("marketplace").expect("valid catalog name"),
        DefinitionVersion::parse("fixture").expect("valid version"),
        reader,
        vec![binding],
        DefinitionsByteBound::default(),
        String::from("sutura_metrics"),
        Audience::Open,
    );
    (catalog, server)
}

fn listed(documents: Vec<Value>) -> (EntropyCatalog, FakeServer) {
    marketplace(json!([]), Scripted::ok(&Value::Array(documents)), 0x0001_0000)
}

fn metric_names(catalog: &EntropyCatalog) -> Vec<String> {
    let bundle = catalog.load().expect("the marketplace loads");
    bundle
        .definitions()
        .metrics()
        .keys()
        .map(|name| name.as_str().to_owned())
        .collect()
}

fn executable() -> Executable {
    Executable {
        model: ModelName::parse("subscriptions").expect("valid model name"),
        dialect: IdentifierDialect::Postgres,
        columns: ["mrr_cents", "month", "status"].into_iter().map(str::to_owned).collect(),
    }
}

fn fixture(metric: Value) -> (Document, Executable) {
    let document = serde_json::from_value(model("contract-1", vec![metric])).expect("a well-formed document");
    (document, executable())
}

/// The compiled definition of the document's first metric, as the pretty JSON it is snapshotted in.
fn render(document: &Document, executable: &Executable) -> Result<String, MetricRefusal> {
    let datasets: Datasets<'_> = document
        .datasets
        .iter()
        .map(|dataset| (dataset.name.as_str(), (dataset, executable)))
        .collect();
    let (name, definition) = definition(document.metrics.first().ok_or(MetricRefusal::Definition)?, &datasets)?;
    let pretty = serde_json::to_string_pretty(&definition).map_err(|_cause| MetricRefusal::Definition)?;
    Ok(format!("{name}\n{pretty}"))
}

fn compiled(metric: Value) -> Result<String, MetricRefusal> {
    let (document, executable) = fixture(metric);
    render(&document, &executable)
}

#[test]
fn a_compiled_definition_is_the_document_the_certified_decoder_reads() {
    insta::assert_snapshot!(compiled(good("recurring_revenue")).expect("compiles"), @r#"
    recurring_revenue
    {
      "model": "subscriptions",
      "measure": {
        "simple": {
          "aggregate": "sum",
          "column": "mrr_cents"
        }
      },
      "time_column": "month",
      "grains": [
        "day",
        "week",
        "month",
        "quarter",
        "year"
      ],
      "description": "Sum of monthly recurring revenue"
    }
    "#);
}

#[test]
fn the_extension_grains_replace_the_default() {
    let one = metric(
        "m",
        "COUNT(DISTINCT subscriptions.status)",
        extension(&["subscriptions.month"], Some(&["month"])),
    );
    insta::assert_snapshot!(compiled(one).expect("compiles"), @r#"
    m
    {
      "model": "subscriptions",
      "measure": {
        "simple": {
          "aggregate": "count_distinct",
          "column": "status"
        }
      },
      "time_column": "month",
      "grains": [
        "month"
      ],
      "description": "Sum of monthly recurring revenue"
    }
    "#);
}

#[test]
fn each_metric_refusal_has_its_own_variant() {
    let ext = extension(&["subscriptions.month"], None);
    let mut no_dialect = good("m");
    no_dialect["expression"]["dialects"] = json!([{"dialect": "OTHER", "expression": "SUM(subscriptions.mrr_cents)"}]);
    let mut other_vendor = good("m");
    other_vendor["custom_extensions"][0]["vendor_name"] = json!("OTHER");
    let cases = [
        (
            metric("m", "SUM(subscriptions.mrr_cents) / 2", ext.clone()),
            "ossie_expression_not_a_call",
        ),
        (
            metric("m", "MEDIAN(subscriptions.mrr_cents)", ext.clone()),
            "ossie_expression_unsupported_aggregate",
        ),
        (metric("m", "COUNT(*)", ext.clone()), "ossie_expression_star"),
        (
            metric("m", "SUM(subscriptions.mrr_cents * 2)", ext.clone()),
            "ossie_expression_operator",
        ),
        (metric("m", "SUM(mrr_cents)", ext.clone()), "ossie_expression_reference"),
        (no_dialect, "ossie_metric_no_dialect"),
        (other_vendor, "ossie_metric_extension"),
        (
            metric("m", "SUM(subscriptions.mrr_cents)", extension(&[], None)),
            "ossie_metric_no_time",
        ),
        (
            metric("m", "SUM(subscriptions.mrr_cents)", extension(&["month"], None)),
            "ossie_metric_time_reference",
        ),
        (
            metric("m", "SUM(subscriptions.mrr_cents)", extension(&["other.month"], None)),
            "ossie_metric_time_dataset",
        ),
        (
            metric("m", "SUM(other.mrr_cents)", extension(&["other.month"], None)),
            "ossie_metric_unknown_dataset",
        ),
        (
            metric("m", "SUM(subscriptions.absent)", ext.clone()),
            "ossie_metric_unknown_field",
        ),
        (
            metric("m", "SUM(subscriptions.doubled)", ext.clone()),
            "ossie_metric_not_a_column",
        ),
        (
            metric(
                "m",
                "SUM(subscriptions.mrr_cents)",
                extension(&["subscriptions.doubled"], None),
            ),
            "ossie_metric_not_a_column",
        ),
        (metric("not a name", "SUM(subscriptions.mrr_cents)", ext), "ossie_metric_name"),
    ];
    for (document, reason) in cases {
        let refusal = compiled(document.clone()).expect_err(reason);
        assert_eq!(refusal.reason(), reason, "{document}");
    }
}

#[test]
fn a_listed_model_becomes_a_certified_metric_over_the_bounded_reader() {
    let (catalog, server) = listed(vec![model("contract-1", vec![good("recurring_revenue")])]);
    assert_eq!(metric_names(&catalog), ["recurring_revenue"]);
    assert_eq!(catalog.load_status().total(), 0);
    let requests = server.finish();
    assert_eq!(requests[3].request_line(), "GET /api/insights/semantic-models HTTP/1.1");
    assert_eq!(requests[3].authorization(), Some("Bearer fixture-token"));
}

#[test]
fn a_model_of_no_loaded_contract_is_skipped_and_counted_without_failing_the_load() {
    let (catalog, server) = listed(vec![builtin(), model("contract-1", vec![good("recurring_revenue")])]);
    assert_eq!(metric_names(&catalog), ["recurring_revenue"]);
    let status = catalog.load_status();
    assert_eq!(status.counts().get("ossie_model_not_loaded"), Some(&1));
    assert_eq!(status.total(), 1);
    server.finish();
}

#[test]
fn a_metric_sutura_cannot_compile_is_counted_and_left_out() {
    let operator = metric(
        "scaled",
        "SUM(subscriptions.mrr_cents * 2)",
        extension(&["subscriptions.month"], None),
    );
    let (catalog, server) = listed(vec![model("contract-1", vec![operator, good("recurring_revenue")])]);
    assert_eq!(metric_names(&catalog), ["recurring_revenue"]);
    assert_eq!(catalog.load_status().counts().get("ossie_expression_operator"), Some(&1));
    server.finish();
}

#[test]
fn the_semantic_models_are_not_requested_unless_asked_for() {
    let bounds = ReadBounds::parse(5, 0x0001_0000).expect("valid read bounds");
    let server = FakeServer::start(vec![Scripted::ok(&json!([])), Scripted::ok(&json!([]))]);
    let reader = Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        fixed(bounds, None),
        TokenSource::fixed(sutura_domain::identity::Secret::new("fixture-token")).expect("a bearer value"),
        bounds,
    );
    let snapshot = reader.snapshot().expect("an empty marketplace reads");
    assert_eq!(snapshot.semantic_models().len(), 0);
    assert_eq!(server.finish().len(), 2);
}

#[test]
fn a_refused_semantic_model_endpoint_refuses_the_load() {
    let (catalog, server) = marketplace(json!([]), Scripted::status(404, "{}"), 0x0001_0000);
    assert!(matches!(
        catalog.load().err(),
        Some(CatalogError::Read(ReadError::Status(404)))
    ));
    server.finish();
}

#[test]
fn an_oversized_semantic_model_list_exceeds_the_response_budget() {
    let big = metric("m", "SUM(subscriptions.mrr_cents)", extension(&["subscriptions.month"], None));
    let mut padded = model("contract-1", vec![big]);
    padded["description"] = json!("x".repeat(8192));
    let (catalog, server) = marketplace(json!([]), Scripted::ok(&json!([padded])), 4096);
    assert!(matches!(catalog.load().err(), Some(CatalogError::Read(ReadError::Bytes))));
    server.finish();
}

#[test]
fn a_semantic_answer_that_is_not_a_list_is_refused() {
    let bounds = ReadBounds::parse(5, 0x0001_0000).expect("valid read bounds");
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([])),
        Scripted::ok(&json!([])),
        Scripted::ok(&json!({"not": "a list"})),
    ]);
    let reader = Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        fixed(bounds, None),
        TokenSource::fixed(sutura_domain::identity::Secret::new("fixture-token")).expect("a bearer value"),
        bounds,
    )
    .with_semantic_models(true);
    assert!(matches!(
        reader.snapshot().err(),
        Some(ReadError::Document("semantic model list"))
    ));
    server.finish();
}

#[test]
fn a_loaded_model_that_is_malformed_is_skipped_and_counted() {
    let mut malformed = model("contract-1", vec![]);
    malformed["datasets"][0]["fields"] = json!("not a list");
    let (catalog, server) = listed(vec![malformed, model("contract-1", vec![good("kept")])]);
    assert_eq!(metric_names(&catalog), ["kept"]);
    assert_eq!(catalog.load_status().counts().get("ossie_document"), Some(&1));
    server.finish();
}

#[test]
fn a_dataset_named_twice_is_skipped_and_counted() {
    let mut twice = model("contract-1", vec![good("lost")]);
    twice["datasets"] = json!([dataset("contract-1"), dataset("contract-1")]);
    let (catalog, server) = listed(vec![twice]);
    assert_eq!(metric_names(&catalog), Vec::<String>::new());
    assert_eq!(catalog.load_status().counts().get("ossie_document"), Some(&1));
    server.finish();
}

#[test]
fn a_semantic_metric_named_like_a_contract_metric_yields_to_it() {
    let contract_metric = json!([{
        "property": "sutura_metrics",
        "value": [{
            "name": "recurring_revenue",
            "definition": {
                "model": "subscriptions",
                "measure": {"simple": {"aggregate": "sum", "column": "mrr_cents"}},
                "time_column": "month",
                "grains": ["month"]
            }
        }]
    }]);
    let (catalog, server) = marketplace(
        contract_metric,
        Scripted::ok(&json!([model("contract-1", vec![good("recurring_revenue"), good("other")])])),
        0x0001_0000,
    );
    let bundle = catalog.load().expect("a collision skips the metric, not the load");
    let metrics = bundle.definitions().metrics();
    assert_eq!(
        metrics.keys().map(MetricName::as_str).collect::<Vec<_>>(),
        ["other", "recurring_revenue"]
    );
    let winner = metrics
        .get(&MetricName::parse("recurring_revenue").expect("a name"))
        .expect("the contract metric");
    assert!(serde_json::to_string(winner).expect("serializes").contains("mrr_cents"));
    let status = catalog.load_status();
    assert_eq!(status.counts().get("ossie_metric_collision"), Some(&1));
    assert_eq!(status.offenders().len(), 1);
    server.finish();
}

#[test]
fn two_semantic_metrics_with_one_name_are_both_skipped() {
    let (catalog, server) = listed(vec![model(
        "contract-1",
        vec![good("revenue"), good("revenue"), good("kept")],
    )]);
    assert_eq!(metric_names(&catalog), ["kept"]);
    assert_eq!(catalog.load_status().counts().get("ossie_metric_collision"), Some(&2));
    server.finish();
}

#[test]
fn the_metric_count_is_bounded() {
    let documents = [model("contract-1", vec![good("a"), good("b")])];
    let executables = BTreeMap::from([((String::from("contract-1"), String::from("subscriptions")), executable())]);
    let models = BTreeMap::from([(String::from("subscriptions"), IdentifierDialect::Postgres)]);
    let refused = super::metrics(
        &documents,
        &executables,
        &Audience::Open,
        &models,
        &BTreeSet::<MetricName>::new(),
        &BTreeSet::new(),
        &mut crate::report::Report::default(),
        1,
    );
    assert!(matches!(refused, Err(CatalogError::OssieMetricBudget)));
}

#[test]
fn compiled_metrics_are_bounded_even_when_every_one_collides() {
    let documents = [model("contract-1", vec![good("same"), good("same"), good("same")])];
    let executables = BTreeMap::from([((String::from("contract-1"), String::from("subscriptions")), executable())]);
    let models = BTreeMap::from([(String::from("subscriptions"), IdentifierDialect::Postgres)]);
    let refused = super::metrics(
        &documents,
        &executables,
        &Audience::Open,
        &models,
        &BTreeSet::<MetricName>::new(),
        &BTreeSet::new(),
        &mut crate::report::Report::default(),
        2,
    );
    assert!(matches!(refused, Err(CatalogError::OssieMetricBudget)));
}

mod skips;

mod audience;

#[cfg(test)]
mod folded_claims;

#[cfg(test)]
mod repeated_field;

#[cfg(test)]
mod bad_document;

#[cfg(test)]
mod unbound;

#[cfg(test)]
mod no_datasets;

#[cfg(test)]
mod answer_labels;
