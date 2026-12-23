//! What [`DataHubCatalog::assemble`](crate::DataHubCatalog) dropped while keeping the rest of a
//! bundle, in non-strict mode.
//!
//! The typed reason, the structured subject that names what it was about, and the report that
//! counts and logs them (`github.com/telekom/sutura#2138` part b).

use std::collections::{BTreeMap, BTreeSet};

use crate::document::{DatasetAspect, DatasetUrn, MetricAspect, MetricUrn, RelationshipAspect};
use sutura_domain::model::{DimensionName, ModelName, SourceName};
use sutura_domain::pinned::{OffenderLimit, SkipEffect};

/// Why one element was dropped while the rest of the bundle was kept, in non-strict mode.
///
/// Mirrors `sutura-catalog-rdbms::descriptions::InvalidDescriptionPolicy`'s omit-and-warn idiom
/// (`src/descriptions.rs`) rather than inventing a second logging convention: every reason named
/// here is something `strict: true` refuses as a [`DataHubError`](crate::DataHubError) today,
/// carried as a report entry instead of a propagated `Err` when strict mode is off.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkipReason {
    #[error("no readable fields remained")]
    NoFields,
    /// The dataset entity carries no `schemaMetadata` aspect, so it holds no columns. Not a defect
    /// of the entity: a `schemaMetadata` aspect that is present with the wrong shape is
    /// [`Self::MalformedEntity`].
    #[error("the dataset has no schema aspect")]
    NoSchema,
    #[error("platform {platform} has no declared source")]
    UnmappedPlatform { platform: String },
    #[error("table path is not usable")]
    InvalidTablePath,
    /// The table path's leading segment looks like a platform instance (the path has more parts
    /// than [`sutura_domain::model::QualifiedTable`] accepts) but names no entry in the
    /// deployment's `platform_instances` map - `github.com/telekom/sutura#2141`. Named apart from
    /// [`Self::InvalidTablePath`] so an operator sees exactly which instance to add, rather than a
    /// generic parse failure.
    #[error("platform instance {instance:?} (platform {platform}) has no declared platform_instances entry")]
    UnmappedPlatformInstance { instance: String, platform: String },
    #[error("model name is not a usable identifier")]
    InvalidModelName,
    #[error("duplicate model name {model}")]
    DuplicateModel { model: ModelName },
    /// `column` is the raw offending identifier, which failed the applicable name check.
    #[error("column {column} is not a usable identifier")]
    InvalidColumn { column: String },
    /// A valid field with an unusable description. The path can be a discovery field, not a SQL identifier.
    #[error("column {column}'s description is not usable")]
    InvalidColumnDescription { column: ElementPath },
    #[error("description is not usable")]
    InvalidDescription,
    #[error("primary key is not usable")]
    InvalidPrimaryKey,
    /// A relationship this adapter could not carry, or that the consistency check refused: its
    /// endpoint model, join column or name is not usable. In the second case the element names the
    /// model or column, or `relationship` where the refusal names only the relationship.
    #[error("relationship is not usable")]
    InvalidRelationship,
    #[error("metric is not usable")]
    InvalidMetric,
    /// The consistency check refused the catalog over this metric: its own declaration does not hold
    /// together, or its name or label collides with another metric or a table. The element names the
    /// column, dimension, model or label where the refusal names one, and `metric` where it names
    /// only the metric.
    #[error("metric is refused by the catalog's consistency check")]
    InconsistentMetric,
    #[error("dimension {dimension} is not usable")]
    InvalidDimension { dimension: DimensionName },
    #[error("metric description is not usable")]
    InvalidMetricDescription,
    /// Wire-level, not domain-level: the entity's own JSON did not carry `field` in the shape
    /// `crate::http`'s `HttpAspectReader` expects - the non-strict mirror of
    /// [`crate::http::HttpReaderError::UnexpectedShape`].
    #[error("the {entity} entity's {field} was not present, or not the shape this reader expects")]
    MalformedEntity { entity: &'static str, field: &'static str },
    /// A relationship endpoint named a dataset urn the read did not return - the non-strict mirror
    /// of [`crate::http::HttpReaderError::EndpointNotADatasetRead`].
    #[error("the relationship's {field} names dataset {urn}, which this read did not return")]
    DanglingRelationshipEndpoint { field: &'static str, urn: String },
    /// A relationship endpoint parsed and named a real dataset's model - but that model was itself
    /// dropped, by [`DuplicateModel`](Self::DuplicateModel) or any other dataset-level skip.
    /// `field` is `"origin"` or `"target"`. The cascade half of
    /// `github.com/telekom/sutura#2138` part a: a relationship referencing an already-skipped
    /// model is itself skipped rather than failing the whole load.
    #[error("the relationship's {field} names model {model}, which was skipped and so is not declared")]
    RelationshipDroppedModel { field: &'static str, model: ModelName },
    /// A metric named a model that was itself dropped, same cascade as
    /// [`Self::RelationshipDroppedModel`].
    #[error("the metric names model {model}, which was skipped and so is not declared")]
    MetricDroppedModel { model: ModelName },
    /// A relationship endpoint named a model whose only dataset(s) a declared scope filter
    /// excluded - the scope-filter half of the cascade [`Self::RelationshipDroppedModel`]
    /// performs for an ordinary drop (`github.com/telekom/sutura#2138` part c). `field` is
    /// `"origin"` or `"target"`.
    #[error("the relationship's {field} names model {model}, which a scope filter excluded")]
    RelationshipOutOfScopeModel { field: &'static str, model: ModelName },
    /// A metric named a model a scope filter excluded, same cascade as
    /// [`Self::RelationshipOutOfScopeModel`].
    #[error("the metric names model {model}, which a scope filter excluded")]
    MetricOutOfScopeModel { model: ModelName },
    /// A dataset a declared scope filter excluded (`github.com/telekom/sutura#2138` part c) -
    /// never offered as a model candidate, but counted here rather than left absent with no
    /// trace. The same in strict and non-strict mode: scoping out is a deployment choice, not a
    /// defect `strict: true` has reason to refuse on.
    #[error("a scope filter excluded this dataset")]
    OutOfScope,
    #[error("{count} owners were withheld by the catalog policy")]
    OwnerWithheld { count: usize },
}

impl SkipReason {
    /// A stable short name for counting and filtering, kept apart from the human sentence
    /// [`core::fmt::Display`] renders - the `code` a status route or a metric label would key by.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoFields => "no_fields",
            Self::NoSchema => "no_schema",
            Self::UnmappedPlatform { .. } => "unmapped_platform",
            Self::InvalidTablePath => "invalid_table_path",
            Self::UnmappedPlatformInstance { .. } => "unmapped_platform_instance",
            Self::InvalidModelName => "invalid_model_name",
            Self::DuplicateModel { .. } => "duplicate_model",
            Self::InvalidColumn { .. } => "invalid_column",
            Self::InvalidColumnDescription { .. } => "invalid_column_description",
            Self::InvalidDescription => "invalid_description",
            Self::InvalidPrimaryKey => "invalid_primary_key",
            Self::InvalidRelationship => "invalid_relationship",
            Self::InvalidMetric => "invalid_metric",
            Self::InconsistentMetric => "inconsistent_metric",
            Self::InvalidDimension { .. } => "invalid_dimension",
            Self::InvalidMetricDescription => "invalid_metric_description",
            Self::MalformedEntity { .. } => "malformed_entity",
            Self::DanglingRelationshipEndpoint { .. } => "dangling_relationship_endpoint",
            Self::RelationshipDroppedModel { .. } => "relationship_dropped_model",
            Self::MetricDroppedModel { .. } => "metric_dropped_model",
            Self::RelationshipOutOfScopeModel { .. } => "relationship_out_of_scope_model",
            Self::MetricOutOfScopeModel { .. } => "metric_out_of_scope_model",
            Self::OutOfScope => "out_of_scope",
            Self::OwnerWithheld { .. } => "owner_withheld",
        }
    }

    /// What the skip cost the catalog, for a reason that has one effect. One arm per variant and no
    /// wildcard: a new variant must choose. [`Self::MalformedEntity`] has none: the same code names
    /// a dataset's urn, which leaves the dataset out, and one field's path, which does not, so
    /// `Skip::stating` declares it where the skip is raised.
    #[must_use]
    pub const fn effect(&self) -> Option<SkipEffect> {
        match self {
            Self::NoFields
            | Self::NoSchema
            | Self::UnmappedPlatform { .. }
            | Self::InvalidTablePath
            | Self::UnmappedPlatformInstance { .. }
            | Self::InvalidModelName
            | Self::DuplicateModel { .. }
            | Self::OutOfScope => Some(SkipEffect::DatasetLeftOut),
            Self::InvalidColumn { .. }
            | Self::InvalidColumnDescription { .. }
            | Self::InvalidDescription
            | Self::InvalidPrimaryKey
            | Self::OwnerWithheld { .. } => Some(SkipEffect::DatasetDegraded),
            Self::InvalidRelationship
            | Self::InvalidMetric
            | Self::InconsistentMetric
            | Self::DanglingRelationshipEndpoint { .. }
            | Self::RelationshipDroppedModel { .. }
            | Self::MetricDroppedModel { .. }
            | Self::RelationshipOutOfScopeModel { .. }
            | Self::MetricOutOfScopeModel { .. } => Some(SkipEffect::OtherElementLeftOut),
            Self::InvalidDimension { .. } | Self::InvalidMetricDescription => Some(SkipEffect::OtherElementDegraded),
            Self::MalformedEntity { .. } => None,
        }
    }
}

/// The `DataHub` platform a [`Skip`]'s entity declared, e.g. `bigquery`.
///
/// [`DatasetAspect::platform`] read back unvalidated, the same raw wire string a lookup against
/// the deployment's declared sources already keys by. Not an identifier this crate parses: a
/// wrapper so a [`Skip`] can name one without every caller re-inventing what field to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform(String);

impl Platform {
    #[must_use]
    pub fn new(platform: impl Into<String>) -> Self {
        Self(platform.into())
    }

    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for Platform {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which field or aspect inside a [`Skip`]'s entity broke.
///
/// A column's name (`order_id`) or a fixed aspect label (`description`, `primary_key`, `sutura`)
/// for a whole-aspect drop. Not an identifier: carries whatever text names the spot, unvalidated,
/// the same as [`Platform`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElementPath(String);

impl ElementPath {
    #[must_use]
    pub fn new(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for ElementPath {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The longest [`RawUrn`] keeps before truncating, in `char`s.
const MAX_RAW_URN_CHARS: usize = 256;

/// The literal text of an entity's urn that did NOT parse as [`DatasetUrn`] or [`MetricUrn`].
///
/// Kept so a [`Skip`] can still point at what broke, bounded and with control characters replaced
/// so it is always safe to put straight into a log line or a CLI table.
///
/// `crate::http`'s non-strict reads construct this for an entity this reader could not read far
/// enough to name even a derived placeholder - a `dataset`/`semanticModel`/`metric` entity whose
/// own `urn` field is missing or not a string. Every [`DatasetAspect`] and [`MetricAspect`] this
/// adapter actually BUILDS still carries a parsed urn, real or a
/// [`DatasetUrn::derive`](crate::document::DatasetUrn::derive)/
/// [`MetricUrn::derive`](crate::document::MetricUrn::derive) placeholder - `Unparsed` is only for
/// the entity that never got that far. Stated here per `AGENTS.md`'s "state the limit next to the
/// claim".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawUrn(String);

impl RawUrn {
    /// Bounds `raw` to [`MAX_RAW_URN_CHARS`] and replaces any control character with `U+FFFD`, so
    /// the result is always one safe line of text.
    #[must_use]
    pub fn new(raw: &str) -> Self {
        let escaped: String = raw.chars().map(|ch| if ch.is_control() { '\u{FFFD}' } else { ch }).collect();
        if escaped.chars().count() <= MAX_RAW_URN_CHARS {
            return Self(escaped);
        }
        let truncated: String = escaped.chars().take(MAX_RAW_URN_CHARS).collect();
        Self(format!("{truncated}…"))
    }

    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for RawUrn {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which entity a [`Skip`] is about, named by `DataHub`'s own urn where the read reached one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkippedEntity {
    Dataset(DatasetUrn),
    Metric(MetricUrn),
    /// A relationship's endpoint is `None` when nothing attached its urn - `crate::http`'s
    /// `harvest_relationship` is the only writer of either side, and only on a real wire read (see
    /// [`RelationshipAspect::origin_urn`]/[`RelationshipAspect::target_urn`]).
    Relationship {
        from: Option<DatasetUrn>,
        to: Option<DatasetUrn>,
    },
    /// An entity whose own urn text did not parse - see [`RawUrn`]'s own limitation note.
    Unparsed(RawUrn),
    /// An entity carrying no `urn` field at all - told apart from `Unparsed` so a report never
    /// shows fabricated placeholder text standing in for an identity nothing was actually read.
    NoUrn,
}

impl core::fmt::Display for SkippedEntity {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Dataset(urn) => write!(f, "{urn}"),
            Self::Metric(urn) => write!(f, "{urn}"),
            Self::Relationship { from, to } => write!(
                f,
                "relationship({} -> {})",
                from.as_ref().map_or("?", DatasetUrn::as_str),
                to.as_ref().map_or("?", DatasetUrn::as_str)
            ),
            Self::Unparsed(raw) => write!(f, "{raw}"),
            Self::NoUrn => write!(f, "(no urn)"),
        }
    }
}

/// One dropped element, in non-strict mode: what it was about, plus why it did not load.
///
/// `entity`, `platform` and `element` are what every skip now clearly shows - `DataHub`'s own urn,
/// the declared platform where the entity has one, and the field path or aspect name a finer-grained
/// skip names. `label` is [`model_name`](crate::model_name)'s derived identifier (a dataset skip) or
/// that name plus a `.` and the element path (a finer-grained one, e.g. `bigquery__t.column_name`) -
/// kept as an additional display field because it is pure and always computable, even over a mangled
/// name [`ModelName::parse`](sutura_domain::model::ModelName::parse) would itself refuse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skip {
    label: String,
    entity: SkippedEntity,
    platform: Option<Platform>,
    element: Option<ElementPath>,
    reason: SkipReason,
    effect: Option<SkipEffect>,
}

impl Skip {
    pub(crate) const fn new(
        label: String,
        entity: SkippedEntity,
        platform: Option<Platform>,
        element: Option<ElementPath>,
        reason: SkipReason,
    ) -> Self {
        let effect = reason.effect();
        Self {
            label,
            entity,
            platform,
            element,
            reason,
            effect,
        }
    }

    /// Declares the effect of a skip whose reason has none of its own, as
    /// [`SkipReason::MalformedEntity`] does. A reason with an effect keeps it.
    #[cfg(feature = "http")]
    #[must_use]
    pub(crate) const fn stating(mut self, effect: SkipEffect) -> Self {
        if self.effect.is_none() {
            self.effect = Some(effect);
        }
        self
    }

    /// A dataset-level or field-level skip: `entity` is the dataset's own urn, `platform` its
    /// declared platform.
    pub(crate) fn dataset(label: String, dataset: &DatasetAspect, element: Option<ElementPath>, reason: SkipReason) -> Self {
        Self::new(
            label,
            SkippedEntity::Dataset(dataset.urn().clone()),
            Some(Platform::new(dataset.platform())),
            element,
            reason,
        )
    }

    /// A metric-level or dimension-level skip. `platform` is always `None` - [`MetricAspect`]
    /// carries no platform field to name one with, stated at the type itself.
    pub(crate) fn metric(label: String, metric: &MetricAspect, element: Option<ElementPath>, reason: SkipReason) -> Self {
        Self::new(label, SkippedEntity::Metric(metric.urn().clone()), None, element, reason)
    }

    /// A relationship skip: `entity` names both endpoints' own urns, where the read attached one.
    pub(crate) fn relationship(
        label: String,
        relationship: &RelationshipAspect,
        element: Option<ElementPath>,
        reason: SkipReason,
    ) -> Self {
        Self::new(
            label,
            SkippedEntity::Relationship {
                from: relationship.origin_urn().cloned(),
                to: relationship.target_urn().cloned(),
            },
            None,
            element,
            reason,
        )
    }

    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    #[must_use]
    pub const fn entity(&self) -> &SkippedEntity {
        &self.entity
    }

    #[must_use]
    pub const fn platform(&self) -> Option<&Platform> {
        self.platform.as_ref()
    }

    #[must_use]
    pub const fn element(&self) -> Option<&ElementPath> {
        self.element.as_ref()
    }

    #[must_use]
    pub const fn reason(&self) -> &SkipReason {
        &self.reason
    }

    /// What the skip cost the catalog; `None` for a skip whose reason names none and that no site
    /// declared one for.
    #[must_use]
    pub const fn effect(&self) -> Option<SkipEffect> {
        self.effect
    }
}

impl core::fmt::Display for Skip {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.label)?;
        if let Some(platform) = &self.platform {
            write!(f, " ({platform})")?;
        }
        if let Some(element) = &self.element {
            write!(f, ".{element}")?;
        }
        write!(f, " [{}]: {}", self.entity, self.reason)
    }
}

/// The examples kept for any single [`SkipReason::code`] unless a catalog declares
/// `offenders_per_reason`: [`OffenderLimit::DEFAULT`].
///
/// `github.com/telekom/sutura#2152` part b. Grouping by reason before truncating is what keeps a
/// rare reason (two `duplicate_model`) from being pushed out of the retained examples by a common
/// one (454 `invalid_column`): each reason gets its own slice of the bound rather than one shared,
/// encounter-order queue.
pub const OFFENDERS_PER_REASON: usize = OffenderLimit::DEFAULT.get();

/// How many distinct [`SkipReason::code`] values a report ever retains examples for.
///
/// [`SkipReason::OutOfScope`] excluded, since [`LoadReport::new`] never counts or retains it.
/// `report::tests::a_reports_reason_count_is_bounded_by_the_enums_own_shape` compares this with the
/// length of a list of one skip per reason, at run time. That list is not exhaustive: a variant
/// left out of both the list and this constant passes. The exhaustive match in
/// `skip_reason_variant_count_matches_the_named_constant` only forces a new variant to be placed
/// in an arm, and does not check this value.
pub const REPORTED_SKIP_REASON_COUNT: usize = 23;

/// Every element [`DataHubCatalog::assemble`](crate::DataHubCatalog) dropped while keeping the
/// rest of the bundle, in non-strict mode.
///
/// Storage is bounded, not a mirror of every skip ever seen: `total` and `counts` are exact
/// tallies kept as plain numbers, so a catalog with a thousand bad columns still reports 1000
/// against `invalid_column` precisely. The `Skip` detail itself - entity, platform, element, the full
/// label - is retained for at most the report's [`OffenderLimit`] examples *per distinct reason code*, so
/// holding the report for the life of the catalog (`last_report`) costs a bounded amount of memory
/// regardless of how dirty the source catalog is, and a reason with few offenders is never crowded
/// out by one with many.
///
/// Read back after `SemanticCatalog::load` via
/// [`DataHubCatalog::last_report`](crate::DataHubCatalog::last_report) - a status route or an MCP
/// `describe_catalog` surface is a reader of this, not a second bookkeeping path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadReport {
    total: usize,
    counts: BTreeMap<&'static str, usize>,
    effects: BTreeMap<SkipEffect, usize>,
    examples: Vec<Skip>,
    limit: OffenderLimit,
}

impl LoadReport {
    /// Wraps the skips an [`crate::DataHubCatalog::assemble`] run collected. `skips` itself is
    /// transient - `counts` is tallied from all of it, but `examples` keeps at most
    /// `limit` skips per distinct [`SkipReason::code`], in encounter order within
    /// each reason, so every reason that occurred is represented rather than only the first one
    /// encountered overall.
    ///
    /// A dataset a declared scope filter excluded ([`SkipReason::OutOfScope`]) is counted under
    /// its own reason but is not a defect: it is left out of `total` and of `examples`, so an
    /// expected exclusion neither marks the load as unhealthy nor pushes a real broken element
    /// out of the bounded offender list.
    pub(crate) fn new(skips: Vec<Skip>, limit: OffenderLimit) -> Self {
        let mut counts = BTreeMap::new();
        for skip in &skips {
            *counts.entry(skip.reason.code()).or_insert(0) += 1;
        }
        let mut kept_per_reason: BTreeMap<&'static str, usize> = BTreeMap::new();
        let mut examples: Vec<Skip> = Vec::new();
        let mut effects = BTreeMap::new();
        let mut total = 0_usize;
        for skip in skips {
            if matches!(skip.reason, SkipReason::OutOfScope) {
                continue;
            }
            total += 1;
            if let Some(effect) = skip.effect {
                *effects.entry(effect).or_insert(0) += 1;
            }
            let kept = kept_per_reason.entry(skip.reason.code()).or_insert(0);
            if *kept < limit.get() {
                examples.push(skip);
                *kept += 1;
            }
        }
        debug_assert!(
            examples.len() <= limit.get() * REPORTED_SKIP_REASON_COUNT,
            "retention is capped at {limit:?} per reason across {REPORTED_SKIP_REASON_COUNT} reported reasons"
        );
        Self {
            total,
            counts,
            effects,
            examples,
            limit,
        }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.total == 0
    }

    /// The exact total skip count - unlike [`Self::skips`], never bounded by retained storage.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.total
    }

    /// How many skips had each [`SkipEffect`], over the skips [`Self::len`] counts. An exact tally,
    /// like [`Self::counts`]. A skip with no effect (see [`Skip::effect`]) is not in it.
    #[must_use]
    pub fn effects(&self) -> BTreeMap<SkipEffect, usize> {
        self.effects.clone()
    }

    /// The retained example skips: at most the report's limit per distinct reason code,
    /// regardless of [`Self::len`].
    #[must_use]
    pub fn skips(&self) -> &[Skip] {
        &self.examples
    }

    /// How many skips carried each [`SkipReason::code`] - an exact tally, not limited to the
    /// retained examples.
    #[must_use]
    pub fn counts(&self) -> BTreeMap<&'static str, usize> {
        self.counts.clone()
    }

    /// The first `limit` retained examples, in the order [`Self::new`] encountered them -
    /// interleaved across reasons, not grouped. The retention itself is already bounded per
    /// reason at the report's limit (so every retained reason is present at most that many
    /// times here regardless of `limit`), but slicing a small `limit` off this un-grouped order
    /// can still under-represent a reason that happened to be encountered late - callers that need
    /// every occurred reason represented should read [`Self::counts`] alongside this, or use
    /// [`Self::skips`] for the full, already-per-reason-bounded set. `limit` can narrow the
    /// retention further for display but never widen it past what [`Self::new`] retained - skips
    /// beyond that were never kept in the first place.
    #[must_use]
    pub fn offenders(&self, limit: usize) -> &[Skip] {
        let end = limit.min(self.examples.len());
        self.examples.get(..end).unwrap_or(&[])
    }

    /// Logs a fresh load: one line per retained offender (grouped by reason, at most
    /// the report's limit per reason, naming its urn, platform, element path and reason),
    /// followed by one summary line naming the catalog, the total and the per-reason counts, with
    /// a trailing `"+N more"` marker per reason whose count exceeds its retained examples, so the
    /// summary says which reason was truncated rather than a single flat count. Every reason that
    /// occurred has its offenders shown - grouping, not a shared N-item queue, is what keeps a rare
    /// reason from being pushed out by a common one. Quiet when nothing was skipped.
    ///
    /// Both the per-offender lines and the summary's offender list walk `self.counts` (not
    /// `self.examples` in encounter order), so a reason interleaved with a more common one in
    /// encounter order still gets its own contiguous run of lines - at most the limit times
    /// [`REPORTED_SKIP_REASON_COUNT`] lines in total.
    pub(crate) fn log_startup(&self, catalog: &SourceName) {
        if self.is_empty() {
            return;
        }
        let mut offenders: Vec<String> = Vec::new();
        for (code, count) in &self.counts {
            let shown_for_reason = self.examples.iter().filter(|skip| skip.reason.code() == *code);
            for skip in shown_for_reason.clone() {
                tracing::warn!(
                    catalog = %catalog,
                    skip = %skip,
                    reason = skip.reason().code(),
                    "DataHub catalog element skipped"
                );
            }
            offenders.extend(shown_for_reason.map(ToString::to_string));
            // A scoped-out dataset is counted and never kept as an example, so no marker names it.
            let hidden = if *code == SkipReason::OutOfScope.code() {
                0
            } else {
                count.saturating_sub(self.limit.get())
            };
            if hidden > 0 {
                offenders.push(format!("+{hidden} more {code}"));
            }
        }
        tracing::warn!(
            catalog = %catalog,
            skipped = self.len(),
            counts = ?self.counts(),
            offenders = ?offenders,
            "DataHub catalog loaded with skipped elements"
        );
    }

    /// Logs a refresh: whether anything changed is decided from BOTH the exact per-reason
    /// `counts` AND the retained example identities - a swap where one example clears and a
    /// different one newly breaks under the SAME code leaves that code's count unchanged, so
    /// counts alone would miss it. A skip whose reason changed shows up in the count deltas too:
    /// it decrements its old code's count and increments its new one, same as a plain
    /// clear-and-break would, so "changed-reason" needs no separate detection at the count level.
    /// Quiet only when every count matches `previous` AND no retained example appeared, dropped
    /// out, or changed reason.
    ///
    /// The per-reason deltas are always exact. The `new`/`changed`/`cleared` example lines are
    /// best-effort, drawn only from each report's retained examples (at most the report's limit
    /// per reason code): a
    /// skip that persists outside both reports' retained examples contributes to the counts above
    /// but is named in none of the three lists - and so cannot by itself trigger a log line here,
    /// since its own swap (if any) is invisible past the retention bound.
    pub(crate) fn log_refresh(&self, catalog: &SourceName, previous: &Self) {
        let mut newly_broken: BTreeMap<&'static str, usize> = BTreeMap::new();
        for (code, count) in &self.counts {
            let before = previous.counts.get(code).copied().unwrap_or(0);
            if *count > before {
                newly_broken.insert(code, count - before);
            }
        }
        let mut cleared_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
        for (code, before) in &previous.counts {
            let now = self.counts.get(code).copied().unwrap_or(0);
            if *before > now {
                cleared_counts.insert(code, before - now);
            }
        }

        let previous_by_label: BTreeMap<&str, &SkipReason> = previous
            .examples
            .iter()
            .map(|skip| (skip.label.as_str(), &skip.reason))
            .collect();
        let mut new_examples = Vec::new();
        let mut changed_examples = Vec::new();
        for skip in &self.examples {
            match previous_by_label.get(skip.label.as_str()) {
                None => new_examples.push(skip.to_string()),
                Some(before) if before.code() != skip.reason.code() => changed_examples.push(skip.to_string()),
                Some(_) => {}
            }
        }
        let current_labels: BTreeSet<&str> = self.examples.iter().map(|skip| skip.label.as_str()).collect();
        let cleared_examples: Vec<&str> = previous
            .examples
            .iter()
            .filter(|skip| !current_labels.contains(skip.label.as_str()))
            .map(Skip::label)
            .collect();

        if newly_broken.is_empty()
            && cleared_counts.is_empty()
            && new_examples.is_empty()
            && changed_examples.is_empty()
            && cleared_examples.is_empty()
        {
            return;
        }

        tracing::warn!(
            catalog = %catalog,
            newly_broken = ?newly_broken,
            cleared = ?cleared_counts,
            total_skipped = self.len(),
            new_examples = ?new_examples,
            changed_examples = ?changed_examples,
            cleared_examples = ?cleared_examples,
            "DataHub catalog refresh skips changed"
        );
    }
}

impl From<&LoadReport> for sutura_domain::pinned::CatalogLoadStatus {
    /// Reduces a `LoadReport` to the generic summary [`sutura_domain::pinned::SemanticCatalog::load_status`]
    /// exposes - `github.com/telekom/sutura#2138` part d. The one place
    /// `total`, `counts` and `offenders` are read off this report into that shape, so
    /// `DataHubCatalog::load_status` and any future caller of this conversion cannot disagree about
    /// the reduction. `offenders` comes from [`LoadReport::skips`], which is already bounded at
    /// the report's limit per reason code - this reduction widens nothing, it only renders each retained
    /// [`Skip`] as the adapter-agnostic [`sutura_domain::pinned::SkippedElement`] shape.
    fn from(report: &LoadReport) -> Self {
        let offenders = report
            .skips()
            .iter()
            .map(|skip| {
                let element = sutura_domain::pinned::SkippedElement::new(
                    skip.entity().to_string(),
                    skip.platform().map(ToString::to_string),
                    skip.element().map(ToString::to_string),
                    skip.reason().code(),
                );
                match skip.effect() {
                    Some(effect) => element.with_effect(effect),
                    None => element,
                }
            })
            .collect();
        Self::with_offenders(report.len(), report.counts(), offenders)
            .with_effects(report.effects())
            .with_offender_limit(report.limit)
    }
}

#[cfg(test)]
mod tests {
    use super::SkipReason;
    use crate::REPORTED_SKIP_REASON_COUNT;

    /// The exhaustive or-pattern below names every variant once with no wildcard, and
    /// [`SkipReason::OutOfScope`] - excluded, since [`LoadReport::new`](super::LoadReport::new)
    /// never counts or retains it - has its own arm. A new variant fails this match to compile until
    /// it is placed in an arm. The match does not compare [`REPORTED_SKIP_REASON_COUNT`] with the
    /// enum: `a_reports_reason_count_is_bounded_by_the_enums_own_shape` compares it with its list at
    /// run time.
    #[test]
    fn skip_reason_variant_count_matches_the_named_constant() {
        fn counted_or_zero(reason: &SkipReason) -> usize {
            match reason {
                SkipReason::OwnerWithheld { .. }
                | SkipReason::NoFields
                | SkipReason::NoSchema
                | SkipReason::UnmappedPlatform { .. }
                | SkipReason::InvalidTablePath
                | SkipReason::UnmappedPlatformInstance { .. }
                | SkipReason::InvalidModelName
                | SkipReason::DuplicateModel { .. }
                | SkipReason::InvalidColumn { .. }
                | SkipReason::InvalidColumnDescription { .. }
                | SkipReason::InvalidDescription
                | SkipReason::InvalidPrimaryKey
                | SkipReason::InvalidRelationship
                | SkipReason::InvalidMetric
                | SkipReason::InconsistentMetric
                | SkipReason::InvalidDimension { .. }
                | SkipReason::InvalidMetricDescription
                | SkipReason::MalformedEntity { .. }
                | SkipReason::DanglingRelationshipEndpoint { .. }
                | SkipReason::RelationshipDroppedModel { .. }
                | SkipReason::MetricDroppedModel { .. }
                | SkipReason::RelationshipOutOfScopeModel { .. }
                | SkipReason::MetricOutOfScopeModel { .. } => REPORTED_SKIP_REASON_COUNT,
                SkipReason::OutOfScope => 0,
            }
        }
        assert_eq!(counted_or_zero(&SkipReason::NoFields), REPORTED_SKIP_REASON_COUNT);
        assert_eq!(counted_or_zero(&SkipReason::OutOfScope), 0);
    }

    /// `github.com/telekom/sutura#2152` part b: a merged total is bounded by the adapter's own
    /// finite set of reported reason codes, not by how many elements were skipped. Feeds exactly
    /// one [`Skip`] per counted [`SkipReason`] variant (plus one [`SkipReason::OutOfScope`], which
    /// `LoadReport::new` excludes from `total`) through the real constructor and asserts the
    /// resulting counts tally to [`REPORTED_SKIP_REASON_COUNT`] distinct reasons. The list is a
    /// plain array, not an exhaustive match: a new variant missing from it fails the `reasons.len()`
    /// assertion at run time only when the constant was raised for it.
    #[test]
    fn a_reports_reason_count_is_bounded_by_the_enums_own_shape() {
        use super::{ElementPath, LoadReport, Skip, SkippedEntity};
        use sutura_domain::model::{DimensionName, ModelName};
        use sutura_domain::pinned::OffenderLimit;

        let model = || ModelName::parse("m").expect("a test model name is a model name");
        let dimension = || DimensionName::parse("d").expect("a test dimension is a dimension");
        let skip = |reason: SkipReason| Skip::new(String::from(reason.code()), SkippedEntity::NoUrn, None, None, reason);

        let reasons = [
            SkipReason::NoFields,
            SkipReason::NoSchema,
            SkipReason::UnmappedPlatform {
                platform: String::from("p"),
            },
            SkipReason::InvalidTablePath,
            SkipReason::UnmappedPlatformInstance {
                instance: String::from("i"),
                platform: String::from("p"),
            },
            SkipReason::InvalidModelName,
            SkipReason::DuplicateModel { model: model() },
            SkipReason::InvalidColumn {
                column: String::from("c"),
            },
            SkipReason::InvalidColumnDescription {
                column: ElementPath::new("opaque/field"),
            },
            SkipReason::InvalidDescription,
            SkipReason::InvalidPrimaryKey,
            SkipReason::InvalidRelationship,
            SkipReason::InvalidMetric,
            SkipReason::InconsistentMetric,
            SkipReason::InvalidDimension { dimension: dimension() },
            SkipReason::InvalidMetricDescription,
            SkipReason::MalformedEntity {
                entity: "dataset",
                field: "field",
            },
            SkipReason::DanglingRelationshipEndpoint {
                field: "origin",
                urn: String::from("urn"),
            },
            SkipReason::RelationshipDroppedModel {
                field: "origin",
                model: model(),
            },
            SkipReason::MetricDroppedModel { model: model() },
            SkipReason::OwnerWithheld { count: 1 },
            SkipReason::RelationshipOutOfScopeModel {
                field: "origin",
                model: model(),
            },
            SkipReason::MetricOutOfScopeModel { model: model() },
        ];
        assert_eq!(
            reasons.len(),
            REPORTED_SKIP_REASON_COUNT,
            "one Skip per counted variant, no more, no fewer"
        );

        let mut skips: Vec<Skip> = reasons.into_iter().map(skip).collect();
        skips.push(skip(SkipReason::OutOfScope));

        let report = LoadReport::new(skips, OffenderLimit::DEFAULT);
        assert_eq!(
            report.len(),
            REPORTED_SKIP_REASON_COUNT,
            "OutOfScope is excluded from the total"
        );
        assert_eq!(
            report.counts().len(),
            REPORTED_SKIP_REASON_COUNT + 1,
            "a merged load's reason count is bounded by the enum's own finite shape, not by skip \
             volume - plus OutOfScope's own tally, which counts() keeps even though it is excluded \
             from total and examples"
        );
    }
}
