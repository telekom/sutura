//! The labels a metric and its dimensions are projected under in an answer, and the rules that keep
//! them apart.
//!
//! An entry is asked for by its name and answered under its **effective label**: the declared
//! [`AnswerLabel`](crate::model::AnswerLabel), or the name when none is declared. Every comparison here folds case under
//! [`IdentifierCase::COARSEST`](crate::model::IdentifierCase::COARSEST), for the reason that type carries. The refusals are the ones
//! `docs/adr/20261221055826-answer-labels.md` lists, and `Metric::new` and `Definitions::assemble` call them.

use std::collections::BTreeMap;

use super::{Dimension, InconsistentDefinitions, Metric, TIME_BUCKET_LABEL};
use crate::model::{DimensionName, IdentifierCase, MetricName};

fn folds(left: &str, right: &str) -> bool {
    IdentifierCase::COARSEST.names_one_thing(left, right)
}

/// Whether a label would be projected beside the time bucket's under one label.
pub(super) fn shadows_time_bucket(label: &str) -> bool {
    folds(label, TIME_BUCKET_LABEL)
}

/// Whether two dimensions of one metric cannot both be asked for and answered unambiguously: their
/// names fold together, their labels do, or one's label spells the other's name.
pub(super) fn dimensions_clash(left: &Dimension, right: &Dimension) -> bool {
    spellings(left)
        .into_iter()
        .any(|one| spellings(right).into_iter().any(|other| folds(one, other)))
}

fn spellings(dimension: &Dimension) -> [&str; 2] {
    [dimension.name.as_str(), dimension.answer_label()]
}

/// A dimension's labels against the time bucket's and the measure's.
///
/// Two columns with one label is not a modelling opinion, it is a result set a caller cannot read
/// by name, so it is caught at load rather than as a query-time refusal for something the caller did
/// not choose. A dimension's NAME may equal the metric's name when one of them is labelled, and its
/// LABEL may not spell either of the metric's.
pub(super) fn check_dimension(metric: &Metric, dimension: &Dimension) -> Result<(), InconsistentDefinitions> {
    if shadows_time_bucket(dimension.answer_label()) {
        return Err(InconsistentDefinitions::DimensionShadowsTimeBucket {
            metric: metric.name.clone(),
            dimension: dimension.name.clone(),
        });
    }
    let label = dimension.answer_label();
    let spells_labelled_metric = metric.answer_label.is_some() && folds(dimension.name.as_str(), metric.answer_label());
    if folds(label, metric.answer_label()) || folds(label, metric.name.as_str()) || spells_labelled_metric {
        return Err(InconsistentDefinitions::DimensionShadowsMeasure {
            metric: metric.name.clone(),
            dimension: dimension.name.clone(),
        });
    }
    Ok(())
}

/// No two metrics share an effective label once case is folded, which the map's exact keys cannot
/// see. Grouped by ASCII-lowercase label, and the first group of two or more is refused whole.
/// Agreement with [`IdentifierCase::COARSEST`] rests on a label being identifier text, and a test
/// spot-checks five pairs against it rather than proving it.
pub(super) fn check_metrics_fold_apart(metrics: &BTreeMap<MetricName, Metric>) -> Result<(), InconsistentDefinitions> {
    let mut folded: BTreeMap<String, Vec<&MetricName>> = BTreeMap::new();
    for metric in metrics.values() {
        folded
            .entry(metric.answer_label().to_ascii_lowercase())
            .or_default()
            .push(&metric.name);
    }
    folded.into_values().find(|group| group.len() > 1).map_or(Ok(()), |group| {
        Err(InconsistentDefinitions::MetricsOneLabel {
            metrics: group.into_iter().cloned().collect(),
        })
    })
}

/// The first metric to project a dimension, and the label it used.
type FirstProjection<'a> = (&'a MetricName, &'a str);

/// One dimension name has one effective label across the catalog.
///
/// A question over several metrics groups their legs by the dimension's label, and plans stacked on
/// two labels refuse at query time for a key the caller did not choose. The comparison is exact: a
/// label that differs only in case is still a second column name to a reader of the answer.
pub(super) fn check_dimension_labels_agree(metrics: &BTreeMap<MetricName, Metric>) -> Result<(), InconsistentDefinitions> {
    let mut seen: BTreeMap<&DimensionName, FirstProjection> = BTreeMap::new();
    for metric in metrics.values() {
        for dimension in metric.dimensions.values() {
            let label = dimension.answer_label();
            let (first, first_label) = *seen.entry(&dimension.name).or_insert((&metric.name, label));
            if first_label != label {
                return Err(InconsistentDefinitions::DimensionLabelsDisagree {
                    dimension: dimension.name.clone(),
                    first: first.clone(),
                    second: metric.name.clone(),
                });
            }
        }
    }
    Ok(())
}
