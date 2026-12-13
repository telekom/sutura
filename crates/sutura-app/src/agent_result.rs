//! Stable, cause-free failures for agent-facing operations.

use crate::surface::SurfaceFailure;

/// A failed operation. Refusals remain successful domain outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentFailure {
    /// No execution slot became available.
    AtCapacity,
    /// The caller stopped waiting while work may still be running.
    Timeout,
    /// The data system did not answer.
    Unavailable,
    /// The identity provider did not answer.
    IdentityUnavailable,
    /// The caller must link an account.
    IdentityNotLinked,
    /// The deployment could not complete the operation.
    Internal,
}

/// The outcome of a certified query.
///
/// ```
/// use sutura_app::agent_result::{CertifiedResult, RawResult};
/// fn render(_: CertifiedResult) {}
/// fn touch(_: RawResult) {}
/// fn pass(value: CertifiedResult) { render(value); }
/// ```
///
/// ```compile_fail
/// use sutura_app::agent_result::{CertifiedResult, RawResult};
/// fn render(_: CertifiedResult) {}
/// fn touch(_: RawResult) {}
/// fn pass(value: RawResult) { render(value); }
/// ```
pub enum CertifiedResult {
    /// A domain answer or refusal.
    Produced(sutura_domain::query::ToolOutcome),
    /// The operation failed without a domain outcome.
    Failed(ExecutionFailure),
}

/// The outcome of a raw statement.
pub enum RawResult {
    /// A domain answer or refusal.
    Produced(sutura_domain::raw::RawOutcome),
    /// The operation failed without a domain outcome.
    Failed(ExecutionFailure),
}

/// A failure returned by the execution port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionFailure {
    /// The data system did not answer.
    Unavailable,
    /// The identity provider did not answer.
    IdentityUnavailable,
    /// The caller must link an account.
    IdentityNotLinked,
    /// The deployment could not complete the operation.
    Internal,
}

/// What an agent can safely do next.
#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RetryGuidance {
    /// Wait before trying again.
    Later,
    /// A duplicate may still be running; narrow the request instead.
    NarrowRequest,
    /// Link the account before retrying.
    AfterLinking,
    /// No retry advice is available.
    Unspecified,
}

impl RetryGuidance {
    /// Stable wire spelling.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Later => "later",
            Self::NarrowRequest => "narrow_request",
            Self::AfterLinking => "after_linking",
            Self::Unspecified => "unspecified",
        }
    }
}

impl AgentFailure {
    /// Stable machine-readable code shared by transports.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::AtCapacity => "at_capacity",
            Self::Timeout => "timeout",
            Self::Unavailable => "unavailable",
            Self::IdentityUnavailable => "identity_unavailable",
            Self::IdentityNotLinked => "identity_not_linked",
            Self::Internal => "internal",
        }
    }

    /// Retry guidance without a guessed duration.
    #[must_use]
    pub const fn retry(self) -> RetryGuidance {
        match self {
            Self::AtCapacity | Self::IdentityUnavailable => RetryGuidance::Later,
            Self::Timeout => RetryGuidance::NarrowRequest,
            Self::IdentityNotLinked => RetryGuidance::AfterLinking,
            Self::Unavailable | Self::Internal => RetryGuidance::Unspecified,
        }
    }
}

impl From<&SurfaceFailure> for ExecutionFailure {
    fn from(failure: &SurfaceFailure) -> Self {
        match failure {
            SurfaceFailure::Compile { .. } | SurfaceFailure::Miswired { .. } => Self::Internal,
            SurfaceFailure::Warehouse { .. } => Self::Unavailable,
            SurfaceFailure::Broker { .. } => Self::IdentityUnavailable,
            SurfaceFailure::NotLinked { .. } => Self::IdentityNotLinked,
        }
    }
}

impl From<ExecutionFailure> for AgentFailure {
    fn from(failure: ExecutionFailure) -> Self {
        match failure {
            ExecutionFailure::Unavailable => Self::Unavailable,
            ExecutionFailure::IdentityUnavailable => Self::IdentityUnavailable,
            ExecutionFailure::IdentityNotLinked => Self::IdentityNotLinked,
            ExecutionFailure::Internal => Self::Internal,
        }
    }
}

impl From<&SurfaceFailure> for AgentFailure {
    fn from(failure: &SurfaceFailure) -> Self {
        ExecutionFailure::from(failure).into()
    }
}
