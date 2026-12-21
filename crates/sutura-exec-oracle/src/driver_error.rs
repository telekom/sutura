//! The driver's errors, as this adapter's.

use crate::OracleError;

/// The driver's typed error, wrapped for this adapter's classification methods.
///
/// The driver implements [`std::error::Error`]; this wrapper currently exposes no nested source.
#[derive(Debug)]
pub struct DriverError(oracledb::Error);

impl From<oracledb::Error> for DriverError {
    fn from(cause: oracledb::Error) -> Self {
        Self(cause)
    }
}

impl core::fmt::Display for DriverError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.0, f)
    }
}

impl std::error::Error for DriverError {}

impl DriverError {
    /// Whether the server refused with Oracle error number `code` (`1476` for `ORA-01476`, say).
    ///
    /// The driver's `DbError` carries the number the server sent as its own field, so this is a
    /// typed comparison rather than a substring match on the message. Limit: it is the TOP error
    /// of a stack - an `ORA-01476` the server nests under another code no longer matches, where
    /// the old substring match did. Not measured against a server.
    /// The driver's own error.
    #[cfg(feature = "fixtures")]
    pub(crate) const fn driver(&self) -> &oracledb::Error {
        &self.0
    }

    /// The driver's kind of this error.
    pub(crate) fn kind(&self) -> &oracledb::ErrorKind {
        self.0.kind()
    }

    pub(crate) fn has_ora_code(&self, code: usize) -> bool {
        self.ora_code() == Some(code)
    }

    /// The Oracle error number the server refused with, where it refused - the TOP error of a
    /// stack, as [`Self::has_ora_code`] reads it.
    pub(crate) fn ora_code(&self) -> Option<usize> {
        match *self.0.kind() {
            oracledb::ErrorKind::DbError(ref db_error) => Some(db_error.code()),
            _ => None,
        }
    }

    /// Whether this is the driver's own `CallTimeoutExceeded` - a socket read or write idle timeout firing,
    /// which the module header's caveat distinguishes from a total budget.
    pub(crate) fn is_call_timeout(&self) -> bool {
        matches!(self.0.kind(), oracledb::ErrorKind::CallTimeoutExceeded)
    }
}

/// The error from opening the connection, with a refused redirect as its own variant.
pub(crate) fn connect_err(cause: oracledb::Error) -> OracleError {
    let cause = DriverError::from(cause);
    if matches!(cause.kind(), oracledb::ErrorKind::RedirectNotAllowed) {
        OracleError::RedirectRefused { cause }
    } else {
        OracleError::Connect { cause }
    }
}

/// The error from the RUN of a statement, with the one server refusal this adapter refuses to
/// re-render as a generic `Execute`: `ORA-01476: divisor is equal to zero`, the same split the
/// Postgres adapter's `DivisionByZero` draws for `22012`.
///
/// The generated ratio divides a `BINARY_DOUBLE`, whose documented IEEE behaviour is infinity or
/// NaN for a zero denominator rather than this error, so `zero_denominator: fails` is held by the
/// domain reader refusing the non-finite value (`UnreadableCell::NotFinite`), not by this mapping.
///
/// **Not measured against a live Oracle** - the module header's own limit; `1476` is Oracle's
/// documented error number for this condition, and the infinity/NaN behaviour is documented, not
/// observed.
pub(crate) fn execute_err_mapped(cause: oracledb::Error) -> OracleError {
    if let oracledb::ErrorKind::UnsupportedDbType(db_type) = *cause.kind() {
        return OracleError::UnsupportedType {
            column: String::from("<not named by the driver>"),
            oracle_type: db_type.name(),
        };
    }
    let cause = DriverError::from(cause);
    if cause.has_ora_code(1476) {
        OracleError::DivisionByZero { cause }
    } else {
        OracleError::Execute { cause }
    }
}
