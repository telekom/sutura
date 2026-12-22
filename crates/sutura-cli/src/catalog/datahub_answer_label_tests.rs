//! `catalogs.<name>.answer_label_property`, from the settings key through the open path to a
//! loaded metric: the property of a metric entity that the setting names is that metric's answer
//! label.

#![cfg(test)]

use super::super::open_one_datahub_catalog;
use core::error::Error as _;
use serde_json::{Value, json};
use sutura_catalog_datahub::test_support::{
    DEPLOYMENT_PROPERTY, FakeServer, Scripted, dataset_page, metric_page, relationship_page,
};
use sutura_catalog_datahub::{DataHubCatalog, DataHubError, http::HttpAspectReader};
use sutura_config::{Environment, Settings, Sources};
use sutura_domain::catalog::{InconsistentDefinitions, InvalidAnswerLabel, Metric};
use sutura_domain::model::MetricName;
use sutura_domain::pinned::SemanticCatalog as _;

const PROPERTY: &str = "io.example.answerLabel";
const SETTING: &str = "answer_label_property: io.example.answerLabel";
const STRICT: &str = "answer_label_property: io.example.answerLabel\n    strict: true";

/// A metric entity named `name`, built from the recorded one. It carries `label` under [`PROPERTY`]
/// when given. A decoy property whose urn only ends with [`PROPERTY`] comes first, so a reader that
/// matches the end of the urn reads the decoy.
fn entity(name: &str, label: Option<Value>) -> Value {
    let mut entity = metric_page()["entities"][0].clone();
    entity["urn"] = json!(format!("urn:li:metric:(urn:li:dataPlatform:bigquery,orders,{name})"));
    entity["metricInfo"]["value"]["name"] = json!(name);
    let properties = entity["structuredProperties"]["value"]["properties"]
        .as_array_mut()
        .expect("the recorded metric carries its properties");
    properties
        .push(json!({ "propertyUrn": format!("urn:li:structuredProperty:other.{PROPERTY}"), "values": [{ "string": "decoy" }] }));
    if let Some(value) = label {
        properties.push(json!({ "propertyUrn": format!("urn:li:structuredProperty:{PROPERTY}"), "values": [value] }));
    }
    entity
}

/// `entity` without the property that holds the metric document.
fn without_content(mut entity: Value) -> Value {
    let properties = entity["structuredProperties"]["value"]["properties"]
        .as_array_mut()
        .expect("the entity carries its properties");
    properties.retain(|property| {
        !property["propertyUrn"]
            .as_str()
            .is_some_and(|urn| urn.ends_with(DEPLOYMENT_PROPERTY))
    });
    entity
}

/// Opens the catalog `yaml` declares, over a fake that serves the recorded metric and `extra`.
fn open(yaml: &str, extra: Vec<Value>) -> (DataHubCatalog<HttpAspectReader>, FakeServer) {
    let mut metrics = metric_page();
    metrics["entities"]
        .as_array_mut()
        .expect("the page lists its entities")
        .extend(extra);
    let server = FakeServer::start(vec![
        Scripted::ok(&dataset_page()),
        Scripted::ok(&relationship_page()),
        Scripted::ok(&metrics),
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

/// The elements the last load's skips name.
fn elements(catalog: &DataHubCatalog<HttpAspectReader>) -> Vec<Option<String>> {
    let report = catalog.last_report().expect("the load reports");
    report
        .skips()
        .iter()
        .map(|skip| skip.element().map(ToString::to_string))
        .collect()
}

fn count(catalog: &DataHubCatalog<HttpAspectReader>, reason: &str) -> Option<usize> {
    catalog.last_report()?.counts().get(reason).copied()
}

#[test]
fn a_metric_named_period_loads_under_the_label_its_property_gives_it() {
    let (catalog, server) = open(SETTING, vec![entity("period", Some(json!({ "string": "period_value" })))]);
    let pinned = catalog.load().expect("the labelled metric loads");
    let loaded = pinned
        .definitions()
        .metrics()
        .get(&metric("period"))
        .expect("the metric named period is served");
    assert_eq!(loaded.answer_label(), "period_value", "the decoy property is not the label");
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

    let (unread, server) = open(
        "strict: false",
        vec![entity("period", Some(json!({ "string": "period_value" })))],
    );
    let pinned = unread.load().expect("a metric left out does not refuse the load");
    assert!(!pinned.definitions().metrics().contains_key(&metric("period")));
    assert_eq!(count(&unread, "invalid_metric"), Some(1));
    drop(server.finish());
}

#[test]
fn the_property_is_found_whether_the_setting_and_the_served_urn_carry_the_prefix() {
    let prefixed = format!("urn:li:structuredProperty:{PROPERTY}");
    for setting in [PROPERTY, prefixed.as_str()] {
        for served in [PROPERTY, prefixed.as_str()] {
            let mut period = entity("period", Some(json!({ "string": "period_value" })));
            for property in period["structuredProperties"]["value"]["properties"]
                .as_array_mut()
                .expect("the entity carries its properties")
            {
                if property["propertyUrn"].as_str() == Some(prefixed.as_str()) {
                    property["propertyUrn"] = json!(served);
                }
            }
            let (catalog, server) = open(&format!("answer_label_property: {setting}"), vec![period]);
            let pinned = catalog.load().expect("the labelled metric loads");
            let loaded = pinned.definitions().metrics().get(&metric("period"));
            assert_eq!(loaded.map(Metric::answer_label), Some("period_value"), "{setting} / {served}");
            drop(server.finish());
        }
    }
}

#[test]
fn the_first_matching_property_is_the_label() {
    let mut period = entity("period", Some(json!({ "string": "first_value" })));
    period["structuredProperties"]["value"]["properties"]
        .as_array_mut()
        .expect("the entity carries its properties")
        .push(
            json!({ "propertyUrn": format!("urn:li:structuredProperty:{PROPERTY}"), "values": [{ "string": "second_value" }] }),
        );
    let (catalog, server) = open(SETTING, vec![period]);
    let pinned = catalog.load().expect("the labelled metric loads");
    let loaded = pinned.definitions().metrics().get(&metric("period"));
    assert_eq!(loaded.map(Metric::answer_label), Some("first_value"));
    drop(server.finish());
}

#[test]
fn a_label_that_is_not_a_label_skips_its_metric_and_strict_refuses_naming_it() {
    for text in ["1st", "Period", "two words", ""] {
        let value = json!({ "string": text });
        let (catalog, server) = open(SETTING, vec![entity("bad", Some(value.clone()))]);
        let pinned = catalog.load().expect("a bad label leaves its metric out and loads the rest");
        assert!(pinned.definitions().metrics().contains_key(&metric("revenue")), "{text:?}");
        assert!(!pinned.definitions().metrics().contains_key(&metric("bad")), "{text:?}");
        assert_eq!(count(&catalog, "invalid_metric"), Some(1), "{text:?}");
        assert_eq!(elements(&catalog), [Some(String::from("answer_label"))], "{text:?}");
        drop(server.finish());

        let (strict, server) = open(STRICT, vec![entity("bad", Some(value))]);
        let refused = strict.load().expect_err("strict refuses a bad label");
        assert!(refused.to_string().contains("bad"), "{text:?}: {refused:?}");
        let cause = refused.source().and_then(|cause| cause.downcast_ref::<InvalidAnswerLabel>());
        assert!(cause.is_some(), "{text:?}: {refused:?}");
        drop(server.finish());
    }
}

#[test]
fn a_property_value_that_is_not_text_skips_its_metric_and_strict_refuses() {
    let value = json!({ "numberValue": 7 });
    let (catalog, server) = open(SETTING, vec![entity("bad", Some(value.clone()))]);
    let pinned = catalog.load().expect("a value that is not text leaves its metric out");
    assert!(pinned.definitions().metrics().contains_key(&metric("revenue")));
    assert!(!pinned.definitions().metrics().contains_key(&metric("bad")));
    assert_eq!(count(&catalog, "malformed_entity"), Some(1));
    assert_eq!(elements(&catalog), [Some(String::from("answer_label"))]);
    drop(server.finish());

    let (strict, server) = open(STRICT, vec![entity("bad", Some(value))]);
    let refused = strict.load().expect_err("strict refuses a value that is not text");
    assert!(matches!(refused, DataHubError::Read { .. }), "{refused:?}");
    assert!(format!("{refused:?}").contains("answer_label"), "{refused:?}");
    drop(server.finish());
}

#[test]
fn a_metric_with_no_document_is_not_read_for_a_label() {
    let plain = without_content(entity("plain", Some(json!({ "numberValue": 7 }))));
    let (strict, server) = open(STRICT, vec![plain]);
    let pinned = strict
        .load()
        .expect("a metric that is never converted has no label to refuse");
    assert!(pinned.definitions().metrics().contains_key(&metric("revenue")));
    assert!(!pinned.definitions().metrics().contains_key(&metric("plain")));
    drop(server.finish());
}

#[test]
fn a_label_spelling_another_metric_name_leaves_out_only_the_labelled_metric() {
    let entities = || {
        vec![
            entity("a", Some(json!({ "string": "b" }))),
            entity("b", Some(json!({ "string": "b_value" }))),
        ]
    };
    let (catalog, server) = open(SETTING, entities());
    let pinned = catalog.load().expect("the consistency refusal leaves one metric out");
    let metrics = pinned.definitions().metrics();
    assert!(metrics.contains_key(&metric("b")) && metrics.contains_key(&metric("revenue")));
    assert!(!metrics.contains_key(&metric("a")));
    assert_eq!(count(&catalog, "inconsistent_metric"), Some(1));
    drop(server.finish());

    let (strict, server) = open(STRICT, entities());
    let refused = strict.load().expect_err("strict refuses the load");
    assert!(
        matches!(
            &refused,
            DataHubError::Inconsistent {
                cause: InconsistentDefinitions::MetricLabelSpellsName { metric, other }
            } if metric.as_str() == "a" && other.as_str() == "b"
        ),
        "{refused:?}"
    );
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
