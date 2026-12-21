//! Builders the answer-label cells share: a metric and a dimension that may carry a label.

use super::*;
use crate::catalog::MetricIdentity;
use crate::model::AnswerLabel;

pub(super) fn label(raw: &str) -> AnswerLabel {
    AnswerLabel::parse(raw).expect("a test label is a label")
}

/// A dimension on `region_code`, answered under `answer` when one is given.
pub(super) fn dimension_as(name: &str, answer: Option<&str>) -> Dimension {
    let dimension = dimension(name, "region_code", None, None);
    match answer {
        Some(raw) => dimension.with_answer_label(label(raw)),
        None => dimension,
    }
}

/// The `sum(amount_cents)` metric [`declaring`] builds, answered under `answer` when one is given.
pub(super) fn metric_as(name: &str, answer: Option<&str>, dimensions: Vec<Dimension>) -> Result<Metric, InconsistentDefinitions> {
    let identity = MetricIdentity::from(metric_name(name));
    let identity = match answer {
        Some(raw) => identity.answered_as(label(raw)),
        None => identity,
    };
    Metric::new(
        identity,
        model_name("orders"),
        Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount_cents")))),
        Vec::new(),
        column("order_date"),
        BTreeSet::from([Grain::Month]),
        dimensions,
        None,
        Description::default(),
        Audience::Open,
    )
}

/// `orders` over a table named `table`, with every column the cells read.
pub(super) fn assemble_over(table: &str, metrics: Vec<Metric>) -> Result<Definitions, InconsistentDefinitions> {
    let orders = model_over("orders", "local", table, &["amount_cents", "order_date", "region_code"]);
    Definitions::assemble(vec![orders], Vec::new(), metrics)
}

pub(super) fn assemble(metrics: Vec<Metric>) -> Result<Definitions, InconsistentDefinitions> {
    assemble_over("orders_table", metrics)
}
