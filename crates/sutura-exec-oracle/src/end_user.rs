//! Each question's own session under the asker's end-user security context.
//!
//! Logged in as the declared user, carrying the asker's token, closed when the question ends.
//!
//! **No session carries two askers.** A context is attached only to a session opened for one
//! question and dropped with it, so no context outlives its question and no clear has to run for
//! the next asker to be safe. The boot connection never carries an asker's context.
//!
//! **The token is the last delegation hop's, in both of the context's fields**: the end-user token
//! and the database-access token. No data role and no attribute is sent. Oracle's guide does not say
//! whether one token may fill both fields. The session's time zone is pinned before the context is
//! attached, so no statement but the asker's own runs under it.
//!
//! ## Limits
//!
//! - **One login per question.** Each question pays a TCP connect, a TLS handshake and a password
//!   login before its statement, under the adapter's one lock.
//! - **Plaintext copies of the token are not zeroed.** sutura makes two plain `String` copies for the
//!   driver's builder. The driver also encodes the context into a plain byte vector before it
//!   obfuscates it, and decodes the obfuscated bytes into a new vector on send: on the first send
//!   after the context is set where the server supports the context hash, and on every send where it
//!   does not. Nothing zeroes any of these copies.
//! - **Closing the session is held by scope and `Drop`, not by a test.** The fake listener closes
//!   every session itself, so a session kept open would fail no test.
//! - **What the database does with the context is its own**: whether it accepts the token, and which
//!   data grants apply. Oracle's guide says data grants apply on top of ordinary privileges, so a table
//!   without `USE DATA GRANTS ONLY` can also be read with the declared user's own.

use sutura_domain::identity::Secret;
use sutura_domain::warehouse::deadline::Deadline;

use crate::datetime::pin_utc;
use crate::{DriverError, OracleError, connect_err};

/// The declared dial WITH the declared user, where each question's own session is opened.
#[derive(Clone)]
pub(crate) struct ContextSessions(oracledb::Config);

impl core::fmt::Debug for ContextSessions {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ContextSessions").finish_non_exhaustive()
    }
}

impl ContextSessions {
    /// Sessions logged in with `config`, the declared user's.
    pub(crate) const fn new(config: oracledb::Config) -> Self {
        Self(config)
    }

    /// Opens one session as the declared user, carrying `token` as its end-user security context.
    ///
    /// Dropping it closes the session.
    ///
    /// # Errors
    ///
    /// The dial's own errors, as [`crate::TokenSessions::open`] answers them, and
    /// [`OracleError::EndUserContext`] or [`OracleError::EndUserContextUnsupported`] for a context
    /// the driver did not attach. None carries the token.
    pub(crate) fn open_before(&self, token: &Secret, deadline: Option<Deadline>) -> Result<oracledb::Connection, OracleError> {
        #[expect(
            clippy::disallowed_methods,
            reason = "`attaching` asked the packet-trace refusal through `dialled`"
        )]
        let session = oracledb::connect(self.0.clone()).map_err(connect_err)?;
        pin_utc(&session, deadline)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the asker's token is the context this session carries, so it is handed to the driver \
                      here; nothing on this path logs or formats it"
        )]
        let context = of(String::from(token.expose_secret()))?;
        session.set_end_user_security_context(context).map_err(refused)?;
        Ok(session)
    }
}

/// Whether `connection` can carry an end-user security context, asked once at boot.
///
/// Through the driver's own check: a context set and cleared before any round trip, so nothing is
/// sent.
///
/// # Errors
///
/// [`OracleError::EndUserContextUnsupported`] when the server does not offer end-user security
/// contexts.
pub(crate) fn offered(connection: &oracledb::Connection) -> Result<(), OracleError> {
    connection
        .set_end_user_security_context(of(String::from("capability-probe"))?)
        .map_err(refused)?;
    connection
        .clear_end_user_security_context()
        .map_err(|cause| OracleError::EndUserContext { cause: cause.into() })
}

/// The context that carries `token` as both the end-user token and the database-access token.
fn of(token: String) -> Result<oracledb::EndUserSecurityContext, OracleError> {
    oracledb::EndUserSecurityContext::builder(token.clone())
        .end_user_identity(oracledb::EndUserIdentity::Token(token))
        .build()
        .map_err(|cause| OracleError::EndUserContext { cause: cause.into() })
}

/// The driver's refusal to attach a context, with a server that offers none as its own variant.
fn refused(cause: oracledb::Error) -> OracleError {
    let cause = DriverError::from(cause);
    if matches!(cause.kind(), oracledb::ErrorKind::UnsupportedDeepDataSecurityFeature) {
        OracleError::EndUserContextUnsupported { cause }
    } else {
        OracleError::EndUserContext { cause }
    }
}
