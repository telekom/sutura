//! Shared test fixture for the served listings of an answer label, on both transports: one metric and
//! one dimension named like the time bucket and answered under another label, beside entries with none.

use std::collections::BTreeSet;

use crate::capabilities::MetadataCapabilities;
use crate::catalog::{AnswerLabel, Audience, Definitions, Description, Dimension, Metric, MetricIdentity, Model};
use crate::knowledge::Knowledge;
use crate::measure::{AggregatedColumn, Measure, Term};
use crate::model::{Aggregate, ColumnName, DimensionName, Grain, MetricName, ModelName, SourceName, TableName};
use crate::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

type FixtureError = Box<dyn core::error::Error + Send + Sync>;

/// Over the source `local`, one model `subscriptions` and two metrics.
///
/// `period` is answered as `period_value`, over a dimension `period` answered as `period_kind` and a
/// dimension `region` with no label. `revenue` has no label, over the same unlabelled `region`.
pub fn answer_label_bundle() -> Result<PinnedDefinitions, FixtureError> {
    let column = ColumnName::parse;
    let dimension = |name: &str| -> Result<Dimension, FixtureError> {
        Ok(Dimension::new(
            DimensionName::parse(name)?,
            column("term")?,
            None,
            None,
            Description::default(),
        ))
    };
    let metric = |identity: MetricIdentity, dimensions| -> Result<Metric, FixtureError> {
        Ok(Metric::new(
            identity,
            ModelName::parse("subscriptions")?,
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("mrr")?))),
            Vec::new(),
            column("month")?,
            BTreeSet::from([Grain::Month]),
            dimensions,
            None,
            Description::default(),
            Audience::Open,
        )?)
    };
    let source = SourceName::parse("local")?;
    let model = Model::new(
        ModelName::parse("subscriptions")?,
        source.clone(),
        TableName::parse("subscriptions")?,
        BTreeSet::from([column("mrr")?, column("month")?, column("term")?]),
        Description::default(),
    );
    let period = metric(
        MetricIdentity::from(MetricName::parse("period")?).answered_as(AnswerLabel::parse("period_value")?),
        vec![
            dimension("period")?.with_answer_label(AnswerLabel::parse("period_kind")?),
            dimension("region")?,
        ],
    )?;
    let revenue = metric(
        MetricIdentity::from(MetricName::parse("revenue")?),
        vec![dimension("region")?],
    )?;
    let definitions = Definitions::assemble(vec![model], vec![], vec![period, revenue])?;
    Ok(PinnedDefinitions::pin(
        DefinitionVersion::parse("test-1")?,
        definitions.clone(),
        Knowledge::none(),
        ContributionManifest::single(
            source,
            Contribution::of(MetadataCapabilities::produced(&definitions, &Knowledge::none())),
        ),
    )?)
}
