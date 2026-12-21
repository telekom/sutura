//! The prompt tells an agent which column a labelled metric or dimension answers under, and says
//! nothing of the kind about an entry that has no label.

use std::collections::BTreeSet;

use sutura_domain::catalog::{AnswerLabel, Audience, Definitions, Description, Dimension, Metric, MetricIdentity, Model};
use sutura_domain::measure::{AggregatedColumn, Measure, Term};
use sutura_domain::model::{Aggregate, Grain, ModelName};

use super::{CatalogProse, PromptInputs, ScopedView, Tool, column, declared_value, dimension_name, metric_name, pin, render};
use sutura_domain::knowledge::Knowledge;

fn label(raw: &str) -> AnswerLabel {
    AnswerLabel::parse(raw).expect("a test label is a label")
}

fn region() -> Dimension {
    Dimension::new(
        dimension_name("region"),
        column("region_col"),
        None,
        Some(BTreeSet::from([declared_value("north")])),
        Description::default(),
    )
}

fn metric(identity: MetricIdentity, dimensions: Vec<Dimension>) -> Metric {
    Metric::new(
        identity,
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

fn prompt_of(metrics: Vec<Metric>) -> String {
    let model = Model::new(
        ModelName::parse("subscriptions").expect("a test model is a model"),
        sutura_domain::model::SourceName::parse("local").expect("a test source is a source"),
        sutura_domain::model::TableName::parse("subscriptions").expect("a test table is a table"),
        BTreeSet::from([column("mrr"), column("month"), column("region_col"), column("term")]),
        Description::default(),
    );
    let definitions = Definitions::assemble(vec![model], vec![], metrics).expect("the test bundle is consistent");
    let pinned = pin(definitions, Knowledge::none());
    render(
        &ScopedView::everything(&pinned),
        &PromptInputs::new(Tool::ALL, CatalogProse::Quoted, None),
    )
}

#[test]
fn a_labelled_entry_states_its_answer_column_and_an_unlabelled_one_does_not() {
    let kind = Dimension::new(dimension_name("period"), column("term"), None, None, Description::default())
        .with_answer_label(label("period_kind"));
    let text = prompt_of(vec![
        metric(
            MetricIdentity::from(metric_name("period")).answered_as(label("period_value")),
            vec![kind, region()],
        ),
        metric(MetricIdentity::from(metric_name("revenue")), vec![region()]),
    ]);
    assert!(text.contains("- Answered as `period_value`\n"), "{text}");
    assert!(
        text.contains("  - `period` (answered as `period_kind`) - group by only"),
        "{text}"
    );
    assert_eq!(
        text.matches("nswered as").count(),
        2,
        "only the two labelled entries say it: {text}"
    );
    assert!(
        text.contains("\n  - `region` - group by or filter. Values: north\n"),
        "{text}"
    );
}

#[test]
fn the_top_bullet_says_the_bucket_wins_only_where_an_entry_is_named_period() {
    let named_period = prompt_of(vec![metric(
        MetricIdentity::from(metric_name("period")).answered_as(label("period_value")),
        Vec::new(),
    )]);
    assert!(flowed(&named_period).contains(NOTE), "{named_period}");
    let other = prompt_of(vec![metric(
        MetricIdentity::from(metric_name("revenue")).answered_as(label("revenue_total")),
        Vec::new(),
    )]);
    assert!(other.contains("- Answered as `revenue_total`\n"), "{other}");
    assert!(!flowed(&other).contains(NOTE), "{other}");
}

fn plain(name: &str) -> Dimension {
    Dimension::new(dimension_name(name), column("term"), None, None, Description::default())
}

const NOTE: &str = "`by: period` always ranks by the time bucket, never by a metric or dimension named `period`.";

fn flowed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn a_dimension_named_period_alone_adds_the_top_sentence() {
    let kind = plain("period").with_answer_label(label("period_kind"));
    let text = prompt_of(vec![metric(MetricIdentity::from(metric_name("revenue")), vec![kind])]);
    assert!(flowed(&text).contains(NOTE), "{text}");
}

#[test]
fn a_metric_named_period_in_another_case_adds_the_top_sentence() {
    let text = prompt_of(vec![metric(
        MetricIdentity::from(metric_name("Period")).answered_as(label("period_value")),
        Vec::new(),
    )]);
    assert!(flowed(&text).contains(NOTE), "{text}");
}

#[test]
fn a_label_equal_to_the_name_says_nothing_and_one_differing_in_case_is_shown() {
    let same = plain("region").with_answer_label(label("region"));
    let cased = plain("zone").with_answer_label(label("Zone"));
    let text = prompt_of(vec![
        metric(MetricIdentity::from(metric_name("revenue")), vec![same, cased]),
        metric(
            MetricIdentity::from(metric_name("headcount")).answered_as(label("headcount")),
            Vec::new(),
        ),
    ]);
    assert!(text.contains("\n  - `region` - group by only"), "{text}");
    assert!(text.contains("\n  - `zone` (answered as `Zone`) - group by only"), "{text}");
    assert_eq!(text.matches("nswered as").count(), 1, "{text}");
}
