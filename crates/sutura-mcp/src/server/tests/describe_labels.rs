//! `describe_catalog` names the column a labelled metric or dimension answers under, on both halves
//! of its result, and leaves every other entry's text and JSON exactly as it was.

use std::collections::BTreeSet;

use sutura_app::prompt::CatalogProse;
use sutura_domain::capabilities::MetadataCapabilities;
use sutura_domain::catalog::{AnswerLabel, Audience, Definitions, Description, Dimension, Metric, MetricIdentity, Model};
use sutura_domain::knowledge::Knowledge;
use sutura_domain::measure::{AggregatedColumn, Measure, Term};
use sutura_domain::model::{Aggregate, ColumnName, DimensionName, Grain, MetricName, ModelName, TableName};
use sutura_domain::pinned::view::ScopedView;
use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

use crate::testing::source;
use crate::wire::CatalogContent;

fn column(raw: &str) -> ColumnName {
    ColumnName::parse(raw).expect("a test column is a column")
}

fn label(raw: &str) -> AnswerLabel {
    AnswerLabel::parse(raw).expect("a test label is a label")
}

fn dimension(name: &str, label: Option<AnswerLabel>) -> Dimension {
    let declared = Dimension::new(
        DimensionName::parse(name).expect("a test dimension is a dimension"),
        column("term"),
        None,
        None,
        Description::default(),
    );
    match label {
        Some(label) => declared.with_answer_label(label),
        None => declared,
    }
}

fn subscriptions(name: &str, label: Option<AnswerLabel>, dimensions: Vec<Dimension>) -> Metric {
    let named = MetricIdentity::from(MetricName::parse(name).expect("a test metric is a metric"));
    Metric::new(
        match label {
            Some(label) => named.answered_as(label),
            None => named,
        },
        ModelName::parse("subscriptions").expect("a test model is a model"),
        Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("mrr")))),
        Vec::new(),
        column("month"),
        BTreeSet::from([Grain::Month]),
        dimensions,
        None,
        Description::default(),
        Audience::Open,
    )
    .expect("the test dimensions are distinct")
}

/// `period`, answered as `period_value`, over a dimension `period` answered as `period_kind` and a
/// dimension `region` with no label; and `revenue`, with no label, over the same `region`.
fn bundle() -> PinnedDefinitions {
    let model = Model::new(
        ModelName::parse("subscriptions").expect("a test model is a model"),
        source(),
        TableName::parse("subscriptions").expect("a test table is a table"),
        BTreeSet::from([column("mrr"), column("month"), column("term")]),
        Description::default(),
    );
    let period = subscriptions(
        "period",
        Some(label("period_value")),
        vec![dimension("period", Some(label("period_kind"))), dimension("region", None)],
    );
    let revenue = subscriptions("revenue", None, vec![dimension("region", None)]);
    let definitions = Definitions::assemble(vec![model], vec![], vec![period, revenue]).expect("the test bundle is consistent");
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

#[test]
fn a_labelled_entry_names_its_answer_column_and_an_unlabelled_one_is_unchanged() {
    let pinned = bundle();
    let content = CatalogContent::of(&ScopedView::everything(&pinned), CatalogProse::Quoted, None);

    let text = content.as_text();
    assert!(
        text.contains("\nperiod\n  model: subscriptions\n  answered as period_value\n  grains: month\n"),
        "{text}"
    );
    assert!(
        text.contains("\n  dimension period (groupable, any value, answered as period_kind)"),
        "{text}"
    );
    assert!(
        text.contains("\nrevenue\n  model: subscriptions\n  grains: month\n  dimension region (groupable, any value)\n"),
        "{text}"
    );
    assert_eq!(text.matches("answered as").count(), 2, "{text}");

    let json = serde_json::to_value(&content).expect("the catalog serializes");
    let entry = |name: &str| {
        json["metrics"]
            .as_array()
            .expect("metrics is a list")
            .iter()
            .find(|metric| metric["name"] == name)
            .unwrap_or_else(|| panic!("{name} is listed: {json}"))
    };
    let period = entry("period");
    assert_eq!(period["answer_label"], "period_value", "{json}");
    assert_eq!(period["dimensions"][0]["answer_label"], "period_kind", "{json}");
    assert!(period["dimensions"][1].get("answer_label").is_none(), "{json}");
    assert!(entry("revenue").get("answer_label").is_none(), "{json}");
    assert!(entry("revenue")["dimensions"][0].get("answer_label").is_none(), "{json}");
}
