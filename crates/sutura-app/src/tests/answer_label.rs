//! An anchor is read from the column its metric is answered under, which is the declared label and
//! not the name the metric is asked for by.

use std::collections::BTreeSet;

use sutura_domain::capabilities::MetadataCapabilities;
use sutura_domain::catalog::{
    Anchor, AnchorValue, AnswerLabel, Audience, Definitions, Description, Metric, MetricIdentity, Model,
};
use sutura_domain::knowledge::Knowledge;
use sutura_domain::measure::{AggregatedColumn, Measure, Term};
use sutura_domain::model::{Aggregate, ColumnName, Grain, ModelName, TableName};
use sutura_domain::pinned::{
    AnchorCheck, Contribution, ContributionManifest, DefinitionVersion, NotExecutedReason, PinnedDefinitions,
};
use sutura_domain::warehouse::{RowSet, Value};

use super::{june, metric, shared, source};
use crate::tests_support::FixedWarehouse;
use crate::{Warehouses, verify_anchors};

/// The one-metric bundle of [`super::bundle`], with the metric answered under `label`.
fn answered_as(label: &str) -> PinnedDefinitions {
    let column = |raw: &str| ColumnName::parse(raw).expect("a test column is a column");
    let model = Model::new(
        ModelName::parse("orders").expect("a test model is a model"),
        source(),
        TableName::parse("orders").expect("a test table is a table"),
        BTreeSet::from([column("amount_cents"), column("order_date")]),
        Description::default(),
    );
    let revenue = Metric::new(
        MetricIdentity::from(metric()).answered_as(AnswerLabel::parse(label).expect("a test label is a label")),
        ModelName::parse("orders").expect("a test model is a model"),
        Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount_cents")))),
        Vec::new(),
        column("order_date"),
        BTreeSet::from([Grain::Month]),
        Vec::new(),
        Some(Anchor::new(
            june(),
            AnchorValue::parse("197122").expect("a test anchor value is a value"),
        )),
        Description::default(),
        Audience::Open,
    )
    .expect("no dimensions to collide");
    let definitions = Definitions::assemble(vec![model], vec![], vec![revenue]).expect("the test bundle is consistent");
    PinnedDefinitions::pin(
        DefinitionVersion::parse("test-1").expect("a test version is a version"),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source(), Contribution::of(MetadataCapabilities::nothing())),
    )
    .expect("the test definitions hash")
}

fn checked_against(pinned: &PinnedDefinitions, column: &str) -> AnchorCheck {
    let rows = RowSet::new(vec![String::from(column)], vec![vec![Value::Integer(197_122)]])
        .expect("one column and one cell is rectangular");
    let report = verify_anchors(pinned, &Warehouses::of(FixedWarehouse::answering(source(), shared(), rows)));
    report
        .checks()
        .get(&metric())
        .expect("the anchored metric was checked")
        .clone()
}

#[test]
fn a_labelled_metrics_anchor_is_read_from_its_label_column() {
    let pinned = answered_as("revenue_total");
    assert_eq!(checked_against(&pinned, "revenue_total"), AnchorCheck::Matched);
    assert_eq!(
        checked_against(&pinned, "revenue"),
        AnchorCheck::NotExecuted {
            reason: NotExecutedReason::NoMeasureColumn {
                label: String::from("revenue_total")
            }
        },
        "the column is the label, so a column named by the metric's name is not the measure"
    );
}
