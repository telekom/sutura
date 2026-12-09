//! What a catalog says a model is derived from, and which other models hold the same data.
//!
//! **Descriptive only.** A lineage edge is not a join: it carries no key, no cardinality and no
//! [`JoinType`](crate::model::JoinType), so nothing here licenses a query. That is why it lives
//! beside [`Relationship`](super::Relationship) rather than inside it. An edge names a model by
//! the same derivation a loaded model is named by, so an upstream outside the loaded scope still
//! reads as a name - it is never dropped for being unloaded. Whether a caller may be told that name
//! is [`ScopedView::may_name`](crate::pinned::view::ScopedView::may_name)'s question, not this
//! module's.

use super::DataHubPlatform;
use crate::model::{MetadataColumnName, ModelName};
use crate::pinned::view::ScopedView;

/// How an upstream model's data reaches this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineageKind {
    /// A verbatim copy.
    Copy,
    /// A view over the upstream.
    View,
    /// Derived through a transformation.
    Transformed,
}

impl LineageKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::View => "view",
            Self::Transformed => "transformed",
        }
    }
}

/// A model this one is derived from, and how.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct UpstreamModel {
    model: ModelName,
    kind: LineageKind,
}

impl UpstreamModel {
    #[must_use]
    pub const fn new(model: ModelName, kind: LineageKind) -> Self {
        Self { model, kind }
    }

    #[must_use]
    pub const fn model(&self) -> &ModelName {
        &self.model
    }

    #[must_use]
    pub const fn kind(&self) -> LineageKind {
        self.kind
    }
}

/// A field of a model, named by its retained path rather than as a queryable column.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LineageField {
    model: ModelName,
    column: MetadataColumnName,
}

impl LineageField {
    #[must_use]
    pub const fn new(model: ModelName, column: MetadataColumnName) -> Self {
        Self { model, column }
    }

    #[must_use]
    pub const fn model(&self) -> &ModelName {
        &self.model
    }

    #[must_use]
    pub const fn column(&self) -> &MetadataColumnName {
        &self.column
    }
}

/// A source's confidence in a column-level edge: a finite number from zero to one.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, serde::Serialize)]
#[serde(transparent)]
pub struct Confidence(f64);

/// Why a written confidence is not one.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
#[error("{written} is not a confidence: it must be a finite number from 0 to 1")]
pub struct InvalidConfidence {
    written: f64,
}

impl Confidence {
    /// A finite number in `0.0..=1.0`.
    pub fn parse(written: f64) -> Result<Self, InvalidConfidence> {
        if (0.0..=1.0).contains(&written) {
            Ok(Self(written))
        } else {
            Err(InvalidConfidence { written })
        }
    }

    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

// `parse` admits no NaN, so equality is reflexive.
impl Eq for Confidence {}

/// Which upstream fields feed which fields of this model.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ColumnLineage {
    downstreams: Vec<MetadataColumnName>,
    upstreams: Vec<LineageField>,
    #[serde(skip_serializing_if = "Option::is_none")]
    confidence: Option<Confidence>,
}

impl ColumnLineage {
    #[must_use]
    pub const fn new(downstreams: Vec<MetadataColumnName>, upstreams: Vec<LineageField>, confidence: Option<Confidence>) -> Self {
        Self {
            downstreams,
            upstreams,
            confidence,
        }
    }

    #[must_use]
    pub fn downstreams(&self) -> &[MetadataColumnName] {
        &self.downstreams
    }

    #[must_use]
    pub fn upstreams(&self) -> &[LineageField] {
        &self.upstreams
    }

    #[must_use]
    pub const fn confidence(&self) -> Option<Confidence> {
        self.confidence
    }

    /// This edge, unless one of its upstream fields sits on a model `view` may not name: a
    /// derivation shown without a source it has would read as a constant.
    fn visible_in(&self, view: &ScopedView<'_>) -> Option<Self> {
        self.upstreams
            .iter()
            .all(|field| view.may_name(field.model()))
            .then(|| self.clone())
    }
}

/// What a model is derived from, at the model grain and at the column grain.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Lineage {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    upstreams: Vec<UpstreamModel>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    columns: Vec<ColumnLineage>,
}

impl Lineage {
    #[must_use]
    pub const fn new(upstreams: Vec<UpstreamModel>, columns: Vec<ColumnLineage>) -> Self {
        Self { upstreams, columns }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.upstreams.is_empty() && self.columns.is_empty()
    }

    #[must_use]
    pub fn upstreams(&self) -> &[UpstreamModel] {
        &self.upstreams
    }

    #[must_use]
    pub fn columns(&self) -> &[ColumnLineage] {
        &self.columns
    }

    /// What `view`'s caller may be told: an upstream model it may not name is left out, and so is
    /// a column edge reading from one. Nothing says that anything was left out.
    #[must_use]
    pub fn visible_in(&self, view: &ScopedView<'_>) -> Self {
        Self {
            upstreams: self
                .upstreams
                .iter()
                .filter(|upstream| view.may_name(upstream.model()))
                .cloned()
                .collect(),
            columns: self.columns.iter().filter_map(|column| column.visible_in(view)).collect(),
        }
    }
}

/// Another model holding the same data on another platform.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Sibling {
    model: ModelName,
    platform: DataHubPlatform,
}

impl Sibling {
    #[must_use]
    pub const fn new(model: ModelName, platform: DataHubPlatform) -> Self {
        Self { model, platform }
    }

    #[must_use]
    pub const fn model(&self) -> &ModelName {
        &self.model
    }

    #[must_use]
    pub const fn platform(&self) -> &DataHubPlatform {
        &self.platform
    }
}

/// The models holding the same data as this one, and whether this one is the primary of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Siblings {
    primary: bool,
    members: Vec<Sibling>,
}

impl Siblings {
    #[must_use]
    pub const fn new(primary: bool, members: Vec<Sibling>) -> Self {
        Self { primary, members }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    #[must_use]
    pub const fn is_primary(&self) -> bool {
        self.primary
    }

    #[must_use]
    pub fn members(&self) -> &[Sibling] {
        &self.members
    }

    /// What `view`'s caller may be told: a sibling it may not name is left out.
    #[must_use]
    pub fn visible_in(&self, view: &ScopedView<'_>) -> Self {
        Self {
            primary: self.primary,
            members: self
                .members
                .iter()
                .filter(|sibling| view.may_name(sibling.model()))
                .cloned()
                .collect(),
        }
    }
}
