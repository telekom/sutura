//! Resolve: every name in a question is looked up in the pinned snapshot, or the question is
//! refused naming the argument that failed.
//!
//! The lookup never reaches a live catalog. That is what makes an answer independent of what a
//! catalog says at the moment of asking, and it is a property of the argument this function takes
//! rather than of anything it does: it is handed a [`ScopedView`] and has no way to read anything
//! else.
//!
//! **A metric outside the view is absent here, not merely undescribed** - `docs/adr/0028`. Resolving
//! one reaches [`RefusalReason::MetricUnknown`] through the same branch a genuinely undeclared
//! metric does, because both read through [`ScopedView::metric`]. Unlisted and unaskable are one
//! mechanism for that reason: there is no second check here that could drift from the first.
//!
//! Nothing here builds SQL, and nothing here decides where a statement runs. What comes out is a set
//! of references into the bundle, which the plan stage turns into something owned.

use std::collections::BTreeSet;

use sutura_domain::calendar::TimeRange;
use sutura_domain::catalog::{Definitions, Dimension, Metric, Model, Relationship};
use sutura_domain::model::{ColumnName, DimensionName, Grain, MetricName, ModelName};
use sutura_domain::pinned::PinnedDefinitions;
use sutura_domain::pinned::view::ScopedView;
use sutura_domain::plan::RowCeiling;
use sutura_domain::query::{
    Filter, MAX_DIMENSIONS, MAX_FILTERS, MAX_METRICS, MAX_RANGE_DAYS, Query, RefusalReason, ResultBound, Top,
};

/// A dimension, and the chain of joins needed to reach it.
pub(crate) struct ResolvedDimension<'a> {
    pub(crate) dimension: &'a Dimension,
    /// Empty when the column is on the metric's own model; otherwise one per hop, in declared
    /// chain order.
    pub(crate) join: Option<Vec<ResolvedJoin<'a>>>,
}

/// One declared relationship, and the model on its far side.
pub(crate) struct ResolvedJoin<'a> {
    pub(crate) relationship: &'a Relationship,
    pub(crate) model: &'a Model,
}

/// A filter's values, resolved to bind-ready text, in the shape
/// [`Filter`](sutura_domain::query::Filter) carried them.
///
/// **The one place a [`DimensionValue`](sutura_domain::catalog::DimensionValue) becomes a
/// `String`, and it is the binding site.** A value is parsed text from here back to the wire; from
/// here on it is a bind parameter, and `sutura_domain::warehouse::ParamValue` is the shape a value
/// takes on its way to a data system - by which point the parsing has already happened. Converting
/// here rather than carrying the newtype into the plan keeps the parse boundary where the check is
/// and leaves the execution port speaking in the two things a data system binds: text and a date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolvedFilterValue {
    Eq(String),
    In(sutura_domain::nonempty::NonEmpty<String>),
    NotIn(sutura_domain::nonempty::NonEmpty<String>),
}

/// One filter, every one of whose values the bundle has already accepted.
pub(crate) struct ResolvedFilter<'a> {
    pub(crate) dimension: ResolvedDimension<'a>,
    pub(crate) value: ResolvedFilterValue,
}

/// A question whose every name resolved, as one whole and, for several metrics, as each metric alone.
///
/// **`per_metric` is empty for one metric, and for several it holds one single-metric [`Resolution`]
/// each, in question order.** A dimension resolves against the metric that declares it: the same name
/// can reach another model, or another column, for another metric, so no metric's keys stand for
/// the rest. [`conformed`] has already refused the question when they differ. `whole` is the first
/// metric's resolution over the whole set, which is what the one-statement path reads.
pub(crate) struct Resolved<'a> {
    pub(crate) whole: Resolution<'a>,
    pub(crate) per_metric: Vec<Resolution<'a>>,
}

/// A question whose every name resolved.
///
/// **`metric` stays the first entry of `metrics`.** A plan reads `metric` as the primary measure
/// (the first label) and `metrics` as the whole set. This function validates a multi-metric question
/// exactly as it validates one - every metric's grain, every requested dimension against every
/// metric, every filter value against every metric's own allowlist.
pub(crate) struct Resolution<'a> {
    pub(crate) metric: &'a Metric,
    pub(crate) metrics: Vec<&'a Metric>,
    pub(crate) model: &'a Model,
    pub(crate) grain: Grain,
    pub(crate) range: TimeRange,
    pub(crate) keys: Vec<ResolvedDimension<'a>>,
    pub(crate) filters: Vec<ResolvedFilter<'a>>,
    /// A cross-model ratio's second fact and shared calendar, when the metric's measure names a
    /// model other than its own AND the metric declares a calendar (`telekom/sutura#780`). `None`
    /// otherwise - a cross-model ratio with no calendar is refused by the plan stage by name.
    pub(crate) cross: Option<CrossModel<'a>>,
    pub(crate) top: Option<Top>,
}

/// What a cross-model ratio's second fact leg is built from (`telekom/sutura#780`), looked up once.
///
/// The consistency check at load proved each model exists and that BOTH fact models reach the
/// calendar listed on their own source through a relationship of their own, so every lookup that fills this is one
/// `Definitions::assemble` already answered.
pub(crate) struct CrossModel<'a> {
    /// The model the ratio's other term reads.
    pub(crate) second: &'a Model,
    /// The calendar listed on the metric's own source, which the first fact buckets through.
    pub(crate) calendar: &'a Model,
    /// The metric's own model's hop to the calendar.
    pub(crate) own_to_calendar: &'a Relationship,
    /// The calendar listed on the second fact's own source: the first's when both facts share a
    /// source, another model when the second fact reads another data system.
    pub(crate) second_calendar: &'a Model,
    /// The second fact's hop to the calendar listed on its own source.
    pub(crate) second_to_calendar: &'a Relationship,
    /// Every relationship out of the second fact - the splitter reads its OWN link into the
    /// question's remote dimension off these, never the first fact's key name.
    pub(crate) second_relationships: Vec<&'a Relationship>,
}

/// Why resolution did not produce a resolution.
///
/// Two shapes, deliberately separated. A [`RefusalReason`] is an answer to the caller: the question
/// named something that is not there, or not permitted. An absence is a broken bundle, which the
/// caller did nothing to cause and can do nothing about, so it must not be dressed up as a refusal
/// they might retry differently.
///
/// The absence variants should be unreachable: `Definitions::assemble` checks every one of these
/// cross-references before a bundle exists. They are written out rather than reached with an
/// `expect` because a panic path here is reachable from a catalog file, and the no-panic ban is not
/// conditional on another check having been right.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BundleInconsistent {
    #[error("metric {metric} names model {model}, which the pinned bundle does not hold")]
    NoSuchModel { metric: MetricName, model: ModelName },
    #[error("dimension {dimension} names a relationship the pinned bundle does not hold")]
    RelationshipAbsent { dimension: DimensionName },
    #[error("a relationship names model {model}, which the pinned bundle does not hold")]
    JoinTargetMissing { model: ModelName },
    #[error("metric {metric}'s model {model} has no shared calendar on its source, or declares no relationship to it")]
    SharedCalendarNotJoined { metric: MetricName, model: ModelName },
}

/// Refused, or the bundle is broken.
///
/// Kept as two variants rather than one enum with a mixed meaning, because the two go to
/// different places: a refusal becomes a result the caller reads, and a broken bundle becomes an
/// error nobody but an operator can act on.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum ResolveError {
    #[error("the question was refused")]
    Refused(RefusalReason),
    #[error(transparent)]
    Bundle(#[from] BundleInconsistent),
}

impl From<RefusalReason> for ResolveError {
    fn from(reason: RefusalReason) -> Self {
        Self::Refused(reason)
    }
}

/// Looks up everything a question names.
pub(crate) fn resolve<'a>(query: &Query, view: &ScopedView<'a>, row_ceiling: RowCeiling) -> Result<Resolved<'a>, ResolveError> {
    // A metric outside the view is absent HERE, which is the whole mechanism: there is no second
    // branch downstream that could disagree about which metrics exist. Looked up in the caller's
    // own order - `metrics[0]` is the "first" `DimensionNotConformed` will ever report a mismatch against.
    let mut metrics: Vec<&Metric> = Vec::with_capacity(query.metrics().len());
    for name in query.metrics() {
        let found = view
            .metric(name)
            .ok_or_else(|| RefusalReason::MetricUnknown { metric: name.clone() })?;
        let definitions = view.pinned().definitions();
        let measure_models = found
            .measure()
            .into_iter()
            .flat_map(|measure| measure.models().into_iter().flatten());
        let calendar_models = found
            .shared_calendars()
            .map(sutura_domain::catalog::SharedCalendars::iter)
            .into_iter()
            .flatten();
        for model_name in std::iter::once(found.model()).chain(measure_models).chain(calendar_models) {
            if definitions.model(model_name).is_some_and(|model| model.source().is_none()) {
                if view.model(model_name).is_some() {
                    return Err(RefusalReason::MetadataOnlyModel {
                        metric: found.name().clone(),
                    }
                    .into());
                }
                return Err(RefusalReason::MetricUnknown {
                    metric: found.name().clone(),
                }
                .into());
            }
        }
        metrics.push(found);
    }
    // A bound on how many certified columns one answer computes, for the same reason the range and
    // dimension counts are bounded: each metric is one more aggregate over every row the statement
    // already reads, so the cost multiplies the groups rather than the scan. Checked right after
    // every name resolves (so a caller who both misspelled a name and asked for too many hears
    // about the misspelling, `MetricUnknown`'s own precedence) but before any PER-METRIC agreement
    // check below - an over-long list is a refusal about cost that no narrower name fixes, the same
    // order-of-checks argument [`MAX_RANGE_DAYS`]'s check makes.
    if query.metrics().len() > MAX_METRICS {
        return Err(RefusalReason::TooManyMetrics {
            requested: query.metrics().len(),
            limit: MAX_METRICS,
        }
        .into());
    }
    // The same metric twice in one question is refused rather than de-duplicated, matching the
    // `DuplicateDimension` decision one decision above: a caller who sent it twice believes the
    // result has two columns that would be the same column, which it does not.
    let mut seen_metrics: BTreeSet<&MetricName> = BTreeSet::new();
    for name in query.metrics() {
        if !seen_metrics.insert(name) {
            return Err(RefusalReason::DuplicateMetricName { metric: name.clone() }.into());
        }
    }
    #[expect(
        clippy::indexing_slicing,
        reason = "`query.metrics()` is a `NonEmpty`, so `metrics` holds at least one entry"
    )]
    let metric = metrics[0];

    for named in &metrics {
        if !named.supports_grain(query.grain()) {
            return Err(RefusalReason::GrainNotSupported {
                metric: named.name().clone(),
                grain: query.grain(),
            }
            .into());
        }
    }

    // The availability boundary. `TimeRange` guarantees two endpoints and says nothing about the
    // distance between them, and both execution paths aggregate everything the date predicate admits
    // before `ORDER BY`/`LIMIT` runs - so `MAX_ROWS` refuses the answer and nothing caps the scan. It
    // does not truncate it either, which is the correction that came with the refusal: an answer over
    // the first `MAX_ROWS` groups is a wrong total, not a smaller one. This
    // is the only place that cap can live: the type is shared with a metric's anchor range, which a
    // catalog author writes and no agent can influence, so a maximum on the constructor would govern
    // authorship in order to govern requests. Here the range belongs to a *question*, which is what
    // the bound is about.
    //
    // Checked before the dimensions are looked up, so a question that is both too long and misspells
    // a dimension is refused for the reason that is about cost. Not before the grain check, though:
    // a grain the metric never declared is a question that could not have been answered at any span.
    let span = query.range().days();
    if span > MAX_RANGE_DAYS {
        return Err(RefusalReason::TimeRangeTooLong {
            days: span,
            limit: MAX_RANGE_DAYS,
        }
        .into());
    }

    if query.dimensions().len() > MAX_DIMENSIONS {
        return Err(RefusalReason::TooManyDimensions {
            requested: query.dimensions().len(),
            limit: MAX_DIMENSIONS,
        }
        .into());
    }

    // `top.n` asks for a caller-chosen number of rows rather than every group, but it is still
    // bounded by the same cap an unbounded question is refused against: a larger `n` takes that
    // existing refusal rather than a silent clamp to whatever this deployment will certify.
    // Checked here, before anything is looked up, for the reason the range check above gives - a
    // question that is both too wide and misspells a dimension is refused for the reason that is
    // about cost.
    if let Some(top) = query.top()
        && top.n().exceeds_the_row_cap(row_ceiling)
    {
        return Err(RefusalReason::ResultTooLarge {
            bound: ResultBound::Rows {
                limit: row_ceiling.get(),
            },
        }
        .into());
    }
    let mut seen: BTreeSet<&DimensionName> = BTreeSet::new();
    for name in query.dimensions() {
        if !seen.insert(name) {
            return Err(RefusalReason::DuplicateDimension { dimension: name.clone() }.into());
        }
        // A group-by key must be a dimension EVERY named metric declares - one metric lacking it
        // makes the grouped answer ambiguous for that metric's own column, not merely narrower.
        for named in &metrics {
            if named.dimension(name).is_none() {
                return Err(RefusalReason::DimensionNotPermitted {
                    metric: named.name().clone(),
                    dimension: name.clone(),
                }
                .into());
            }
        }
    }

    // A separate `seen` set from the group-by keys: filtering on a dimension that is also grouped by
    // is a perfectly ordinary question ("revenue by region, in the north"), while filtering on the
    // same dimension twice is a contradiction.
    if query.filters().len() > MAX_FILTERS {
        return Err(RefusalReason::TooManyFilters {
            requested: query.filters().len(),
            limit: MAX_FILTERS,
        }
        .into());
    }
    let mut filtered: BTreeSet<&DimensionName> = BTreeSet::new();
    let mut values = Vec::with_capacity(query.filters().len());
    for filter in query.filters() {
        if !filtered.insert(filter.dimension()) {
            return Err(RefusalReason::DuplicateDimension {
                dimension: filter.dimension().clone(),
            }
            .into());
        }
        for named in &metrics {
            let Some(declared) = named.dimension(filter.dimension()) else {
                return Err(RefusalReason::DimensionNotPermitted {
                    metric: named.name().clone(),
                    dimension: filter.dimension().clone(),
                }
                .into());
            };
            if !declared.is_filterable() {
                return Err(RefusalReason::DimensionNotFilterable {
                    metric: named.name().clone(),
                    dimension: filter.dimension().clone(),
                }
                .into());
            }
            // Every value in the set, not only the first - an `In`/`NotIn` filter's unlisted
            // member is refused by the same variant a single unlisted equality value already
            // used, reached once per value rather than once.
            for value in filter.values() {
                if !declared.permits(value) {
                    return Err(RefusalReason::DimensionValueNotAllowed {
                        metric: named.name().clone(),
                        dimension: filter.dimension().clone(),
                    }
                    .into());
                }
            }
        }
        values.push(match filter {
            Filter::Eq { value, .. } => ResolvedFilterValue::Eq(String::from(value.as_str())),
            Filter::In { values, .. } => ResolvedFilterValue::In(values.map(|v| String::from(v.as_str()))),
            Filter::NotIn { values, .. } => ResolvedFilterValue::NotIn(values.map(|v| String::from(v.as_str()))),
        });
    }

    // Every name, grain, dimension and filter value checked. Each metric then resolves its own
    // dimensions, so a multi-metric question is planned from what each metric reaches.
    let per_metric = if metrics.len() > 1 {
        let each = metrics
            .iter()
            .map(|&each| resolution_of(query, view, each, vec![each], &values))
            .collect::<Result<Vec<_>, _>>()?;
        conformed(&each)?;
        each
    } else {
        Vec::new()
    };
    let whole = resolution_of(query, view, metric, metrics, &values)?;
    Ok(Resolved { whole, per_metric })
}

/// `metrics` resolved together over `values`, the dimensions looked up against `metric`.
fn resolution_of<'a>(
    query: &Query,
    view: &ScopedView<'a>,
    metric: &'a Metric,
    metrics: Vec<&'a Metric>,
    values: &[ResolvedFilterValue],
) -> Result<Resolution<'a>, ResolveError> {
    let pinned = view.pinned();
    let definitions = pinned.definitions();
    let model = definitions
        .model(metric.model())
        .ok_or_else(|| BundleInconsistent::NoSuchModel {
            metric: metric.name().clone(),
            model: metric.model().clone(),
        })?;
    let keys = query
        .dimensions()
        .iter()
        .map(|name| resolve_dimension(pinned, metric, name))
        .collect::<Result<Vec<_>, _>>()?;
    let filters = query
        .filters()
        .iter()
        .zip(values)
        .map(|(filter, value)| {
            resolve_dimension(pinned, metric, filter.dimension()).map(|dimension| ResolvedFilter {
                dimension,
                value: value.clone(),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Resolution {
        metric,
        metrics,
        model,
        grain: query.grain(),
        range: query.range(),
        keys,
        filters,
        top: query.top(),
        cross: cross_model(metric, definitions)?,
    })
}

/// Refuses a question whose grouped or filtered dimension does not end on the same model and column
/// for every metric: reading the first metric's column for all of them would label another metric's
/// numbers with a grouping it never computed.
///
/// Compared against the FIRST metric only, never pairwise among the rest, so the refusal names one
/// metric the caller wrote and the one it disagreed with. The check is structural - two columns that
/// mean the same thing but are two copies are refused too.
fn conformed(each: &[Resolution<'_>]) -> Result<(), RefusalReason> {
    let Some((first, others)) = each.split_first() else {
        return Ok(());
    };
    for other in others {
        let filters = first
            .filters
            .iter()
            .zip(&other.filters)
            .map(|(wanted, got)| (&wanted.dimension, &got.dimension));
        for (wanted, got) in first.keys.iter().zip(&other.keys).chain(filters) {
            if ends(first.metric, wanted) != ends(other.metric, got) {
                return Err(RefusalReason::DimensionNotConformed {
                    dimension: wanted.dimension.name().clone(),
                    first: first.metric.name().clone(),
                    other: other.metric.name().clone(),
                });
            }
        }
    }
    Ok(())
}

/// The model and column a dimension is read from: the last hop's model, or the metric's own.
fn ends<'a>(metric: &'a Metric, reached: &ResolvedDimension<'a>) -> (&'a ModelName, &'a ColumnName) {
    let landed = reached
        .join
        .as_ref()
        .and_then(|hops| hops.last())
        .map_or_else(|| metric.model(), |hop| hop.model.name());
    (landed, reached.dimension.column())
}

/// The [`CrossModel`] a metric's cross-model ratio needs, when it names another model and declares
/// a calendar. Every arm that returns an error is a broken bundle - see [`CrossModel`].
fn cross_model<'a>(metric: &'a Metric, definitions: &'a Definitions) -> Result<Option<CrossModel<'a>>, BundleInconsistent> {
    let named = metric
        .measure()
        .into_iter()
        .flat_map(|m| m.models().into_iter().flatten())
        .find(|m| *m != metric.model());
    let (Some(named), Some(calendars)) = (named, metric.shared_calendars()) else {
        return Ok(None);
    };
    let model = |name: &ModelName| {
        definitions.model(name).ok_or_else(|| BundleInconsistent::NoSuchModel {
            metric: metric.name().clone(),
            model: name.clone(),
        })
    };
    let out_of = |from: &'a ModelName| {
        definitions
            .relationships()
            .values()
            .filter(move |relationship| relationship.origin_model() == from)
    };
    // The calendar a fact leg joins is the one listed on its own source - the load check proves one.
    let calendar_of = |from: &'a ModelName| -> Result<&'a Model, BundleInconsistent> {
        let source = model(from)?.source();
        calendars
            .iter()
            .filter_map(|name| definitions.model(name))
            .find(|calendar| calendar.source() == source)
            .ok_or_else(|| BundleInconsistent::SharedCalendarNotJoined {
                metric: metric.name().clone(),
                model: from.clone(),
            })
    };
    let to_calendar = |from: &'a ModelName, calendar: &Model| {
        out_of(from)
            .find(|relationship| relationship.target_model() == calendar.name())
            .ok_or_else(|| BundleInconsistent::SharedCalendarNotJoined {
                metric: metric.name().clone(),
                model: from.clone(),
            })
    };
    let calendar = calendar_of(metric.model())?;
    let second_calendar = calendar_of(named)?;
    Ok(Some(CrossModel {
        second: model(named)?,
        calendar,
        own_to_calendar: to_calendar(metric.model(), calendar)?,
        second_calendar,
        second_to_calendar: to_calendar(named, second_calendar)?,
        second_relationships: out_of(named).collect(),
    }))
}

/// Finds one dimension and the chain of models its hops walk.
///
/// Each hop is looked up against the bundle in turn: the consistency check holds every hop's
/// origin to the previous hop's target, so a mismatch here is a bundle the assembler let through,
/// and `RelationshipAbsent`/`JoinTargetMissing` say so rather than guess.
fn resolve_dimension<'a>(
    pinned: &'a PinnedDefinitions,
    metric: &'a Metric,
    name: &DimensionName,
) -> Result<ResolvedDimension<'a>, ResolveError> {
    let dimension = metric.dimension(name).ok_or_else(|| RefusalReason::DimensionNotPermitted {
        metric: metric.name().clone(),
        dimension: name.clone(),
    })?;
    let Some(chain) = dimension.via() else {
        return Ok(ResolvedDimension { dimension, join: None });
    };
    let definitions = pinned.definitions();
    let mut hops = Vec::with_capacity(chain.len());
    for relationship_name in chain {
        let relationship = definitions
            .relationship(relationship_name)
            .ok_or_else(|| BundleInconsistent::RelationshipAbsent { dimension: name.clone() })?;
        let joined = definitions
            .model(relationship.target_model())
            .ok_or_else(|| BundleInconsistent::JoinTargetMissing {
                model: relationship.target_model().clone(),
            })?;
        if joined.source().is_none() {
            return Err(RefusalReason::MetadataOnlyModel {
                metric: metric.name().clone(),
            }
            .into());
        }
        hops.push(ResolvedJoin {
            relationship,
            model: joined,
        });
    }

    Ok(ResolvedDimension {
        dimension,
        join: Some(hops),
    })
}
