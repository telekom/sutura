//! Where each question's own session is opened, and which session a question runs on.

use sutura_domain::identity::{Presented, Secret};

use sutura_domain::warehouse::deadline::Deadline;

use crate::datetime::{dialled, pin_utc};
use crate::{Dial, OracleError, connect_err, end_user};

/// Where each question's own session is opened with the asker's token, at an impersonating source.
///
/// The declared dial with no user or password, the token as the session's login; or, for
/// [`crate::OracleWarehouse::attaching`], the declared dial and user, the token as the session's end-user
/// security context.
///
/// The driver refuses a token over anything but TLS, so a [`crate::Channel::Plaintext`] dial opens no
/// session; the settings parse refuses that declaration before a dial exists.
#[derive(Clone)]
pub struct TokenSessions(Carried);

/// How a [`TokenSessions`] session carries the asker's token.
#[derive(Clone)]
enum Carried {
    /// As its login.
    Login(oracledb::Config),
    /// As its end-user security context.
    EndUserContext(end_user::ContextSessions),
}

impl core::fmt::Debug for TokenSessions {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TokenSessions").finish_non_exhaustive()
    }
}

impl TokenSessions {
    /// Sessions that log in with the asker's token, over `config`.
    pub(crate) const fn logging_in(config: oracledb::Config) -> Self {
        Self(Carried::Login(config))
    }

    /// Sessions logged in as the declared user, each carrying the asker's token as its end-user
    /// security context.
    pub(crate) const fn attaching(sessions: end_user::ContextSessions) -> Self {
        Self(Carried::EndUserContext(sessions))
    }

    /// The driver's configuration for `dial`: its address, its channel and anchors, the dial bound, and a refused redirect.
    ///
    /// # Errors
    ///
    /// [`OracleError::PacketTraceOn`] while the driver's packet trace is switched on,
    /// [`OracleError::TrustAnchors`] for anchors that are not usable certificates, and
    /// [`OracleError::Connect`] for an address the driver cannot parse.
    pub fn new(dial: Dial<'_>) -> Result<Self, OracleError> {
        dialled(dial).map(|config| Self(Carried::Login(config)))
    }

    /// Opens one session that carries `token`. Dropping it closes the session.
    ///
    /// # Errors
    ///
    /// [`OracleError::RedirectRefused`] for a listener that redirects, [`OracleError::Connect`] for
    /// every other refused dial or login, [`OracleError::EndUserContext`] for a context the driver
    /// did not attach, and [`OracleError::EndUserContextUnsupported`] for a database that offers
    /// none. None carries the token.
    pub fn open(&self, token: &Secret) -> Result<oracledb::Connection, OracleError> {
        self.open_before(token, None)
    }

    pub(crate) fn open_before(&self, token: &Secret, deadline: Option<Deadline>) -> Result<oracledb::Connection, OracleError> {
        let config = match self.0 {
            Carried::Login(ref config) => config,
            Carried::EndUserContext(ref sessions) => return sessions.open_before(token, deadline),
        };
        #[expect(
            clippy::disallowed_methods,
            reason = "the asker's token is what this session authenticates with, so it is handed to the \
                      driver once, here; nothing on this path logs or formats it"
        )]
        let token = token.expose_secret();
        #[expect(clippy::disallowed_methods, reason = "`TokenSessions::new` asked the packet-trace refusal")]
        let session = oracledb::connect(config.clone().set_token(token));
        let session = session.map_err(connect_err)?;
        pin_utc(&session, deadline)?;
        Ok(session)
    }
}

/// Which session a question runs on.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Session<'leg> {
    /// The boot connection, under the declared user.
    Boot,
    /// A session of its own, opened with the asker's token.
    Caller {
        sessions: &'leg TokenSessions,
        token: &'leg Secret,
    },
}

/// Which session `presented` is answered on: the boot connection for a shared leg, or a session
/// of its own for the asker's own token - and only where the source opens one.
///
/// Whether the leg agrees with the source's declared posture is the next question, and
/// [`Presented::agrees_with`]'s: a shared leg at an impersonating source passes here and is refused
/// there.
pub(crate) fn session_for<'leg>(
    at: &sutura_domain::model::SourceName,
    per_caller: Option<&'leg TokenSessions>,
    presented: &'leg Presented,
) -> Result<Session<'leg>, OracleError> {
    match (presented, per_caller) {
        (&Presented::SharedServiceUser { .. }, _) => Ok(Session::Boot),
        (Presented::SubjectToken { material }, Some(sessions)) => Ok(Session::Caller {
            sessions,
            token: material,
        }),
        _ => Err(OracleError::Undeliverable {
            at: String::from(at.as_str()),
            presented: presented.as_str(),
        }),
    }
}
