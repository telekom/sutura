//! What one skipped element cost the catalog, stated by the adapter that skipped it.
//!
//! A reason code names the defect and is the adapter's own; an effect is the part a reader acts on
//! first: whether a dataset is missing from the catalog, or only something inside one is.

/// What one skip cost the catalog.
///
/// A dataset is one source entity that becomes one model. [`super::SkippedElement::new`] states no
/// effect. In `sutura-catalog-datahub`, `SkipReason::effect` states one for every reason but
/// `malformed_entity`, and each site that raises that one must call `Skip::stating`. Nothing in the
/// compiler or a gate forces it: a site that forgets reports `effect: null` and is left out of
/// `effects`.
///
/// A `*_degraded` skip is raised before the code decides whether its dataset or metric is kept. If
/// the dataset or metric is left out later, that is one more skip under its own reason; these skips
/// stay `*_degraded`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipEffect {
    /// The dataset gives no model.
    DatasetLeftOut,
    /// A column, a description, a key, an owner or a link of the dataset is dropped.
    DatasetDegraded,
    /// A relationship or a metric is not served.
    OtherElementLeftOut,
    /// A dimension or the description of a metric is dropped.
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

#[cfg(test)]
mod tests;
