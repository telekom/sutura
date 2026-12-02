//! What [`DataHubCatalog::assemble`](crate::DataHubCatalog) dropped while keeping the rest of a
//! bundle, in non-strict mode.
//!
//! The typed reason, the one dropped element it names, and the report that counts and logs them
//! (`github.com/telekom/sutura#2138` part b).

use std::collections::{BTreeMap, BTreeSet};

use sutura_domain::model::{ColumnName, DimensionName, ModelName, SourceName};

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
    #[error("platform {platform} has no declared source")]
    UnmappedPlatform { platform: String },
    #[error("table path is not usable")]
    InvalidTablePath,
    #[error("model name is not a usable identifier")]
    InvalidModelName,
    #[error("duplicate model name {model}")]
    DuplicateModel { model: ModelName },
    /// `column` is the RAW offending string, never [`ColumnName`] - the whole point of this variant
    /// is that it did not parse as one. [`Self::InvalidColumnDescription`] carries the typed name
    /// precisely because there the column itself parsed fine and only its description did not.
    #[error("column {column} is not a usable identifier")]
    InvalidColumn { column: String },
    #[error("column {column}'s description is not usable")]
    InvalidColumnDescription { column: ColumnName },
    #[error("description is not usable")]
    InvalidDescription,
    #[error("primary key is not usable")]
    InvalidPrimaryKey,
    #[error("relationship is not usable")]
    InvalidRelationship,
    #[error("metric is not usable")]
    InvalidMetric,
    #[error("dimension {dimension} is not usable")]
    InvalidDimension { dimension: DimensionName },
    #[error("metric description is not usable")]
    InvalidMetricDescription,
}

impl SkipReason {
    /// A stable short name for counting and filtering, kept apart from the human sentence
    /// [`core::fmt::Display`] renders - the `code` a status route or a metric label would key by.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoFields => "no_fields",
            Self::UnmappedPlatform { .. } => "unmapped_platform",
            Self::InvalidTablePath => "invalid_table_path",
            Self::InvalidModelName => "invalid_model_name",
            Self::DuplicateModel { .. } => "duplicate_model",
            Self::InvalidColumn { .. } => "invalid_column",
            Self::InvalidColumnDescription { .. } => "invalid_column_description",
            Self::InvalidDescription => "invalid_description",
            Self::InvalidPrimaryKey => "invalid_primary_key",
            Self::InvalidRelationship => "invalid_relationship",
            Self::InvalidMetric => "invalid_metric",
            Self::InvalidDimension { .. } => "invalid_dimension",
            Self::InvalidMetricDescription => "invalid_metric_description",
        }
    }
}

/// One dropped element, in non-strict mode: a subject plus why it did not load.
///
/// `subject` is [`model_name`](crate::model_name)'s answer for a dataset-level skip, or that name
/// plus a `.` and the element path for a finer-grained one (e.g. `bigquery__t.column_name`) - **a
/// derived stable identifier, NOT `DataHub`'s own urn string.**
/// [`DatasetAspect`](crate::document::DatasetAspect) now carries the literal wire urn (its own
/// [`DatasetUrn`](crate::document::DatasetUrn), threaded through by `crate::http`'s
/// `harvest_dataset`, or recomputed by [`DatasetUrn::derive`](crate::document::DatasetUrn::derive)
/// where no real read supplied one) - but `subject` itself is not yet that type: this field still
/// carries [`model_name`](crate::model_name)'s derived identifier, because it is pure and always
/// computable, even over a mangled name
/// [`ModelName::parse`](sutura_domain::model::ModelName::parse) would itself refuse, so it names
/// the same dataset a caller would ask sutura about rather than the string `DataHub` serves - and
/// because a dataset skipped early enough (an unmapped platform, an unreadable table path) may
/// never have reached a point where a urn was available to carry. Stated here as the limitation
/// this choice still carries, per `AGENTS.md`'s "state the limit next to the claim".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skip {
    subject: String,
    reason: SkipReason,
}

impl Skip {
    pub(crate) const fn new(subject: String, reason: SkipReason) -> Self {
        Self { subject, reason }
    }

    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    #[must_use]
    pub const fn reason(&self) -> &SkipReason {
        &self.reason
    }
}

impl core::fmt::Display for Skip {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}: {}", self.subject, self.reason)
    }
}

/// How many skips a startup or refresh log line names before it falls back to a count.
///
/// A constant, not a config knob nobody asked for: `github.com/telekom/sutura#2138` asks for a
/// "bounded offender list", not a configurable one.
pub const DEFAULT_OFFENDER_LIMIT: usize = 20;

/// Every element [`DataHubCatalog::assemble`](crate::DataHubCatalog) dropped while keeping the
/// rest of the bundle, in non-strict mode.
///
/// Read back after `SemanticCatalog::load` via
/// [`DataHubCatalog::last_report`](crate::DataHubCatalog::last_report) - a status route or an MCP
/// `describe_catalog` surface is a reader of this, not a second bookkeeping path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadReport {
    skips: Vec<Skip>,
}

impl LoadReport {
    /// Wraps the skips an [`crate::DataHubCatalog::assemble`] run collected.
    pub(crate) const fn new(skips: Vec<Skip>) -> Self {
        Self { skips }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.skips.is_empty()
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.skips.len()
    }

    #[must_use]
    pub fn skips(&self) -> &[Skip] {
        &self.skips
    }

    /// How many skips carried each [`SkipReason::code`].
    #[must_use]
    pub fn counts(&self) -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for skip in &self.skips {
            *counts.entry(skip.reason.code()).or_insert(0) += 1;
        }
        counts
    }

    /// The first `limit` skips, for a bounded offender list.
    #[must_use]
    pub fn offenders(&self, limit: usize) -> &[Skip] {
        let end = limit.min(self.skips.len());
        self.skips.get(..end).unwrap_or(&[])
    }

    /// Logs a fresh load: one summary line naming the catalog, the total, the per-reason counts
    /// and a bounded offender list. Quiet when nothing was skipped.
    pub(crate) fn log_startup(&self, catalog: &SourceName) {
        if self.skips.is_empty() {
            return;
        }
        let offenders: Vec<String> = self
            .offenders(DEFAULT_OFFENDER_LIMIT)
            .iter()
            .map(ToString::to_string)
            .collect();
        tracing::warn!(
            catalog = %catalog,
            skipped = self.len(),
            counts = ?self.counts(),
            offenders = ?offenders,
            "DataHub catalog loaded with skipped elements"
        );
    }

    /// Logs a refresh, naming only what is NEW relative to `previous` - a refresh that skips
    /// nothing beyond what the last load already reported stays quiet.
    pub(crate) fn log_refresh(&self, catalog: &SourceName, previous: &Self) {
        let previous_subjects: BTreeSet<&str> = previous.skips.iter().map(|skip| skip.subject.as_str()).collect();
        let new: Vec<&Skip> = self
            .skips
            .iter()
            .filter(|skip| !previous_subjects.contains(skip.subject.as_str()))
            .collect();
        if new.is_empty() {
            return;
        }
        let offenders: Vec<String> = new.iter().take(DEFAULT_OFFENDER_LIMIT).map(ToString::to_string).collect();
        tracing::warn!(
            catalog = %catalog,
            newly_skipped = new.len(),
            total_skipped = self.len(),
            offenders = ?offenders,
            "DataHub catalog refresh skipped new elements"
        );
    }
}
