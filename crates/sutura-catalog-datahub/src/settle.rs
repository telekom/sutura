//! The metrics and relationships a refused assembly names, which a load leaves out and assembles
//! again without.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use sutura_domain::catalog::InconsistentDefinitions;
use sutura_domain::model::{MetricName, RelationshipName};

#[cfg(feature = "http")]
use crate::LoadedSearchMap;
use crate::document::{RelationshipAspect, Snapshot};
use crate::report::{ElementPath, Skip, SkipReason};
use crate::{AspectReader, Assembly, DataHubCatalog, DataHubError};

/// Assembles, and while the consistency check refuses over one metric or one relationship, leaves
/// that element out and assembles again.
///
/// Every round that continues leaves out a name it had not left out before, and a name is a metric
/// or a relationship of `snapshot`, so a load takes at most one assembly more than `snapshot` has
/// metrics and relationships. That bound is [`Exclusions::allowed`]; reaching it is
/// [`DataHubError::Reassembly`], as is a refusal that names an element already left out.
///
/// A refusal that is not one element's defect (see [`Exclusions::absorb`]) is returned as it is.
/// `strict` assembles once, so the first refusal stays [`DataHubError::Inconsistent`] naming its
/// cause, as every other skip does under `strict`.
pub(crate) fn settle<R>(
    catalog: &DataHubCatalog<R>,
    snapshot: &Snapshot,
    reader_skips: &[Skip],
    #[cfg(feature = "http")] loaded: &mut LoadedSearchMap,
) -> Assembly
where
    R: AspectReader,
{
    settle_with(catalog.strict, Exclusions::allowed(snapshot), |excluded| {
        catalog.assemble_once(
            snapshot,
            reader_skips,
            excluded,
            #[cfg(feature = "http")]
            loaded,
        )
    })
}

/// [`settle`] over any assembly, with `allowed` as the most names it may leave out.
pub(crate) fn settle_with(strict: bool, mut allowed: usize, mut assemble: impl FnMut(&Exclusions) -> Assembly) -> Assembly {
    let mut excluded = Exclusions::default();
    loop {
        let cause = match assemble(&excluded) {
            Err(DataHubError::Inconsistent { cause }) if !strict => cause,
            outcome => return outcome,
        };
        match excluded.absorb(&cause) {
            Absorbed::Refused => return Err(DataHubError::Inconsistent { cause }),
            Absorbed::Stalled => return Err(DataHubError::Reassembly { cause }),
            Absorbed::Excluded => match allowed.checked_sub(1) {
                Some(rest) => allowed = rest,
                None => return Err(DataHubError::Reassembly { cause }),
            },
        }
    }
}

/// What [`Exclusions::absorb`] did with one refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Absorbed {
    /// The refusal names an element that is now left out, so the next assembly differs.
    Excluded,
    /// The refusal names an element that was already left out, so another assembly would repeat it.
    Stalled,
    /// The refusal is not one element's defect, and the load is refused with it.
    Refused,
}

/// The metrics and relationships a refused assembly named, each with the element its skip names.
#[derive(Debug, Default)]
pub(crate) struct Exclusions {
    metrics: BTreeMap<MetricName, ElementPath>,
    relationships: BTreeMap<RelationshipName, ElementPath>,
}

fn insert<K>(map: &mut BTreeMap<K, ElementPath>, name: &K, element: &str) -> bool
where
    K: Ord + Clone,
{
    match map.entry(name.clone()) {
        Entry::Vacant(slot) => {
            slot.insert(ElementPath::new(element));
            true
        }
        Entry::Occupied(_) => false,
    }
}

impl Exclusions {
    /// The most names a load of `snapshot` can leave out: each is a metric or a relationship it holds.
    pub(crate) fn allowed(snapshot: &Snapshot) -> usize {
        snapshot.metrics().len().saturating_add(snapshot.relationships().len())
    }

    pub(crate) fn metric(&self, metric: &MetricName) -> Option<&ElementPath> {
        self.metrics.get(metric)
    }

    pub(crate) fn relationship(&self, relationship: &RelationshipName) -> Option<&ElementPath> {
        self.relationships.get(relationship)
    }

    /// The skip for `aspect`, which converted to `name`, if an earlier round left it out.
    pub(crate) fn relationship_skip(&self, name: &RelationshipName, aspect: &RelationshipAspect) -> Option<Skip> {
        let element = self.relationship(name)?;
        Some(Skip::relationship(
            aspect.name().to_owned(),
            aspect,
            Some(element.clone()),
            SkipReason::InvalidRelationship,
        ))
    }

    fn exclude(&mut self, metric: &MetricName, element: &str) -> bool {
        insert(&mut self.metrics, metric, element)
    }

    fn exclude_relationship(&mut self, relationship: &RelationshipName, element: &str) -> bool {
        insert(&mut self.relationships, relationship, element)
    }

    fn exclude_all<'a>(&mut self, metrics: impl IntoIterator<Item = &'a MetricName>) -> bool {
        let mut added = false;
        for metric in metrics {
            added |= self.exclude(metric, "metric");
        }
        added
    }

    /// What `cause` asks of the load: leave out the metric or relationship it names, which is now, or
    /// refuse.
    ///
    /// A variant that is one metric's own declaration, or a collision between metric names or labels,
    /// leaves out that metric, or every metric of a folded group or a disagreeing pair so that no
    /// twin is kept by order. The element names the dimension, column, model or label the variant
    /// names, or `metric` where it names none. `UnknownModel` and `UnknownTermModel` name the model
    /// the catalog does not declare.
    ///
    /// A variant raised for one relationship's own declaration leaves out that relationship, and
    /// every metric whose dimension reaches it is left out on the next round by `UnknownRelationship`.
    /// `DuplicateRelationship` leaves out every relationship of that name, so that no twin is kept by
    /// order.
    ///
    /// What is refused: `DefinitionsTooLarge`, a byte cap over the whole set of definitions, which no
    /// choice of records to drop fits fairly. And five variants no load reaches. `DuplicateModel`:
    /// `convert_model` skips every dataset of a colliding name before the check. `UnknownPrimaryKeyColumn`:
    /// only `Model::with_primary_key` raises it. `DuplicateDimension`, `TwoDimensionsOneLabel` and
    /// `MetricShadowsTimeBucket`: only `Metric::new` raises them, and `convert_metric` already skips
    /// on it.
    ///
    /// Every variant is listed, so a variant the domain adds is a compile error here.
    pub(crate) fn absorb(&mut self, cause: &InconsistentDefinitions) -> Absorbed {
        match self.exclusion(cause) {
            Some(true) => Absorbed::Excluded,
            Some(false) => Absorbed::Stalled,
            None => Absorbed::Refused,
        }
    }

    /// Whether `cause` left out a name not left out before; `None` when it names nothing to leave out.
    fn exclusion(&mut self, cause: &InconsistentDefinitions) -> Option<bool> {
        use InconsistentDefinitions as Cause;
        Some(match cause {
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
            Cause::UnknownModel { metric, model } | Cause::UnknownTermModel { metric, model } => {
                self.exclude(metric, model.as_str())
            }
            Cause::SharedCalendarNotReachable { metric, calendar, .. } => self.exclude(metric, calendar.as_str()),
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
            Cause::RelationshipFromUnknownModel { relationship, model }
            | Cause::RelationshipToUnknownModel { relationship, model }
            | Cause::RelationshipObjectStoreModel { relationship, model } => {
                self.exclude_relationship(relationship, model.as_str())
            }
            Cause::RelationshipUnknownColumn {
                relationship, column, ..
            } => self.exclude_relationship(relationship, column.as_str()),
            Cause::DuplicateRelationship { relationship } | Cause::RelationshipComparisonContradicted { relationship, .. } => {
                self.exclude_relationship(relationship, "relationship")
            }
            Cause::DuplicateModel { .. }
            | Cause::UnknownPrimaryKeyColumn { .. }
            | Cause::DuplicateDimension { .. }
            | Cause::TwoDimensionsOneLabel { .. }
            | Cause::MetricShadowsTimeBucket { .. }
            | Cause::DefinitionsTooLarge { .. } => return None,
        })
    }
}
