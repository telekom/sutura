//! `GET /v1/catalog` names the column a labelled metric or dimension answers under, and leaves every
//! other entry's JSON exactly as it was.

use std::collections::BTreeSet;

use axum::body::Body;
use axum::http::StatusCode;
use sutura_config::Environment;
use sutura_domain::capabilities::MetadataCapabilities;
use sutura_domain::catalog::{AnswerLabel, Audience, Definitions, Dimension, Metric, MetricIdentity, Model};
use sutura_domain::knowledge::Knowledge;
use sutura_domain::measure::{AggregatedColumn, Measure, Term};
use sutura_domain::model::{Aggregate, DimensionName, Grain, MetricName, ModelName, TableName};
use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

use super::{over, settings};
use crate::testing::{call, column, description, fake_warehouse, request, source};

/// Two metrics over `orders`: `period`, answered as `period_value`, and `revenue`, unlabelled. Each has
/// a dimension `region` with no label. `period` also has a dimension `period` answered as `period_kind`.
fn bundle() -> PinnedDefinitions {
    let region = || {
        Dimension::new(
            DimensionName::parse("region").expect("a test dimension is a dimension"),
            column("channel"),
            None,
            None,
            description(""),
        )
    };
    let kind = Dimension::new(
        DimensionName::parse("period").expect("a test dimension is a dimension"),
        column("channel"),
        None,
        None,
        description(""),
    )
    .with_answer_label(AnswerLabel::parse("period_kind").expect("a test label is a label"));
    let over_orders = |identity: MetricIdentity, dimensions: Vec<Dimension>| {
        Metric::new(
            identity,
            ModelName::parse("orders").expect("a test model is a model"),
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount_cents")))),
            Vec::new(),
            column("order_date"),
            BTreeSet::from([Grain::Day]),
            dimensions,
            None,
            description(""),
            Audience::Open,
        )
        .expect("the test dimensions are distinct")
    };
    let identity = |name: &str| MetricIdentity::from(MetricName::parse(name).expect("a test metric is a metric"));
    let metrics = vec![
        over_orders(
            identity("period").answered_as(AnswerLabel::parse("period_value").expect("a test label is a label")),
            vec![kind, region()],
        ),
        over_orders(identity("revenue"), vec![region()]),
    ];
    let model = Model::new(
        ModelName::parse("orders").expect("a test model is a model"),
        source(),
        TableName::parse("orders").expect("a test table is a table"),
        BTreeSet::from([column("amount_cents"), column("order_date"), column("channel")]),
        description(""),
    );
    let definitions = Definitions::assemble(vec![model], vec![], metrics).expect("the test bundle is consistent");
    PinnedDefinitions::pin(
        DefinitionVersion::parse("test-1").expect("a test version is a version"),
        definitions.clone(),
        Knowledge::none(),
        ContributionManifest::single(
            source(),
            Contribution::of(MetadataCapabilities::produced(&definitions, &Knowledge::none())),
        ),
    )
    .expect("the test definitions hash")
}

#[tokio::test]
async fn a_labelled_entry_carries_its_answer_label_and_an_unlabelled_one_is_unchanged() {
    let app = over(bundle(), fake_warehouse(), settings(Environment::Development, ""));
    let (status, body) = call(&app, request("GET", "/v1/catalog", None, Body::empty())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let parsed: serde_json::Value = serde_json::from_str(&body).expect("a catalog body is JSON");
    let entry = |name: &str| {
        parsed["metrics"]
            .as_array()
            .expect("metrics is an array")
            .iter()
            .find(|metric| metric["name"] == name)
            .unwrap_or_else(|| panic!("{name} is listed: {body}"))
    };
    let period = entry("period");
    assert_eq!(period["answer_label"], "period_value", "{body}");
    assert_eq!(period["dimensions"][0]["name"], "period", "{body}");
    assert_eq!(period["dimensions"][0]["answer_label"], "period_kind", "{body}");
    assert_eq!(
        period["dimensions"][1],
        serde_json::json!({ "name": "region", "description": "", "filterable": false }),
        "an unlabelled dimension keeps its keys: {body}"
    );
    let revenue = entry("revenue");
    assert!(revenue.get("answer_label").is_none(), "{body}");
    assert_eq!(
        revenue["dimensions"][0],
        serde_json::json!({ "name": "region", "description": "", "filterable": false }),
        "{body}"
    );
}
