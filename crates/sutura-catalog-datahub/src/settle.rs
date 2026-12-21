//! The metrics a refused assembly names, which a load leaves out and assembles again without.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use sutura_domain::catalog::InconsistentDefinitions;
use sutura_domain::model::MetricName;

#[cfg(feature = "http")]
use crate::LoadedSearchMap;
use crate::document::Snapshot;
use crate::report::{ElementPath, Skip};
use crate::{AspectReader, Assembly, DataHubCatalog, DataHubError};

/// The most times one load is assembled: the first, and one more for each refusal that names a metric.
pub(crate) const MAX_ASSEMBLIES: usize = 32;

/// Assembles, and while the consistency check refuses with a collision between metric names or
/// labels, assembles again without the metrics it names. `retries` is how many more assemblies are
/// allowed: once spent, a load the check still refuses is [`DataHubError::Reassembly`].
///
/// `strict` assembles once, so the first refusal stays [`DataHubError::Inconsistent`] naming its
/// cause, as every other skip does under `strict`.
pub(crate) fn settle<R>(
    catalog: &DataHubCatalog<R>,
    snapshot: &Snapshot,
    reader_skips: &[Skip],
    excluded: &mut Exclusions,
    retries: usize,
    #[cfg(feature = "http")] loaded: &mut LoadedSearchMap,
) -> Assembly
where
    R: AspectReader,
{
    match catalog.assemble_once(
        snapshot,
        reader_skips,
        excluded,
        #[cfg(feature = "http")]
        loaded,
    ) {
        Err(DataHubError::Inconsistent { cause }) if !catalog.strict && excluded.absorb(&cause) => {
            let Some(retries) = retries.checked_sub(1) else {
                return Err(DataHubError::Reassembly { cause });
            };
            settle(
                catalog,
                snapshot,
                reader_skips,
                excluded,
                retries,
                #[cfg(feature = "http")]
                loaded,
            )
        }
        outcome => outcome,
    }
}

/// The metrics a refused assembly named, each with the element its skip names.
#[derive(Debug, Default)]
pub(crate) struct Exclusions(BTreeMap<MetricName, ElementPath>);

impl Exclusions {
    pub(crate) fn element(&self, metric: &MetricName) -> Option<&ElementPath> {
        self.0.get(metric)
    }

    fn exclude(&mut self, metric: &MetricName, element: &str) -> bool {
        match self.0.entry(metric.clone()) {
            Entry::Vacant(slot) => {
                slot.insert(ElementPath::new(element));
                true
            }
            Entry::Occupied(_) => false,
        }
    }

    fn exclude_all<'a>(&mut self, metrics: impl IntoIterator<Item = &'a MetricName>) -> bool {
        let mut added = false;
        for metric in metrics {
            added |= self.exclude(metric, "metric");
        }
        added
    }

    /// Whether `cause` names a metric not yet excluded, which is now.
    ///
    /// Every variant is listed, so a variant the domain adds is a compile error here. A variant that
    /// says two names or labels collide excludes the metric it names, or every metric of a folded
    /// group or a disagreeing pair, so that no twin is kept by order. `MetricLabelSpellsName` names
    /// two metrics and excludes only `metric`. Every other variant is refused as before. `DuplicateDimension`,
    /// `TwoDimensionsOneLabel` and `MetricShadowsTimeBucket` are raised only by `Metric::new`, which
    /// `convert_metric` already skips on.
    pub(crate) fn absorb(&mut self, cause: &InconsistentDefinitions) -> bool {
        use InconsistentDefinitions as Cause;
        match cause {
            Cause::DimensionShadowsTimeBucket { metric, dimension } | Cause::DimensionShadowsMeasure { metric, dimension } => {
                self.exclude(metric, dimension.as_str())
            }
            Cause::LabelShadowsTable { metric, label, .. } => self.exclude(metric, label),
            Cause::DuplicateMetric { metric } | Cause::MetricLabelSpellsName { metric, .. } => self.exclude(metric, "metric"),
            Cause::MetricsOneLabel { metrics } | Cause::MetricsOneName { metrics } => self.exclude_all(metrics),
            Cause::DimensionLabelsDisagree { first, second, .. } => self.exclude_all([first, second]),
            Cause::DuplicateModel { .. }
            | Cause::DuplicateRelationship { .. }
            | Cause::UnknownPrimaryKeyColumn { .. }
            | Cause::DuplicateDimension { .. }
            | Cause::UnknownModel { .. }
            | Cause::UnknownTermModel { .. }
            | Cause::UnknownMeasureColumn { .. }
            | Cause::UnknownRequiredFilterColumn { .. }
            | Cause::UnknownTimeColumn { .. }
            | Cause::NoGrains { .. }
            | Cause::UnknownRelationship { .. }
            | Cause::RelationshipFromUnknownModel { .. }
            | Cause::RelationshipToUnknownModel { .. }
            | Cause::RelationshipUnknownColumn { .. }
            | Cause::RelationshipComparisonContradicted { .. }
            | Cause::RelationshipObjectStoreModel { .. }
            | Cause::UnknownDimensionColumn { .. }
            | Cause::RelationshipNotFromMetricModel { .. }
            | Cause::JoinWouldDuplicateRows { .. }
            | Cause::ChainDoesNotJoinUp { .. }
            | Cause::EmptyAllowlist { .. }
            | Cause::TooManyValues { .. }
            | Cause::TwoDimensionsOneLabel { .. }
            | Cause::MetricShadowsTimeBucket { .. }
            | Cause::DefinitionsTooLarge { .. }
            | Cause::SharedCalendarNotReachable { .. }
            | Cause::SharedCalendarsShareASource { .. }
            | Cause::NoSharedCalendarOnSource { .. }
            | Cause::SharedCalendarsDisagreeOnTimeType { .. }
            | Cause::CrossModelTermHasNoEmptyValue { .. }
            | Cause::CrossModelTermDoesNotReaggregate { .. }
            | Cause::AnchorOnCrossModelRatio { .. } => false,
        }
    }
}
