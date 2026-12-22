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

/// The most times one load is assembled: the first, and one more for each such refusal.
pub(crate) const MAX_ASSEMBLIES: usize = 32;

/// Assembles, and while the consistency check refuses over a defect in a metric's own declaration or
/// a collision between metric names or labels, assembles again without the metrics it names.
/// `retries` is how many more assemblies are allowed: once spent, a load the check still refuses is
/// [`DataHubError::Reassembly`].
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
    /// is caused by one metric's own declaration excludes that metric, with the dimension, column or
    /// label it names as the element, or `metric` where it names none. A variant that says two names
    /// or labels collide excludes every metric of a folded group or a disagreeing pair, so that no
    /// twin is kept by order, and `MetricLabelSpellsName` names two metrics and excludes only
    /// `metric`.
    ///
    /// A variant raised for a model or a relationship is refused as before, and so are
    /// `UnknownModel` and `UnknownTermModel`: each names a model the catalog does not declare at all,
    /// which `docs/adr/20261202183857-datahub-graceful-load.md` keeps a refusal.
    /// `UnknownRelationship` is raised only for one metric's dimension (`consistency.rs`,
    /// `check_dimension`), whether the relationship was never declared, the reader dropped it, or the
    /// load dropped it because its model was dropped or scoped out, so it excludes the metric. `SharedCalendarNotReachable` is raised for a calendar model the
    /// catalog does not declare as well as for a missing relationship, so it stays a refusal.
    /// `DuplicateDimension`, `TwoDimensionsOneLabel` and `MetricShadowsTimeBucket` are raised only by
    /// `Metric::new`, which `convert_metric` already skips on.
    pub(crate) fn absorb(&mut self, cause: &InconsistentDefinitions) -> bool {
        use InconsistentDefinitions as Cause;
        match cause {
            Cause::DimensionShadowsTimeBucket { metric, dimension }
            | Cause::DimensionShadowsMeasure { metric, dimension }
            | Cause::UnknownDimensionColumn { metric, dimension, .. }
            | Cause::UnknownRelationship { metric, dimension, .. }
            | Cause::RelationshipNotFromMetricModel { metric, dimension, .. }
            | Cause::JoinWouldDuplicateRows { metric, dimension, .. }
            | Cause::ChainDoesNotJoinUp { metric, dimension, .. }
            | Cause::EmptyAllowlist { metric, dimension }
            | Cause::TooManyValues { metric, dimension, .. } => self.exclude(metric, dimension.as_str()),
            Cause::UnknownMeasureColumn { metric, column, .. }
            | Cause::UnknownRequiredFilterColumn { metric, column, .. }
            | Cause::UnknownTimeColumn { metric, column, .. } => self.exclude(metric, column.as_str()),
            Cause::LabelShadowsTable { metric, label, .. } => self.exclude(metric, label),
            Cause::DuplicateMetric { metric }
            | Cause::MetricLabelSpellsName { metric, .. }
            | Cause::NoGrains { metric }
            | Cause::AnchorOnCrossModelRatio { metric }
            | Cause::CrossModelTermHasNoEmptyValue { metric, .. }
            | Cause::CrossModelTermDoesNotReaggregate { metric, .. }
            | Cause::SharedCalendarsShareASource { metric, .. }
            | Cause::NoSharedCalendarOnSource { metric, .. }
            | Cause::SharedCalendarsDisagreeOnTimeType { metric, .. } => self.exclude(metric, "metric"),
            Cause::MetricsOneLabel { metrics } | Cause::MetricsOneName { metrics } => self.exclude_all(metrics),
            Cause::DimensionLabelsDisagree { first, second, .. } => self.exclude_all([first, second]),
            Cause::DuplicateModel { .. }
            | Cause::DuplicateRelationship { .. }
            | Cause::UnknownPrimaryKeyColumn { .. }
            | Cause::DuplicateDimension { .. }
            | Cause::UnknownModel { .. }
            | Cause::UnknownTermModel { .. }
            | Cause::RelationshipFromUnknownModel { .. }
            | Cause::RelationshipToUnknownModel { .. }
            | Cause::RelationshipUnknownColumn { .. }
            | Cause::RelationshipComparisonContradicted { .. }
            | Cause::RelationshipObjectStoreModel { .. }
            | Cause::TwoDimensionsOneLabel { .. }
            | Cause::MetricShadowsTimeBucket { .. }
            | Cause::DefinitionsTooLarge { .. }
            | Cause::SharedCalendarNotReachable { .. } => false,
        }
    }
}
