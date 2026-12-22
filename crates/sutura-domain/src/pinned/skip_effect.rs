//! What one skipped element cost the catalog, stated by the adapter that skipped it.
//!
//! A reason code names the defect and is the adapter's own; an effect is the part a reader acts on
//! first: whether a dataset is missing from the catalog, or only something inside one is.

/// What one skip cost the catalog.
///
/// A dataset is one source entity that becomes one model. The effect is a property of the skip, not
/// of the reason code: the adapter decides it where it skips, so a skip cannot be reported without
/// one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipEffect {
    /// The dataset gives no model.
    DatasetLeftOut,
    /// The dataset gives its model; a column, a description, a key or a link of it is not served.
    DatasetDegraded,
    /// A relationship or a metric is not served.
    OtherElementLeftOut,
    /// A metric is served without one of its dimensions or its description.
    OtherElementDegraded,
}

impl SkipEffect {
    /// The stable name a status surface keys by; equal to the name `serde` writes.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::DatasetLeftOut => "dataset_left_out",
            Self::DatasetDegraded => "dataset_degraded",
            Self::OtherElementLeftOut => "other_element_left_out",
            Self::OtherElementDegraded => "other_element_degraded",
        }
    }
}
