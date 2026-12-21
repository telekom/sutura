//! Whether what a catalog said holds together: the assembled [`Definitions`] and every
//! cross-reference check that had to pass before one could exist.
//!
//! [`super`] is what a catalog SAYS - a model, a join, a dimension, a metric, each of them a
//! declaration that means nothing about its neighbours. This is the other half of that sentence: the
//! one place those declarations are read against each other, and the type that exists only where
//! they agreed. Splitting the two is what lets the resolver assume a metric's model exists and a
//! dimension's column is real, because there is exactly one gate between an adapter's reading and a
//! [`Definitions`].
//!
//! # Why a separate file
//!
//! `cargo xtask max-lines` fails at a thousand lines under `crates/` and cannot be exempted, and
//! [`super`] plus this reached it. The seam is the one [`super`]'s own header already named - *the
//! declarations and the cross-reference checks* - so this is that sentence's second half becoming a
//! file rather than a place the file happened to be cut. Same arrangement, and the same reason, as
//! `super::authored`: the names stay where they were, because the module is the unit of API and the
//! files are not.

use std::collections::{BTreeMap, BTreeSet};

use super::labels;
use super::{Column, DefinitionsByteBound, Dimension, MAX_VALUES_PER_DIMENSION, Metric, Model, Relationship, TIME_BUCKET_LABEL};
use crate::measure::Term;
use crate::model::{
    Aggregate, ColumnName, DimensionName, IdentifierCase, MetricName, ModelName, RelationshipName, SourceName, TableName,
};
use crate::plan::LinkKind;

/// Everything a catalog said, with its cross-references checked.
///
/// `BTreeMap` throughout rather than `HashMap`, and that is load-bearing: the digest is taken over
/// the serialized form of this value, and an unordered map serializes in whatever order its hasher
/// chose this run. A digest that moves without the content moving is a digest nobody trusts, and
/// then the pinning is decoration.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Definitions {
    models: BTreeMap<ModelName, Model>,
    relationships: BTreeMap<RelationshipName, Relationship>,
    metrics: BTreeMap<MetricName, Metric>,
}

/// Why a set of definitions does not hold together.
///
/// Most variants are a dangling reference of some kind, and the rest are two declarations that
/// cannot both stand. Catching them here, once, is what lets the resolver assume that a metric's
/// model exists and that a dimension's column is real: without it each of those becomes a runtime
/// branch on the query path, and the failure surfaces as a data system error rather than as a
/// refusal.
///
/// **Three variants are raised by [`Metric::new`] and not by [`Definitions::assemble`]** -
/// [`Self::DuplicateDimension`], [`Self::TwoDimensionsOneLabel`] and [`Self::MetricShadowsTimeBucket`],
/// all about a name the constructor is the last place that can see. They are in this enum anyway, so an
/// adapter maps one type from both seams.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InconsistentDefinitions {
    #[error("model {model} is declared twice")]
    DuplicateModel { model: ModelName },
    #[error("metric {metric} is declared twice")]
    DuplicateMetric { metric: MetricName },
    #[error("relationship {relationship} is declared twice")]
    DuplicateRelationship { relationship: RelationshipName },
    /// A model's primary-key evidence names a column the model does not declare.
    #[error("model {model} names {column} in its primary key, which it does not declare as a column")]
    UnknownPrimaryKeyColumn { model: ModelName, column: ColumnName },
    /// One metric declaring the same dimension twice.
    ///
    /// Raised by [`Metric::new`], which is the only place the pair is still visible; that
    /// constructor's own note is where the argument lives.
    #[error("metric {metric} declares dimension {dimension} twice")]
    DuplicateDimension { metric: MetricName, dimension: DimensionName },
    #[error("metric {metric} names model {model}, which is not declared")]
    UnknownModel { metric: MetricName, model: ModelName },
    /// A ratio term names a model - `telekom/sutura#780`'s vocabulary - that this catalog does not
    /// declare at all. The same dangling reference [`Self::UnknownModel`] is for the metric's own
    /// model, one field further into the measure.
    #[error("metric {metric} measures a term on model {model}, which is not declared")]
    UnknownTermModel { metric: MetricName, model: ModelName },
    #[error("metric {metric} measures column {column}, which model {model} does not declare")]
    UnknownMeasureColumn {
        metric: MetricName,
        model: ModelName,
        column: ColumnName,
    },
    #[error("metric {metric} has a required filter on column {column}, which model {model} does not declare")]
    UnknownRequiredFilterColumn {
        metric: MetricName,
        model: ModelName,
        column: ColumnName,
    },
    #[error("metric {metric} uses time column {column}, which model {model} does not declare")]
    UnknownTimeColumn {
        metric: MetricName,
        model: ModelName,
        column: ColumnName,
    },
    #[error("metric {metric} declares no grain, so no question about it could resolve")]
    NoGrains { metric: MetricName },
    #[error("dimension {dimension} of metric {metric} is reached via relationship {relationship}, which is not declared")]
    UnknownRelationship {
        metric: MetricName,
        dimension: DimensionName,
        relationship: RelationshipName,
    },
    #[error("relationship {relationship} joins from model {model}, which is not declared")]
    RelationshipFromUnknownModel {
        relationship: RelationshipName,
        model: ModelName,
    },
    #[error("relationship {relationship} joins to model {model}, which is not declared")]
    RelationshipToUnknownModel {
        relationship: RelationshipName,
        model: ModelName,
    },
    #[error("relationship {relationship} joins on column {column}, which model {model} does not declare")]
    RelationshipUnknownColumn {
        relationship: RelationshipName,
        model: ModelName,
        column: ColumnName,
    },
    #[error(
        "relationship {relationship} declares its keys compare as {}, which the declared types of its columns contradict",
        .declared.word()
    )]
    RelationshipComparisonContradicted {
        relationship: RelationshipName,
        declared: LinkKind,
    },
    /// A relationship names a model whose table is a files-source [`crate::model::ObjectKey`], on
    /// either end.
    ///
    /// Files-source object keys are not relationship endpoints. Discovery-only models may have
    /// descriptive relationships, but cannot supply an executable join path.
    #[error("relationship {relationship} names model {model}, whose table is a files-source object key and cannot be joined")]
    RelationshipObjectStoreModel {
        relationship: RelationshipName,
        model: ModelName,
    },
    #[error("dimension {dimension} of metric {metric} names column {column}, which model {model} does not declare")]
    UnknownDimensionColumn {
        metric: MetricName,
        dimension: DimensionName,
        model: ModelName,
        column: ColumnName,
    },
    #[error(
        "dimension {dimension} of metric {metric} is reached via relationship {relationship}, which does not start at the metric's model {model}"
    )]
    RelationshipNotFromMetricModel {
        metric: MetricName,
        dimension: DimensionName,
        relationship: RelationshipName,
        model: ModelName,
    },
    #[error(
        "dimension {dimension} of metric {metric} joins along {relationship}, which may duplicate rows and so would change the measure"
    )]
    JoinWouldDuplicateRows {
        metric: MetricName,
        dimension: DimensionName,
        relationship: RelationshipName,
        /// Which hop of the chain the relationship is - 1 for the single-hop case, so an author
        /// reading the report finds the line to fix.
        hop: usize,
    },
    #[error(
        "dimension {dimension} of metric {metric} chains {relationship} after {previous}, but {relationship} starts at a model {previous} does not end at, so the chain is a set of relationships rather than a path"
    )]
    ChainDoesNotJoinUp {
        metric: MetricName,
        dimension: DimensionName,
        previous: RelationshipName,
        relationship: RelationshipName,
    },
    #[error(
        "dimension {dimension} of metric {metric} declares an empty value allowlist, so it permits filtering and permits no value"
    )]
    EmptyAllowlist { metric: MetricName, dimension: DimensionName },
    /// More declared values than [`MAX_VALUES_PER_DIMENSION`].
    ///
    /// Checked here rather than at
    /// [`DimensionValue::parse`](crate::catalog::DimensionValue::parse), because a count is not a
    /// fact about one value: each of ten thousand values can be inside every per-value bound and
    /// the list of them is still the whole of one dimension's line in a rendered prompt. Same
    /// reason [`crate::knowledge::MAX_KNOWLEDGE_BYTES`] is checked over a bundle rather than over a
    /// note.
    #[error("dimension {dimension} of metric {metric} declares {count} values, and at most {limit} may be declared")]
    TooManyValues {
        metric: MetricName,
        dimension: DimensionName,
        count: usize,
        limit: usize,
    },
    #[error(
        "dimension {dimension} of metric {metric} is named {TIME_BUCKET_LABEL}, which is the label the time bucket is projected under"
    )]
    DimensionShadowsTimeBucket { metric: MetricName, dimension: DimensionName },
    /// A dimension whose label spells the metric's name or label, or whose name spells the label of a
    /// labelled metric. A dimension that declares no label is answered under its name.
    #[error(
        "dimension {dimension} of metric {metric} clashes with the metric: its label (its name when it declares none) spells the metric's name or label, or its name spells the metric's label"
    )]
    DimensionShadowsMeasure { metric: MetricName, dimension: DimensionName },
    /// Two dimensions of one metric that cannot be told apart in a question and its answer: their
    /// names fold together, their answer labels do, or the label of one spells the name of the other.
    ///
    /// **The pair the two variants above could not see**: a dimension was folded against the time
    /// bucket and against the measure, and every label was folded against every table, while two
    /// dimensions were compared by nothing at all.
    ///
    /// Raised by [`Metric::new`], which is where the measured cost of a folded pair and the argument
    /// for asking before the keying both live. `first` and `second` are in the order the document
    /// declared them, which is what makes the message tell an author which of the two to rename.
    /// Both are the DECLARED names and neither is normalised: the unfolded ones are what is written
    /// in the file.
    #[error(
        "metric {metric} declares dimensions {first} and {second}, which are one name or one answer label once case is folded"
    )]
    TwoDimensionsOneLabel {
        metric: MetricName,
        first: DimensionName,
        second: DimensionName,
    },
    #[error("metric {metric} is named {TIME_BUCKET_LABEL}, which is the label the time bucket is projected under")]
    MetricShadowsTimeBucket { metric: MetricName },
    /// One dimension name answered under two labels by two metrics, so a question over both
    /// projects it as two columns and plans stacked on them refuse at query time for a key the
    /// caller did not choose.
    ///
    /// Raised by [`Definitions::assemble`], because no one metric can see the others. `first` is
    /// the earlier metric in name order. The labels are not carried: the variant stays within the
    /// size `Result` error types in this workspace are held to, and the two metrics name where to
    /// read them.
    #[error("dimension {dimension} is projected under different labels by metrics {first} and {second}")]
    DimensionLabelsDisagree {
        dimension: DimensionName,
        first: MetricName,
        second: MetricName,
    },
    /// Metrics answered under labels that fold together, so a question that asks for two of them
    /// projects two measure columns under one label.
    ///
    /// Raised by [`Definitions::assemble`], because no one metric can see the others. `metrics` is
    /// the whole group that shares one ASCII-lowercase effective label - the declared answer label,
    /// else the name - in name order and at least two long, so a caller that drops the group drops
    /// every twin. The comparison is the lowercase of each label, which is
    /// [`IdentifierCase::COARSEST`]'s identity for the identifier text a label parses to.
    /// **The limit:** the measured wrong number is [`Self::TwoDimensionsOneLabel`]'s, on one `DuckDB`
    /// projection of two folded dimension labels. What each target does with folded measure labels
    /// was not run, so a group is refused for every target rather than for one seen to misbehave.
    /// Spellings are not normalised.
    #[error(
        "metrics {} are answered under one label once case is folded",
        .metrics.iter().map(MetricName::as_str).collect::<Vec<_>>().join(", ")
    )]
    MetricsOneLabel { metrics: Vec<MetricName> },
    /// A metric answered under a label that spells another metric's name.
    #[error("metric {metric} is answered under a label that spells the name of metric {other}")]
    MetricLabelSpellsName { metric: MetricName, other: MetricName },
    /// Metrics whose names fold together, although their answer labels do not.
    ///
    /// A question that asks for both is refused at query time, because a metric is asked for by its
    /// name, so the catalog that holds both is refused here. Checked after [`Self::MetricsOneLabel`],
    /// so a catalog that declares no label reports that variant, as it always did. `metrics` is the
    /// whole group, in name order and at least two long.
    #[error(
        "metrics {} are one name once case is folded, so no question can ask for both",
        .metrics.iter().map(MetricName::as_str).collect::<Vec<_>>().join(", ")
    )]
    MetricsOneName { metrics: Vec<MetricName> },
    /// A label this metric projects is spelled the same as a table its statement reads.
    ///
    /// **This one is a wrong-answer report rather than a hypothetical, and it was found by a live
    /// run.** A `BigQuery` submission came back `400 invalidQuery` - *"Cannot access field day on a
    /// value with type INT64"* - because the metric's label equalled the table name, and `GoogleSQL`
    /// resolved the qualifier in `table.column` to the **select-list alias** instead of to the table.
    /// Same root as the unqualified table itself: a physical name that nothing checked against the
    /// labels beside it.
    ///
    /// It is refused for **every** dialect rather than for the one that reported it, because a rule
    /// about which of two things a qualifier binds to is precisely the kind of difference nobody
    /// should be maintaining per target - and the alternative outcomes across five dialects are a
    /// wrong number, a rejected statement and silence.
    ///
    /// **The comparison folds case, and it did not until a review reproduced the hole.** `GoogleSQL`'s
    /// lexical reference lists *aliases within a query* and *column names* as NOT case-sensitive
    /// (checked 2026-08-30), so a table named `Orders` beside a projected label `orders` passed an
    /// equality check here and then collided in the generated statement exactly like the live
    /// same-case failure above. [`IdentifierCase`] is the vocabulary,
    /// `sutura_sql::Dialect::identifier_case` is the per-target declaration, and
    /// [`IdentifierCase::COARSEST`] is what this check compares under - see that type for why a
    /// dialect-agnostic bundle has to be held to the coarsest rule rather than to the serving
    /// target's.
    ///
    /// **The time bucket's label is not held against a table.** The generator aliases a table whose
    /// name folds to a projected label. `DuckDB`, Postgres, `ClickHouse`, `BigQuery` and Oracle read a
    /// table named `period` that way; Foundry has no registered data system. No data-system cell covers
    /// a table named like a metric's or a dimension's label, so those stay refused.
    ///
    /// `label` is a `String`: which kind of label collided is not what a reader branches on.
    #[error("metric {metric} projects the label {label}, which is also the name of the table {table} its statement reads")]
    LabelShadowsTable {
        metric: MetricName,
        label: String,
        table: TableName,
    },
    /// The aggregate cap over every column, required filter, dimension value and description this
    /// bundle carries. What [`DefinitionsByteBound`] bounds.
    ///
    /// A model's own column count and a metric's own required-filter count are both uncapped, so a
    /// catalog of many small, individually-legal declarations is not a catalog any per-item cap can
    /// see - the same argument [`crate::knowledge::MAX_KNOWLEDGE_BYTES`] makes over a bundle of
    /// notes.
    ///
    /// `columns`, `descriptions` and `metric_prose` split the total three ways - identifiers and
    /// declared types, model/column description text, and everything from the metric layer
    /// (required filters, dimension values, metric and dimension descriptions) - so an operator
    /// whose catalog is over the bound can see what to trim rather than guess
    /// (`github.com/telekom/sutura#2071`).
    #[error(
        "this catalog's definitions carry {bytes} authored bytes, and the limit is {limit} \
         ({columns} in model, table, column and relationship-key identifiers, {descriptions} in \
         descriptions, {metric_prose} in metric and dimension prose: required filters, allowed \
         values and descriptions)"
    )]
    DefinitionsTooLarge {
        bytes: usize,
        limit: usize,
        columns: usize,
        descriptions: usize,
        metric_prose: usize,
    },
    /// A cross-model ratio's shared calendar is not reachable from one of its fact models
    /// (`telekom/sutura#780`). The metric lists its shared calendars, and every model a ratio term
    /// names - including the metric's own - must declare a relationship FROM itself TO the calendar
    /// listed on its source, the direction each fact leg joins it in. A model that does not is a
    /// definition that loads but whose ratio can never be bucketed through the shared calendar,
    /// so it is refused at declaration time rather than at query time.
    #[error("metric {metric} declares shared calendar {calendar}, which model {model} has no relationship to")]
    SharedCalendarNotReachable {
        metric: MetricName,
        calendar: ModelName,
        model: ModelName,
    },
    /// Two of a metric's shared calendars sit on one data system. A fact leg joins the calendar
    /// inside its own statement, and a source with two calendars leaves no one of them to join.
    #[error("metric {metric} lists shared calendars {first} and {second}, which are both on source {data_system}")]
    SharedCalendarsShareASource {
        metric: MetricName,
        data_system: SourceName,
        first: ModelName,
        second: ModelName,
    },
    /// A fact model of a cross-model ratio whose data system has no listed calendar. Its leg could
    /// not join a calendar inside its own statement, so the ratio could never be bucketed there.
    #[error("metric {metric} lists no shared calendar on source {data_system}, where model {model} lives")]
    NoSharedCalendarOnSource {
        metric: MetricName,
        model: ModelName,
        data_system: SourceName,
    },
    /// Two listed calendars declare the metric's time column as different kinds of type (a date and
    /// text, say). Each leg buckets on its own source's calendar and the combiner joins the buckets
    /// above, so two kinds is a join that can silently match nothing. A type that is undeclared or
    /// of a kind `LinkKind::declared` does not know is not compared.
    #[error("metric {metric}'s time column {column} is of different kinds on shared calendars {first} and {other}")]
    SharedCalendarsDisagreeOnTimeType {
        metric: MetricName,
        column: ColumnName,
        first: ModelName,
        other: ModelName,
    },
    /// A cross-model ratio term whose aggregate has no value over no rows (`telekom/sutura#780`).
    ///
    /// The two facts are combined drill-across, and a group one fact never reached reads that
    /// fact's side as its aggregate over the empty set - 0 for a sum, a count or a conditional
    /// count, the owner's rule. An average, a minimum or a maximum has no such value, so a ratio
    /// using one on either side cannot be answered for every group; refused at declaration.
    #[error("metric {metric} is a cross-model ratio with a {aggregate} term, which has no value over no rows")]
    CrossModelTermHasNoEmptyValue { metric: MetricName, aggregate: Aggregate },
    /// A cross-model ratio term counting distinct values (`telekom/sutura#780`). A cross-model ratio
    /// is always two fact legs combined above, and a distinct count cannot be re-aggregated across
    /// legs, so the definition could never be answered; refused at declaration rather than when asked.
    #[error("metric {metric} is a cross-model ratio with a {aggregate} term, which cannot be re-aggregated across two facts")]
    CrossModelTermDoesNotReaggregate { metric: MetricName, aggregate: Aggregate },
    /// A cross-model ratio declaring an anchor (`telekom/sutura#780`, `docs/adr/0002`'s fourth
    /// amendment). The boot check executes an anchor as one statement over the metric's own model,
    /// and a cross-model ratio is two fact statements combined above the port, so no anchor on one
    /// is certified. Refused at load, naming the metric, rather than failing the boot check for the
    /// whole bundle.
    #[error("metric {metric} declares an anchor, which is not certified on a cross-model ratio")]
    AnchorOnCrossModelRatio { metric: MetricName },
}

impl Definitions {
    /// Convenience over [`Self::assemble_bounded`] at [`DefinitionsByteBound::default`], for a
    /// single-catalog fixture that has no `max_definitions_bytes` to read - a test, or
    /// `sutura-conformance`'s golden harness. Every catalog adapter calls
    /// [`Self::assemble_bounded`] directly with its own declared bound; a composer merging several
    /// contributors must do the same with [`DefinitionsByteBound::composed`], never default this.
    ///
    /// Takes vectors rather than maps so the duplicate checks are ours: a caller that built a map
    /// first has already silently dropped one of a duplicated pair, and "the second declaration of
    /// revenue won" is not a thing to discover from a number.
    ///
    /// Not behind `test-fakes` like [`Self::from_parts`] is: every shipped adapter and composer
    /// calls [`Self::assemble_bounded`] directly with its own or its composed bound, so nothing
    /// shipped is meant to reach this convenience - checked against the default bound, never
    /// unbounded - instead; but that is held by review only, not by a gate, since its callers are
    /// test code in OTHER crates (`sutura-cli`, `sutura-conformance`), where `cfg(test)` on this
    /// crate does not hold: that cfg only turns on when `sutura-domain` itself is under test, not
    /// when a dependent crate's own tests are. Gating it that way left it absent from those crates'
    /// test builds entirely, so it stays a plain, ungated function instead.
    pub fn assemble(
        models: Vec<Model>,
        relationships: Vec<Relationship>,
        metrics: Vec<Metric>,
    ) -> Result<Self, InconsistentDefinitions> {
        Self::assemble_bounded(models, relationships, metrics, DefinitionsByteBound::default())
    }

    /// Same as [`Self::assemble`], checked against a caller-declared bound rather than
    /// [`DefinitionsByteBound::default`] - `catalogs[].max_definitions_bytes`, per catalog
    /// (`github.com/telekom/sutura#2071`).
    pub fn assemble_bounded(
        models: Vec<Model>,
        relationships: Vec<Relationship>,
        metrics: Vec<Metric>,
        bound: DefinitionsByteBound,
    ) -> Result<Self, InconsistentDefinitions> {
        let mut model_map: BTreeMap<ModelName, Model> = BTreeMap::new();
        for model in models {
            if let Some(existing) = model_map.insert(model.name.clone(), model) {
                return Err(InconsistentDefinitions::DuplicateModel { model: existing.name });
            }
        }
        // No primary-key cross-check here: `Model::with_primary_key` already refused a dangling
        // key at construction, against the same model's own columns, so every `Model` this map
        // holds already has one that exists - unrepresentable rather than checked twice.

        let mut relationship_map: BTreeMap<RelationshipName, Relationship> = BTreeMap::new();
        for relationship in relationships {
            Self::check_relationship(&model_map, &relationship)?;
            if let Some(existing) = relationship_map.insert(relationship.name().clone(), relationship) {
                return Err(InconsistentDefinitions::DuplicateRelationship {
                    relationship: existing.name().clone(),
                });
            }
        }

        let mut metric_map: BTreeMap<MetricName, Metric> = BTreeMap::new();
        for metric in metrics {
            Self::check_metric(&model_map, &relationship_map, &metric)?;
            if let Some(existing) = metric_map.insert(metric.name.clone(), metric) {
                return Err(InconsistentDefinitions::DuplicateMetric { metric: existing.name });
            }
        }

        labels::check_metrics_fold_apart(&metric_map)?;
        labels::check_metric_labels_spell_no_name(&metric_map)?;
        labels::check_dimension_labels_agree(&metric_map)?;

        let assembled = Self {
            models: model_map,
            relationships: relationship_map,
            metrics: metric_map,
        };
        let breakdown = assembled.authored_bytes();
        let bytes = breakdown.total();
        let limit = bound.get();
        if bytes > limit {
            return Err(InconsistentDefinitions::DefinitionsTooLarge {
                bytes,
                limit,
                columns: breakdown.columns,
                descriptions: breakdown.descriptions,
                metric_prose: breakdown.metric_prose,
            });
        }
        Ok(assembled)
    }

    /// Builds [`Definitions`] from pre-assembled maps without cross-reference checking.
    ///
    /// Behind the `test-fakes` feature, so no shipped artefact contains it: a broken bundle built
    /// this way is a fake that simulates what a buggy catalog adapter could produce, letting a
    /// downstream test provoke a `BundleInconsistent` variant through `sutura_semantic::compile`.
    /// `assemble` is the only constructor a shipped build reaches; this one exists so a test does
    /// not have to monkeypatch the assembler.
    #[cfg(any(test, feature = "test-fakes"))]
    pub const fn from_parts(
        models: BTreeMap<ModelName, Model>,
        relationships: BTreeMap<RelationshipName, Relationship>,
        metrics: BTreeMap<MetricName, Metric>,
    ) -> Self {
        Self {
            models,
            relationships,
            metrics,
        }
    }

    /// The authored bytes across the whole bundle, split by what an operator over the bound could
    /// trade off. What [`DefinitionsByteBound`] bounds.
    fn authored_bytes(&self) -> DefinitionsByteBreakdown {
        let models = self
            .models
            .values()
            .map(model_breakdown)
            .fold(DefinitionsByteBreakdown::default(), DefinitionsByteBreakdown::plus);
        let relationships = sum_bytes(self.relationships.values().map(relationship_bytes));
        let metrics = self
            .metrics
            .values()
            .map(metric_breakdown)
            .fold(DefinitionsByteBreakdown::default(), DefinitionsByteBreakdown::plus);
        DefinitionsByteBreakdown {
            columns: models.columns.saturating_add(relationships).saturating_add(metrics.columns),
            descriptions: models.descriptions.saturating_add(metrics.descriptions),
            metric_prose: metrics.metric_prose,
        }
    }

    fn check_relationship(
        models: &BTreeMap<ModelName, Model>,
        relationship: &Relationship,
    ) -> Result<(), InconsistentDefinitions> {
        let from =
            models
                .get(relationship.origin_model())
                .ok_or_else(|| InconsistentDefinitions::RelationshipFromUnknownModel {
                    relationship: relationship.name().clone(),
                    model: relationship.origin_model().clone(),
                })?;
        let to = models
            .get(relationship.target_model())
            .ok_or_else(|| InconsistentDefinitions::RelationshipToUnknownModel {
                relationship: relationship.name().clone(),
                model: relationship.target_model().clone(),
            })?;
        for model in [from, to] {
            if model.table().as_object_key().is_some() {
                return Err(InconsistentDefinitions::RelationshipObjectStoreModel {
                    relationship: relationship.name().clone(),
                    model: model.name.clone(),
                });
            }
        }
        // Every key's origin must be a column of the origin model and every key's target a column
        // of the target model. A compound key is refused if any one of its columns is undeclared:
        // the join is an `AND` over the whole set, so a missing column is a statement that cannot
        // render, and the whole set is what promises the target unique.
        for key in relationship.keys().iter() {
            let (from_column, to_column) = (key.origin(), key.target());
            for (model, column) in [(from, from_column), (to, to_column)] {
                if !model.has_column(column) {
                    return Err(InconsistentDefinitions::RelationshipUnknownColumn {
                        relationship: relationship.name().clone(),
                        model: model.name.clone(),
                        column: column.clone(),
                    });
                }
            }
        }
        if let Some(declared) = relationship.comparison()
            && comparison_contradicted(declared, relationship, from, to)
        {
            return Err(InconsistentDefinitions::RelationshipComparisonContradicted {
                relationship: relationship.name().clone(),
                declared,
            });
        }
        Ok(())
    }

    fn check_metric(
        models: &BTreeMap<ModelName, Model>,
        relationships: &BTreeMap<RelationshipName, Relationship>,
        metric: &Metric,
    ) -> Result<(), InconsistentDefinitions> {
        let model = models
            .get(&metric.model)
            .ok_or_else(|| InconsistentDefinitions::UnknownModel {
                metric: metric.name.clone(),
                model: metric.model.clone(),
            })?;
        // Every term the measure reads, checked against the model THAT TERM names - the metric's own
        // when a term names none, or a `telekom/sutura#780` ratio side's own model when it does.
        // `Measure::columns`/`Measure::models` are the two places that know, positionally paired, so
        // a shape added to either cannot be forgotten here - the failure this loop replaces, from
        // when a measure was one column and the check read it directly.
        if let Some(measure) = metric.computation.measure() {
            for (column, term_model) in measure.columns().into_iter().zip(measure.models()) {
                let owning = match term_model {
                    None => model,
                    Some(name) => models.get(name).ok_or_else(|| InconsistentDefinitions::UnknownTermModel {
                        metric: metric.name.clone(),
                        model: name.clone(),
                    })?,
                };
                if !owning.has_column(column) {
                    return Err(InconsistentDefinitions::UnknownMeasureColumn {
                        metric: metric.name.clone(),
                        model: owning.name.clone(),
                        column: column.clone(),
                    });
                }
                if term_model.is_some() {
                    Self::check_labels_against_table(metric, owning.table_name())?;
                }
            }
        }
        // A required filter is applied to every question about the metric, so a column it names that
        // does not exist is a metric that can never be answered - and the error has to say that
        // rather than surfacing later as a rejected statement.
        for filter in &metric.required_filters {
            if !model.has_column(filter.column()) {
                return Err(InconsistentDefinitions::UnknownRequiredFilterColumn {
                    metric: metric.name.clone(),
                    model: model.name.clone(),
                    column: filter.column().clone(),
                });
            }
        }
        if !model.has_column(&metric.time_column) {
            return Err(InconsistentDefinitions::UnknownTimeColumn {
                metric: metric.name.clone(),
                model: model.name.clone(),
                column: metric.time_column.clone(),
            });
        }
        if metric.grains.is_empty() {
            return Err(InconsistentDefinitions::NoGrains {
                metric: metric.name.clone(),
            });
        }
        // The metric's own model, which every statement about it reads. Each dimension's owning model
        // is checked in `check_dimension`, where the relationship has already been resolved.
        Self::check_labels_against_table(metric, model.table_name())?;
        for dimension in metric.dimensions.values() {
            Self::check_dimension(models, relationships, metric, model, dimension)?;
        }
        Self::check_cross_model(models, relationships, metric)
    }

    /// One cross-model ratio term's aggregate: it must have a value over no rows (the empty-set rule
    /// reads an absent fact's leaves as it) and re-aggregate across the two fact legs.
    fn check_cross_model_aggregate(metric: &Metric, aggregate: Aggregate) -> Result<(), InconsistentDefinitions> {
        match aggregate {
            Aggregate::Avg | Aggregate::Min | Aggregate::Max => Err(InconsistentDefinitions::CrossModelTermHasNoEmptyValue {
                metric: metric.name.clone(),
                aggregate,
            }),
            Aggregate::CountDistinct => Err(InconsistentDefinitions::CrossModelTermDoesNotReaggregate {
                metric: metric.name.clone(),
                aggregate,
            }),
            Aggregate::Sum | Aggregate::Count => Ok(()),
        }
    }

    /// `telekom/sutura#780`'s load checks for a cross-model ratio: it declares no anchor, every term
    /// has a value over no rows, and the shared calendar is one each fact can join. Split from
    /// [`Self::check_metric`] to keep that function under the CRAP threshold.
    fn check_cross_model(
        models: &BTreeMap<ModelName, Model>,
        relationships: &BTreeMap<RelationshipName, Relationship>,
        metric: &Metric,
    ) -> Result<(), InconsistentDefinitions> {
        // `telekom/sutura#780`: a cross-model ratio buckets both facts through a shared calendar
        // model, reached via a relationship from each fact model. Checked here, at load, because a
        // calendar one fact cannot reach is a definition whose ratio can never be bucketed - the
        // refusal is at declaration time, which is where this repo puts them. Only the models a
        // ratio term actually names are checked: a one-model metric has no cross-model term, so its
        // shared calendars (if set) are checked against just its own model.
        if let Some(measure) = metric.computation.measure()
            && measure.models().into_iter().flatten().any(|named| named != &metric.model)
        {
            if metric.anchor.is_some() {
                return Err(InconsistentDefinitions::AnchorOnCrossModelRatio {
                    metric: metric.name.clone(),
                });
            }
            for term in measure.terms() {
                if let Term::Aggregate(inner) = term {
                    Self::check_cross_model_aggregate(metric, inner.aggregate())?;
                }
            }
        }
        if let Some(calendars) = metric.shared_calendars.as_ref() {
            super::calendar::check(models, relationships, metric, calendars)?;
        }
        Ok(())
    }

    fn check_dimension(
        models: &BTreeMap<ModelName, Model>,
        relationships: &BTreeMap<RelationshipName, Relationship>,
        metric: &Metric,
        model: &Model,
        dimension: &Dimension,
    ) -> Result<(), InconsistentDefinitions> {
        labels::check_dimension(metric, dimension)?;
        if dimension.allowed_values.as_ref().is_some_and(BTreeSet::is_empty) {
            return Err(InconsistentDefinitions::EmptyAllowlist {
                metric: metric.name.clone(),
                dimension: dimension.name.clone(),
            });
        }
        // The count, which no per-value parse can see. Read from the assembled set rather than from
        // what the adapter handed over, so two adapters that spell the same allowlist differently -
        // a list with a repeat in it, a mapping - are held to the same number of DISTINCT values.
        if let Some(count) = dimension
            .allowed_values
            .as_ref()
            .map(BTreeSet::len)
            .filter(|count| *count > MAX_VALUES_PER_DIMENSION)
        {
            return Err(InconsistentDefinitions::TooManyValues {
                metric: metric.name.clone(),
                dimension: dimension.name.clone(),
                count,
                limit: MAX_VALUES_PER_DIMENSION,
            });
        }

        // A chain walks hop by hop, and `owning` tracks where the walk stands: the metric's model
        // before the first hop, each hop's target after it. That makes the link-up check the same
        // comparison for every hop - hop N's origin must be where the walk stands - while the error
        // it reports differs: hop 1 failing is a relationship that does not start at the metric's
        // model, hop N failing is a chain that is a set of relationships rather than a path.
        let mut owning = model;
        if let Some(chain) = dimension.via.as_ref() {
            for (hop, name) in chain.as_slice().iter().enumerate() {
                let relationship = relationships
                    .get(name)
                    .ok_or_else(|| InconsistentDefinitions::UnknownRelationship {
                        metric: metric.name.clone(),
                        dimension: dimension.name.clone(),
                        relationship: name.clone(),
                    })?;
                if relationship.origin_model() != &owning.name {
                    if hop == 0 {
                        return Err(InconsistentDefinitions::RelationshipNotFromMetricModel {
                            metric: metric.name.clone(),
                            dimension: dimension.name.clone(),
                            relationship: name.clone(),
                            model: metric.model.clone(),
                        });
                    }
                    // No indexing: the previous hop is the last name before this one.
                    let previous = chain
                        .as_slice()
                        .split_at(hop)
                        .0
                        .last()
                        .cloned()
                        .unwrap_or_else(|| name.clone());
                    return Err(InconsistentDefinitions::ChainDoesNotJoinUp {
                        metric: metric.name.clone(),
                        dimension: dimension.name.clone(),
                        previous,
                        relationship: name.clone(),
                    });
                }
                if relationship.join_type().may_duplicate_rows() {
                    return Err(InconsistentDefinitions::JoinWouldDuplicateRows {
                        metric: metric.name.clone(),
                        dimension: dimension.name.clone(),
                        relationship: name.clone(),
                        hop: hop.saturating_add(1),
                    });
                }
                // A chain may cross a data system boundary at any hop, and as often as it likes: the
                // plan counts each crossing as a lookup leg and refuses a question past the cap.
                let target = models.get(relationship.target_model()).ok_or_else(|| {
                    InconsistentDefinitions::RelationshipToUnknownModel {
                        relationship: name.clone(),
                        model: relationship.target_model().clone(),
                    }
                })?;
                Self::check_labels_against_table(metric, target.table_name())?;
                owning = target;
            }
        }

        if !owning.has_column(&dimension.column) {
            return Err(InconsistentDefinitions::UnknownDimensionColumn {
                metric: metric.name.clone(),
                dimension: dimension.name.clone(),
                model: owning.name.clone(),
                column: dimension.column.clone(),
            });
        }
        Ok(())
    }

    /// Every label this metric and its dimensions project except the time bucket's, against one table
    /// name that metric's declaration names.
    ///
    /// **Every such label against every table, which is stricter than the collision that has to bite and
    /// deliberately so.** A joined table is in the `FROM` only when a dimension reached through it is
    /// asked for, but any *other* dimension can be asked for in the same question - so which pairs
    /// can meet at query time is a function of the question, and a load-time check that tried to
    /// predict it would be a check that sometimes let one through. Refusing the whole cross product
    /// costs a catalog author one rename and cannot be wrong in the direction that returns a number.
    ///
    /// [`TIME_BUCKET_LABEL`] is not in the list: the generator aliases a table of that name.
    ///
    /// Compared under [`IdentifierCase::COARSEST`], not by equality: a table `Orders` collides with
    /// the label `orders`. The variant's own note carries the report and the doc reference.
    ///
    /// **Called for the tables a metric's declaration names:** its own model, a ratio term's model,
    /// every hop target of each dimension's chain, and each shared calendar. **The limit:** the live
    /// collision was on the metric's own table. For every other table named here, whether a label
    /// reaches a shadowing position on each target was not run, so it is refused because the cross
    /// product is. A table a statement reads that no declaration names is not checked.
    pub(super) fn check_labels_against_table(metric: &Metric, table: &TableName) -> Result<(), InconsistentDefinitions> {
        let projected = std::iter::once(metric.answer_label()).chain(metric.dimensions.values().map(Dimension::answer_label));
        for label in projected {
            if IdentifierCase::COARSEST.names_one_thing(label, table.as_str()) {
                return Err(InconsistentDefinitions::LabelShadowsTable {
                    metric: metric.name.clone(),
                    label: String::from(label),
                    table: table.clone(),
                });
            }
        }
        Ok(())
    }

    #[inline]
    pub const fn models(&self) -> &BTreeMap<ModelName, Model> {
        &self.models
    }

    #[inline]
    pub const fn relationships(&self) -> &BTreeMap<RelationshipName, Relationship> {
        &self.relationships
    }

    #[inline]
    pub const fn metrics(&self) -> &BTreeMap<MetricName, Metric> {
        &self.metrics
    }

    #[inline]
    pub fn metric(&self, name: &MetricName) -> Option<&Metric> {
        self.metrics.get(name)
    }

    #[inline]
    pub fn model(&self, name: &ModelName) -> Option<&Model> {
        self.models.get(name)
    }

    #[inline]
    pub fn relationship(&self, name: &RelationshipName) -> Option<&Relationship> {
        self.relationships.get(name)
    }
}
/// [`InconsistentDefinitions::DefinitionsTooLarge`]'s three-way split of
/// [`Definitions::authored_bytes`], added up elsewhere the same way `knowledge`'s own `sum_bytes`
/// is: saturating, so no category can wrap into a small number and pass the cap it exists to fail.
#[derive(Debug, Clone, Copy, Default)]
struct DefinitionsByteBreakdown {
    /// Model and table names, column names and declared types, and relationship key columns -
    /// physical identifiers a dictionary read supplies whether or not anything is described.
    columns: usize,
    /// Model and column description text.
    descriptions: usize,
    /// Everything from the metric layer: required filters as they would render, dimension allowed
    /// values, and metric and dimension descriptions.
    metric_prose: usize,
}

impl DefinitionsByteBreakdown {
    const fn plus(self, other: Self) -> Self {
        Self {
            columns: self.columns.saturating_add(other.columns),
            descriptions: self.descriptions.saturating_add(other.descriptions),
            metric_prose: self.metric_prose.saturating_add(other.metric_prose),
        }
    }

    const fn total(&self) -> usize {
        self.columns
            .saturating_add(self.descriptions)
            .saturating_add(self.metric_prose)
    }
}

/// The bytes a physical-schema listing can expose for one model, by category.
fn model_breakdown(model: &Model) -> DefinitionsByteBreakdown {
    let columns = model.name().as_str().len().saturating_add(model.table().to_string().len());
    model
        .columns()
        .map(column_breakdown)
        .fold(DefinitionsByteBreakdown::default(), DefinitionsByteBreakdown::plus)
        .plus(DefinitionsByteBreakdown {
            columns,
            descriptions: model.description().len(),
            metric_prose: 0,
        })
}

/// The authored bytes behind one column: its name and declared type as `columns`, its description
/// as `descriptions`.
///
/// The name counted here too, unchanged from before this split existed - a model with many columns
/// still adds up, whether or not any of them carries a type or a description.
fn column_breakdown(column: &Column) -> DefinitionsByteBreakdown {
    let name = column.name().as_str().len();
    let data_type = column.data_type().map_or(0, |data_type| data_type.as_str().len());
    DefinitionsByteBreakdown {
        columns: name.saturating_add(data_type),
        descriptions: column.description().len(),
        metric_prose: 0,
    }
}

/// The authored bytes behind one relationship beyond its own name: every column of every key it
/// joins on - a `columns` identifier, like the model and column names it joins.
fn relationship_bytes(relationship: &Relationship) -> usize {
    relationship.keys().iter().fold(0, |acc, key| {
        acc.saturating_add(key.origin().as_str().len())
            .saturating_add(key.target().as_str().len())
    })
}

/// The authored bytes behind one metric beyond its own name, as `metric_prose`: every required
/// filter as it would render, every dimension it declares, and its own description.
fn metric_breakdown(metric: &Metric) -> DefinitionsByteBreakdown {
    let filters = sum_bytes(metric.required_filters().iter().map(|filter| filter.to_string().len()));
    let dimensions = metric
        .dimensions()
        .values()
        .map(dimension_breakdown)
        .fold(DefinitionsByteBreakdown::default(), DefinitionsByteBreakdown::plus);
    dimensions.plus(DefinitionsByteBreakdown {
        columns: 0,
        descriptions: 0,
        metric_prose: filters.saturating_add(metric.description().len()),
    })
}

/// The authored bytes behind one dimension beyond its own name, as `metric_prose`: every allowed
/// value, and its description.
fn dimension_breakdown(dimension: &Dimension) -> DefinitionsByteBreakdown {
    let values = dimension
        .allowed_values()
        .map_or(0, |values| sum_bytes(values.iter().map(|value| value.as_str().len())));
    DefinitionsByteBreakdown {
        columns: 0,
        descriptions: 0,
        metric_prose: values.saturating_add(dimension.description().len()),
    }
}

/// Whether the two key columns' declared types contradict the comparison the relationship declares.
///
/// A column with no declared type, or one [`LinkKind`] does not classify, says nothing, so the
/// combiner's check over the legs' real schemas decides what this cannot see. Known on both sides, the
/// pair must join under `declared`; known on one, that kind must reach it. A declaration is on a
/// one-key relationship by construction, so the one key is the whole join.
fn comparison_contradicted(declared: LinkKind, relationship: &Relationship, from: &Model, to: &Model) -> bool {
    let key = relationship.keys().first();
    let origin = from
        .column(key.origin())
        .and_then(Column::data_type)
        .and_then(|declared_type| LinkKind::of_origin(key, declared_type));
    let target = to
        .column(key.target())
        .and_then(Column::data_type)
        .and_then(LinkKind::declared);
    match (origin, target) {
        (Some(origin), Some(target)) => !LinkKind::joins(Some(declared), origin, target),
        (Some(known), None) | (None, Some(known)) => !declared.reaches(known),
        (None, None) => false,
    }
}

/// Saturating, because a count of authored bytes must not be able to wrap into a small number and
/// pass the cap it exists to fail. The same rule [`crate::knowledge`]'s own `sum_bytes` holds, kept
/// as a second copy rather than a shared one: that one is `knowledge`'s private helper, and a public
/// seam for three lines of arithmetic is a bigger change than the duplication it would remove.
fn sum_bytes(counts: impl Iterator<Item = usize>) -> usize {
    counts.fold(0, usize::saturating_add)
}

/// This file's own implementation change (`assemble_bounded`, and `assemble` now calling through
/// it) makes it `impl_only` under the causality gate's partition - it has no `#[test]` of its own,
/// so the base run simply reverts it like any other implementation file. The tests
/// that exercise the bound this function now reads live in `consistency_bound_tests` instead,
/// declared below: that file is new, calls `assemble_bounded` directly, and has no base
/// counterpart to be measured against - `devco/causality-no-base-exemptions` names them.
#[cfg(test)]
mod consistency_bound_tests;
