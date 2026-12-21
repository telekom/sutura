//! The fixture tier's credential and certificate authority: **configured, or refused by name.**
//!
//! Behind the default-off `fixtures` feature - `sutura-exec-postgres::fixture`'s own reason, one
//! size smaller: nothing a release publishes links this crate at all (see the workspace manifest's
//! member-list entry), so the feature is about keeping a `pub fn` that reads `std::env::var` out of
//! the default cargo feature set rather than about hiding a shipped artefact's credential.
//!
//! **`SUTURA_DEV_USER`/`SUTURA_DEV_PASSWORD`, not a third-tier name.** `compose.services.yaml`'s
//! `oracle` service reuses the SAME `x-fixture-credentials` anchor every compose-only service in
//! that file shares - `clickhouse` included - because this tier, unlike Postgres, is provisioned by
//! that file rather than by a nix-native script. `sutura_exec_postgres::fixture` deliberately does
//! NOT share that name, for the opposite reason: nothing in `compose.services.yaml` provisions a
//! Postgres, so a shared name there would have implied a coupling that did not exist. Here the
//! coupling is real - the compose block IS the definition - so sharing the name is the honest
//! spelling rather than a third naming scheme nobody chose.
//!
//! **A private schema user per opened cell, and a corpus CSV as tables in it.** `CellName` and
//! `FixtureCredential::provision_cell` give each open its own user, so parallel cells sharing one
//! tier cannot clobber one another's tables - `sutura_exec_postgres`'s per-open schema and
//! `sutura_exec_clickhouse`'s per-open database, in the namespace Oracle has. `OracleWarehouse::load_csv`
//! then types each column off `sutura_domain::warehouse::csv::infer` and loads the rows.

use std::time::Duration;

use sutura_domain::identity::Secret;

use crate::{DriverError, OracleError};

mod cell;
pub(crate) mod importer;
pub(crate) mod snapshot;

pub use cell::CellName;
pub use importer::Unloadable;

/// The community image's own pluggable database, which is not a secret the tier publishes.
pub(crate) const SERVICE_NAME: &str = "FREEPDB1";

/// Why the fixture tier could not be given a user or a table.
#[derive(Debug, thiserror::Error)]
pub enum FixtureError {
    /// The tier's password is written into `CREATE USER` as a quoted identifier, which cannot hold
    /// the quote that closes it.
    #[error("the tier's password holds a double quote, so it cannot be written into a quoted CREATE USER")]
    PasswordNotQuotable,
    /// The administrator's dial was refused before a statement ran.
    #[error("the tier could not be dialled as its administrator")]
    Admin(#[source] OracleError),
    /// The snapshot probe needs a fresh session under the declared shared user.
    #[error("the fixture snapshot probe requires a shared-service-user source")]
    SnapshotNeedsSharedUser,
    /// A fresh snapshot-probe connection could not be opened.
    #[error("the fixture snapshot probe could not open its connection")]
    SnapshotConnect(#[source] OracleError),
    /// A fixture statement failed: the server refused it, or the driver lost the connection or
    /// the protocol under it, or a socket call timed out. The message ends with the driver's own text, since the code is
    /// `None` for everything but a server refusal.
    #[error("the fixture statement failed for {subject} (Oracle code {:?}): {}", cause.ora_code(), detail(cause))]
    Statement {
        subject: String,
        #[source]
        cause: DriverError,
    },
    #[error("could not read the fixture {path}")]
    Read {
        path: String,
        #[source]
        cause: std::io::Error,
    },
    #[error("the fixture {path} cannot be loaded")]
    Unloadable {
        path: String,
        #[source]
        cause: Unloadable,
    },
}

/// The driver's call timeout for a fixture load: how long one blocked read or write on the tier's
/// socket may wait.
///
/// The driver applies it as the socket's read and write timeout (`set_timeout` in its transport), so
/// it bounds each blocked socket operation, not a statement or the whole load. A load has no caller
/// deadline, and its connection arrives with the ten seconds of [`crate::DIAL_DEADLINE`] still set as
/// its call timeout, a bound that constant documents as the connect's. A server that stays silent
/// longer than that on one read fails the load with `CallTimeoutExceeded`, which has no Oracle
/// code. `set_call_timeout(None)` would wait forever, which a stalled tier must not be allowed to do
/// to a CI job, so the load gets its own deliberate bound.
pub(crate) const LOAD_CALL_TIMEOUT: Duration = Duration::from_secs(120);

const _: () = assert!(LOAD_CALL_TIMEOUT.as_secs() > crate::DIAL_DEADLINE.as_secs());

/// Sets [`LOAD_CALL_TIMEOUT`] on `connection`, naming `subject` if the driver refuses it.
pub(crate) fn bound_load(connection: &oracledb::Connection, subject: &str) -> Result<(), FixtureError> {
    connection
        .set_call_timeout(Some(LOAD_CALL_TIMEOUT))
        .map_err(|cause| FixtureError::Statement {
            subject: format!("bounding the call timeout for {subject}"),
            cause: DriverError::from(cause),
        })
}

/// The driver's text and, after each `: `, the text of every nested cause - the io error a
/// `stream operation failed` wraps, say - which `DriverError`'s `Display` leaves to `source()`
/// and a one-line message therefore loses.
fn detail(driver: &DriverError) -> String {
    let mut text = driver.driver().to_string();
    let mut nested = std::error::Error::source(driver.driver());
    while let Some(cause) = nested {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        nested = cause.source();
    }
    text
}

/// Why there is no fixture credential to connect with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UnconfiguredFixture {
    /// The variable is not in the environment at all.
    #[error(
        "{0} is unset, so this worktree has no Oracle fixture credential. Bring the tier up with \
         `just dev-up-oracle`, which starts `compose.services.yaml`'s `oracle` profile under the \
         fixture credential every compose-only service in that file shares."
    )]
    Unset(&'static str),
    /// The variable is set to nothing - a shell script exporting `""` is the ordinary way to reach
    /// this, and read as a credential it is a login attempt as the empty user.
    #[error("{0} is set to an empty value, which is not a credential.")]
    Blank(&'static str),
    /// The variable names a file this process cannot read.
    #[error("{0} names a file that cannot be read: {1}")]
    Unreadable(&'static str, std::io::ErrorKind),
}

/// The variable naming the PEM file of the tier's own certificate authority.
const TIER_CA: &str = "SUTURA_ORACLE_TIER_CA";

/// The fixture tier's credential.
///
/// No `Display`, no `PartialEq`, no public field: the password is a
/// [`sutura_domain::identity::Secret`], which has neither, and the two names leave this crate only
/// as arguments to `crate::OracleWarehouse::local_config`.
#[derive(Debug)]
pub struct FixtureCredential {
    user: String,
    password: Secret,
    channel: FixtureChannel,
}

#[derive(Debug, Clone)]
enum FixtureChannel {
    Verified(String),
    NativeEncryption,
}

fn present(lookup: &impl Fn(&'static str) -> Option<String>, name: &'static str) -> Result<String, UnconfiguredFixture> {
    match lookup(name) {
        None => Err(UnconfiguredFixture::Unset(name)),
        Some(value) if value.trim().is_empty() => Err(UnconfiguredFixture::Blank(name)),
        Some(value) => Ok(value),
    }
}

impl FixtureCredential {
    /// This process's credential, as `compose.services.yaml`'s anchors export it, and the tier's
    /// certificate authority read from the file `SUTURA_ORACLE_TIER_CA` names.
    pub fn from_env() -> Result<Self, UnconfiguredFixture> {
        Self::read(|name| std::env::var(name).ok())
    }

    /// The native-encryption venue's administrator credential. Unlike [`Self::from_env`], this
    /// deliberately selects AES/SHA-2 native encryption and reads no TLS certificate authority.
    pub fn native_from_env() -> Result<Self, UnconfiguredFixture> {
        let lookup = |name| std::env::var(name).ok();
        Ok(Self {
            user: present(&lookup, "SUTURA_DEV_USER")?,
            password: Secret::new(present(&lookup, "SUTURA_DEV_PASSWORD")?),
            channel: FixtureChannel::NativeEncryption,
        })
    }

    /// [`Self::parse`] with the certificate authority read from the file `lookup` names for it.
    pub(crate) fn read(lookup: impl Fn(&'static str) -> Option<String>) -> Result<Self, UnconfiguredFixture> {
        let anchors = lookup(TIER_CA)
            .map(|path| std::fs::read_to_string(path).map_err(|cause| UnconfiguredFixture::Unreadable(TIER_CA, cause.kind())))
            .transpose()?;
        Self::parse(|name| if name == TIER_CA { anchors.clone() } else { lookup(name) })
    }

    /// The parse, over a LOOKUP rather than over the process environment - `std::env::set_var` is
    /// `unsafe` in Rust 2024 and this crate's root forbids `unsafe_code`, so a test exercising
    /// the real environment could not be written at all.
    pub(crate) fn parse(lookup: impl Fn(&'static str) -> Option<String>) -> Result<Self, UnconfiguredFixture> {
        Ok(Self {
            user: present(&lookup, "SUTURA_DEV_USER")?,
            password: Secret::new(present(&lookup, "SUTURA_DEV_PASSWORD")?),
            channel: FixtureChannel::Verified(present(&lookup, TIER_CA)?),
        })
    }

    /// Creates `cell`'s user on the tier at `host:port`, as the tier's administrator, replacing a
    /// stale one of the same name, and returns the credential that logs in as it.
    ///
    /// The returned credential carries the tier's channel and fixture password unchanged; only
    /// the user differs.
    pub fn provision_cell(&self, host: &str, port: u16, cell: &CellName) -> Result<Self, FixtureError> {
        cell::provision(self, host, port, cell)
    }

    /// The application schema user - `compose.services.yaml`'s `APP_USER`.
    #[inline]
    pub(crate) fn user(&self) -> &str {
        &self.user
    }

    /// The password, still wrapped. Exposed at exactly one call site - the connection config.
    #[inline]
    pub(crate) const fn password(&self) -> &Secret {
        &self.password
    }

    /// The transport selected when the fixture credential was built.
    #[inline]
    pub(crate) fn channel(&self) -> crate::Channel<'_> {
        match &self.channel {
            FixtureChannel::Verified(anchors_pem) => crate::Channel::Verified { anchors_pem },
            FixtureChannel::NativeEncryption => crate::Channel::NativeEncryption,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FixtureCredential, FixtureError, UnconfiguredFixture};
    use crate::DriverError;

    /// **A statement that failed below the server names why.** A reset connection reaches
    /// `FixtureError::Statement` as a driver error with no Oracle code; the message must carry
    /// the driver's text and the io cause under it, or a tier failure reads as an unexplained `None`.
    #[test]
    fn a_statement_lost_below_the_server_names_its_cause() {
        let reset = std::io::Error::new(std::io::ErrorKind::ConnectionReset, "connection reset by peer");
        let refused = FixtureError::Statement {
            subject: String::from("loading text_prefilter"),
            cause: DriverError::from(oracledb::Error::from(reset)),
        };
        let shown = refused.to_string();
        let prefix = "the fixture statement failed for loading text_prefilter (Oracle code None): ";
        let suffix = ": connection reset by peer";
        assert!(shown.starts_with(prefix) && shown.ends_with(suffix), "{shown}");
        assert!(
            shown.len() > prefix.len() + suffix.len(),
            "the driver's own text is missing: {shown}"
        );
    }

    #[test]
    fn an_absent_variable_is_refused_and_named() {
        let refusal = FixtureCredential::parse(|name| (name != "SUTURA_DEV_PASSWORD").then(|| String::from("x")));
        assert_eq!(refusal.err(), Some(UnconfiguredFixture::Unset("SUTURA_DEV_PASSWORD")));
    }

    #[test]
    fn a_blank_variable_is_refused_and_named() {
        let refusal = FixtureCredential::parse(|name| Some(String::from(if name == "SUTURA_DEV_USER" { "   " } else { "x" })));
        assert_eq!(refusal.err(), Some(UnconfiguredFixture::Blank("SUTURA_DEV_USER")));
    }

    #[test]
    fn an_unreadable_tier_authority_file_is_refused_and_named() {
        let missing = concat!(env!("CARGO_MANIFEST_DIR"), "/no-such-tier-authority.pem");
        let refusal =
            FixtureCredential::read(|name| Some(String::from(if name == "SUTURA_ORACLE_TIER_CA" { missing } else { "x" })));
        assert_eq!(
            refusal.err(),
            Some(UnconfiguredFixture::Unreadable(
                "SUTURA_ORACLE_TIER_CA",
                std::io::ErrorKind::NotFound
            ))
        );
    }

    #[test]
    fn both_present_parses() {
        let credential = FixtureCredential::parse(|name| Some(String::from(name))).expect("both present values parse");
        assert_eq!(credential.user(), "SUTURA_DEV_USER");
    }

    #[test]
    fn debug_does_not_leak_the_password() {
        let credential = FixtureCredential::parse(|name| {
            Some(String::from(if name == "SUTURA_DEV_PASSWORD" {
                "hunter2-do-not-log-me"
            } else {
                "sutura"
            }))
        })
        .expect("both present values parse");
        let rendered = format!("{credential:?}");
        assert!(!rendered.contains("hunter2"), "Debug leaked the password: {rendered}");
    }
}
