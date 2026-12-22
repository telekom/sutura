//! `catalogs.<name>.answer_label_property`, from the settings key through the open path to a
//! loaded metric: the property of a metric entity that the setting names is that metric's answer
//! label.

#![cfg(test)]

use super::super::open_one_datahub_catalog;
use serde_json::{Value, json};
use sutura_catalog_datahub::test_support::{FakeServer, Scripted, dataset_page, metric_page, relationship_page};
use sutura_catalog_datahub::{DataHubCatalog, DataHubError, http::HttpAspectReader};
use sutura_config::{Environment, Settings, Sources};
use sutura_domain::catalog::Metric;
use sutura_domain::model::MetricName;
use sutura_domain::pinned::SemanticCatalog as _;

const PROPERTY: &str = "io.example.answerLabel";

/// The recorded metric page, plus a second metric named `period` that carries `label` under
/// [`PROPERTY`], or no such property.
fn pages(label: Option<Value>) -> Value {
    let mut page = metric_page();
    let mut period = page["entities"][0].clone();
    period["urn"] = json!("urn:li:metric:(urn:li:dataPlatform:bigquery,orders,period)");
    period["metricInfo"]["value"]["name"] = json!("period");
    if let Some(value) = label {
        let urn = format!("urn:li:structuredProperty:{PROPERTY}");
        period["structuredProperties"]["value"]["properties"]
            .as_array_mut()
            .expect("the recorded metric carries its properties")
            .push(json!({ "propertyUrn": urn, "values": [value] }));
    }
    page["entities"]
        .as_array_mut()
        .expect("the page lists its entities")
        .push(period);
    page
}

/// Opens the catalog `yaml` declares, over a fake that serves [`pages`].
fn open(yaml: &str, label: Option<Value>) -> (DataHubCatalog<HttpAspectReader>, FakeServer) {
    let server = FakeServer::start(vec![
        Scripted::ok(&dataset_page()),
        Scripted::ok(&relationship_page()),
        Scripted::ok(&pages(label)),
    ]);
    let token = std::env::temp_dir().join(format!(
        "sutura-datahub-label-{}-{}",
        std::process::id(),
        server.addr().port()
    ));
    std::fs::write(&token, "fixture-token").expect("the test token file is writable");
    let overlay = format!(
        "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: catalog\n    kind: datahub\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         endpoint: {}\n    token_file: \"{}\"\n    metric_property: deployment_metric_document\n    {yaml}\n",
        server.endpoint(),
        token.display(),
    );
    let settings =
        Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay)).expect("the catalog settings parse");
    let settings = settings.catalogs().each().next().expect("the catalog is declared");
    let catalog = open_one_datahub_catalog(settings, None).expect("the reader opens");
    drop(std::fs::remove_file(token));
    (catalog, server)
}

fn metric(name: &str) -> MetricName {
    MetricName::parse(name).expect("a test metric name is a name")
}

#[test]
fn a_metric_named_period_loads_under_the_label_its_property_gives_it() {
    let (catalog, server) = open(
        &format!("answer_label_property: {PROPERTY}"),
        Some(json!({ "string": "period_value" })),
    );
    let pinned = catalog.load().expect("the labelled metric loads");
    let loaded = pinned
        .definitions()
        .metrics()
        .get(&metric("period"))
        .expect("the metric named period is served");
    assert_eq!(loaded.answer_label(), "period_value");
    assert_eq!(
        pinned
            .definitions()
            .metrics()
            .get(&metric("revenue"))
            .map(Metric::answer_label),
        Some("revenue"),
        "a metric with no label answers under its name"
    );
    drop(server.finish());

    let (unread, server) = open("strict: false", Some(json!({ "string": "period_value" })));
    let pinned = unread.load().expect("a metric left out does not refuse the load");
    assert!(!pinned.definitions().metrics().contains_key(&metric("period")));
    assert_eq!(
        unread.last_report().expect("the load reports").counts().get("invalid_metric"),
        Some(&1)
    );
    drop(server.finish());
}

#[test]
fn a_label_that_is_not_a_label_skips_its_metric_and_strict_refuses_naming_it() {
    for text in ["1st", "Period", "two words", ""] {
        let value = json!({ "string": text });
        let (catalog, server) = open(&format!("answer_label_property: {PROPERTY}"), Some(value.clone()));
        let pinned = catalog.load().expect("a bad label leaves its metric out and loads the rest");
        assert!(pinned.definitions().metrics().contains_key(&metric("revenue")), "{text:?}");
        assert!(!pinned.definitions().metrics().contains_key(&metric("period")), "{text:?}");
        assert_eq!(
            catalog
                .last_report()
                .expect("the load reports")
                .counts()
                .get("invalid_metric"),
            Some(&1)
        );
        drop(server.finish());

        let (strict, server) = open(&format!("answer_label_property: {PROPERTY}\n    strict: true"), Some(value));
        let refused = strict.load().expect_err("strict refuses a bad label");
        assert!(
            matches!(&refused, DataHubError::AnswerLabel { metric, .. } if metric == "period"),
            "{text:?}: {refused:?}"
        );
        drop(server.finish());
    }
}

#[test]
fn a_property_value_that_is_not_text_skips_its_metric_and_strict_refuses() {
    let value = json!({ "numberValue": 7 });
    let (catalog, server) = open(&format!("answer_label_property: {PROPERTY}"), Some(value.clone()));
    let pinned = catalog.load().expect("a value that is not text leaves its metric out");
    assert!(pinned.definitions().metrics().contains_key(&metric("revenue")));
    assert!(!pinned.definitions().metrics().contains_key(&metric("period")));
    assert_eq!(
        catalog
            .last_report()
            .expect("the load reports")
            .counts()
            .get("malformed_entity"),
        Some(&1)
    );
    drop(server.finish());

    let (strict, server) = open(&format!("answer_label_property: {PROPERTY}\n    strict: true"), Some(value));
    let refused = strict.load().expect_err("strict refuses a value that is not text");
    assert!(matches!(refused, DataHubError::Read { .. }), "{refused:?}");
    assert!(format!("{refused:?}").contains("answer_label"), "{refused:?}");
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
fn the_setting_names_a_usable_property_and_only_on_a_datahub_catalog() {
    let datahub = "kind: datahub\n    dir: catalog\n    data_dir: data\n    version: test-1\n    endpoint: https://datahub.example\n    \
                   token_file: /nowhere/token\n    metric_property: m\n";
    let settings =
        settings_with(&format!("{datahub}    answer_label_property: {PROPERTY}")).expect("a usable property name loads");
    let shown = format!("{:?}", settings.catalogs());
    assert!(
        shown.contains(&format!(
            r#"answer_label_property: Some(StructuredPropertyName("{PROPERTY}"))"#
        )),
        "{shown}"
    );
    let long = "a".repeat(1024);
    for written in ["''", "'not qualified'", &long, "\"a\\nb\""] {
        let error =
            settings_with(&format!("{datahub}    answer_label_property: {written}")).expect_err("an unusable name is refused");
        assert!(format!("{error:?}").contains("answer_label_property"), "{written}: {error:?}");
        assert!(!format!("{error:?}").contains("unknown field"), "{written}: {error:?}");
    }

    let markdown = settings_with(&format!(
        "kind: markdown\n    dir: catalog\n    data_dir: data\n    version: test-1\n    answer_label_property: {PROPERTY}"
    ))
    .expect_err("the key means nothing on a markdown catalog");
    assert!(format!("{markdown:?}").contains("FacetKeyOnOtherKind"), "{markdown:?}");
}
