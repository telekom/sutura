use crate::catalog_search_cursor::RetryableFailure;

/// A provider failure and its applicable configuration, when needed.
#[derive(serde::Serialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum ProviderFailureReason {
    /// A provider could not answer.
    Unavailable,
    /// A provider ran out of time.
    DeadlineExceeded,
    /// The provider exceeded the successful page bound.
    PageLimit,
    /// A requested facet requires configuration.
    FacetNotConfigured { setting: &'static str },
    /// A catalog cannot evaluate the requested filter value.
    InvalidFilter {
        field: &'static str,
        allowed_values: Vec<String>,
    },
}

impl From<RetryableFailure> for ProviderFailureReason {
    fn from(value: RetryableFailure) -> Self {
        match value {
            RetryableFailure::Unavailable => Self::Unavailable,
            RetryableFailure::DeadlineExceeded => Self::DeadlineExceeded,
            RetryableFailure::PageLimit => Self::PageLimit,
        }
    }
}
