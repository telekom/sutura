//! What a failed call means to the caller, read off [`OracleError`] alone so no connection is
//! needed to ask.

use crate::OracleError;

/// A local [`OracleError::DeadlineSpent`], or a driver `CallTimeoutExceeded` re-rendered as
/// [`OracleError::Execute`].
///
/// Limit: a [`OracleError::Connect`] is not read. Its timeout is the dial bound, which can fire
/// with caller time left, so the error alone cannot say the caller's deadline was spent.
pub(crate) fn deadline_exceeded(error: &OracleError) -> bool {
    matches!(*error, OracleError::DeadlineSpent)
        || matches!(*error, OracleError::Execute { ref cause } if cause.is_call_timeout())
}

/// `ORA-01031` (insufficient privileges) or `ORA-01456` (a write in a read-only transaction) from
/// the server. [`OracleError::RawNotQuery`] is not one: this adapter refuses that text before any
/// statement reaches the server.
pub(crate) fn source_refused(error: &OracleError) -> bool {
    matches!(*error, OracleError::Execute { ref cause } if cause.has_ora_code(1031) || cause.has_ora_code(1456))
}

#[cfg(test)]
mod tests;
