//! The real [`DelegationExchange`] over the shared outbound client, one request per [`Grant`].
//!
//! What is checked on the answer, and what is not:
//!
//! - `issued_token_type` is the access token this asked for (an on-behalf-of answer carries
//!   none), and `token_type` is `Bearer` (a broker answer carries none);
//! - the token is a compact JWT whose payload `aud` carries the requested audience and whose `exp`
//!   lies after the instant of the check.
//!
//! **The payload is decoded, not verified.** It arrived over TLS from the endpoint the deployment
//! declared, and the signature is the data system's to verify, against the issuer's own keys. So
//! the claim checks catch an identity provider configured to issue the wrong audience; they are
//! not a defence against the identity provider itself.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::{Budget, Endpoint, InvalidEndpoint, ReadBounds, ShownEndpoint};
use base64::Engine as _;
use sutura_domain::identity::{Delegated, DelegationExchange, DelegationFailed, RequestedAudience, Secret};
use ureq::http::Uri;

const TOKEN_EXCHANGE: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
const JWT_BEARER: &str = "urn:ietf:params:oauth:grant-type:jwt-bearer";
const ACCESS_TOKEN: &str = "urn:ietf:params:oauth:token-type:access_token";

/// The identity provider's token endpoint: `https://` to any host, `http://` to an IP loopback literal only.
///
/// The origin is held to [`Endpoint::parse`]'s scheme rule; unlike an [`Endpoint`] it keeps its
/// path, and it refuses a query, a fragment and any `@` - in the authority or, where an unencoded
/// `/` in a password ends the parsed authority early, in the path.
///
/// A loopback endpoint is dialled directly, never through a proxy - [`crate::agent()`]'s
/// own pin; `https://` to any other host keeps the agent's proxy, which an identity provider behind
/// an egress proxy needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenEndpoint(String);

impl TokenEndpoint {
    /// # Errors
    ///
    /// [`InvalidEndpoint`], the shared client's own refusal.
    pub fn parse(raw: &str) -> Result<Self, InvalidEndpoint> {
        let beyond = || InvalidEndpoint::PathBeyondRoot {
            given: ShownEndpoint::of(raw),
        };
        if raw.contains('#') {
            return Err(beyond());
        }
        let uri: Uri = raw
            .parse()
            .map_err(|_cause: ureq::http::uri::InvalidUri| InvalidEndpoint::NotAnHttpUrl {
                given: ShownEndpoint::of(raw),
            })?;
        if uri.query().is_some() {
            return Err(beyond());
        }
        if uri.path().contains('@') {
            return Err(InvalidEndpoint::CredentialsInUrl {
                given: ShownEndpoint::of(raw),
            });
        }
        let origin = Endpoint::parse(&format!(
            "{}://{}",
            uri.scheme_str().unwrap_or_default(),
            uri.authority().map_or("", |authority| authority.as_str())
        ))?;
        Ok(Self(format!("{}{}", origin.as_str(), uri.path())))
    }

    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this endpoint is on `origin`: the same scheme, host and port as written, then a path.
    /// A host written in another case, or a default port written out on one side only, is not.
    #[must_use]
    pub fn is_on(&self, origin: &Endpoint) -> bool {
        self.0
            .strip_prefix(origin.as_str().trim_end_matches('/'))
            .is_some_and(|path| path.starts_with('/'))
    }
}

/// Why a declared client identifier is unusable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UnusableClientId {
    /// Empty, over 255 bytes, or carrying a space or a non-printable byte.
    #[error("the delegation client identifier is empty, over 255 bytes, or not printable ASCII")]
    Unusable,
}

/// This deployment's client at the identity provider and its secret: `client_secret_post` for an
/// exchange, `client_secret_basic` for [`ClientCredentials`].
///
/// **The most sensitive value in the deployment**: in a delegation exchange, whoever holds it can
/// obtain a pool-audience token for any subject whose inbound token they also hold; in a
/// [`crate::token::ClientCredentials`] grant, the deployment's own token. `Debug` prints the
/// identifier and `Secret`'s redaction; there is no `Display`.
#[derive(Debug, Clone)]
pub struct ExchangeClient {
    id: String,
    secret: Secret,
}

impl ExchangeClient {
    /// # Errors
    ///
    /// [`UnusableClientId`] for an identifier no form can carry unambiguously.
    pub fn new(id: &str, secret: Secret) -> Result<Self, UnusableClientId> {
        if id.is_empty() || id.len() > 255 || !id.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(UnusableClientId::Unusable);
        }
        Ok(Self {
            id: String::from(id),
            secret,
        })
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) const fn secret(&self) -> &Secret {
        &self.secret
    }
}

/// Which request an [`OverHttp`] sends its endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grant {
    /// RFC 8693: the subject token, asking for `audience`.
    TokenExchange,
    /// Microsoft Entra ID's on-behalf-of: the subject token as the `assertion`, asking for the
    /// scope `<audience>/.default`.
    OnBehalfOf,
    /// Keycloak's Identity Brokering API v2: the subject token as `token`, asking for the token of
    /// the identity provider that the endpoint `/realms/<realm>/broker/<alias>/token` names. Nothing
    /// is sent for `audience`; the answer is still held to it.
    BrokerToken,
}

/// An answer's status and its body, read into a [`Secret`].
pub(crate) type Answer = (u16, Secret);

/// [`DelegationExchange`] over HTTP.
#[derive(Debug)]
pub struct OverHttp {
    endpoint: TokenEndpoint,
    client: ExchangeClient,
    agent: sutura_tls::Rotating<ureq::Agent>,
    bounds: ReadBounds,
    grant: Grant,
}

impl OverHttp {
    /// An RFC 8693 token exchange; [`Self::granting`] asks another way.
    #[must_use]
    pub const fn new(
        endpoint: TokenEndpoint,
        client: ExchangeClient,
        agent: sutura_tls::Rotating<ureq::Agent>,
        bounds: ReadBounds,
    ) -> Self {
        Self {
            endpoint,
            client,
            agent,
            bounds,
            grant: Grant::TokenExchange,
        }
    }

    #[must_use]
    pub const fn granting(mut self, grant: Grant) -> Self {
        self.grant = grant;
        self
    }

    fn send(&self, form: &[(&str, &str)]) -> Result<Answer, DelegationFailed> {
        post(&self.agent, &self.endpoint, self.bounds, form).map_err(|unsent| match unsent {
            Unsent::Unreachable(cause) => DelegationFailed::Unreachable { cause: Box::new(cause) },
            Unsent::TooLarge(cap) => DelegationFailed::TooLarge { cap },
        })
    }
}

/// Why [`post`] has no answer to check.
pub(crate) enum Unsent {
    Unreachable(ureq::Error),
    TooLarge(u64),
}

/// Posts `form` and reads the answer, bounded, into a [`Secret`]: a token endpoint's answer can
/// carry tokens beside the one asked for.
fn post(
    agent: &sutura_tls::Rotating<ureq::Agent>,
    endpoint: &TokenEndpoint,
    bounds: ReadBounds,
    form: &[(&str, &str)],
) -> Result<Answer, Unsent> {
    post_capped(agent, endpoint, bounds.timeout(), bounds.max_response_bytes(), form)
}

/// [`post`] inside `timeout`, reading at most `cap` bytes.
pub(crate) fn post_capped(
    agent: &sutura_tls::Rotating<ureq::Agent>,
    endpoint: &TokenEndpoint,
    timeout: core::time::Duration,
    cap: u64,
    form: &[(&str, &str)],
) -> Result<Answer, Unsent> {
    post_with_authorization(agent, endpoint, timeout, cap, None, form)
}

fn post_with_authorization(
    agent: &sutura_tls::Rotating<ureq::Agent>,
    endpoint: &TokenEndpoint,
    timeout: core::time::Duration,
    cap: u64,
    authorization: Option<&Secret>,
    form: &[(&str, &str)],
) -> Result<Answer, Unsent> {
    let mut request = agent
        .current()
        .post(endpoint.as_str())
        .config()
        .timeout_global(Some(Budget::socket(timeout)))
        .build();
    if let Some(value) = authorization {
        #[expect(
            clippy::disallowed_methods,
            reason = "the authorization value goes directly into the header"
        )]
        let with = request.header("authorization", value.expose_secret());
        request = with;
    }
    let mut response = request.send_form(form.iter().copied()).map_err(Unsent::Unreachable)?;
    let text = Secret::new(
        response
            .body_mut()
            .with_config()
            .limit(cap.saturating_add(cap.max(1024)))
            .read_to_string()
            .map_err(|cause| match cause {
                ureq::Error::BodyExceedsLimit(_) => Unsent::TooLarge(cap),
                cause => Unsent::Unreachable(cause),
            })?,
    );
    #[expect(clippy::disallowed_methods, reason = "only the length is read")]
    if text.expose_secret().len() as u64 > cap {
        return Err(Unsent::TooLarge(cap));
    }
    Ok((response.status().as_u16(), text))
}

impl DelegationExchange for OverHttp {
    fn exchange(&self, subject: &Secret, audience: &RequestedAudience) -> Result<Delegated, DelegationFailed> {
        let scope;
        #[expect(
            clippy::disallowed_methods,
            reason = "the subject token and the client secret are the two values this request exists \
                      to send; they go into one form body over the declared endpoint and nowhere \
                      else, and no error built below carries either"
        )]
        let form: &[(&str, &str)] = match self.grant {
            Grant::TokenExchange => &[
                ("grant_type", TOKEN_EXCHANGE),
                ("subject_token", subject.expose_secret()),
                ("subject_token_type", ACCESS_TOKEN),
                ("requested_token_type", ACCESS_TOKEN),
                ("audience", audience.as_str()),
                ("client_id", self.client.id.as_str()),
                ("client_secret", self.client.secret.expose_secret()),
            ],
            Grant::BrokerToken => &[
                ("token", subject.expose_secret()),
                ("client_id", self.client.id.as_str()),
                ("client_secret", self.client.secret.expose_secret()),
            ],
            Grant::OnBehalfOf => {
                scope = format!("{}/.default", audience.as_str());
                &[
                    ("grant_type", JWT_BEARER),
                    ("assertion", subject.expose_secret()),
                    ("requested_token_use", "on_behalf_of"),
                    ("scope", scope.as_str()),
                    ("client_id", self.client.id.as_str()),
                    ("client_secret", self.client.secret.expose_secret()),
                ]
            }
        };
        let (status, text) = self.send(form)?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the answer is read here and nowhere else; no error built from it carries the token"
        )]
        answered(self.grant, status, text.expose_secret(), audience, now())
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(u64::MAX, |since| since.as_secs())
}

/// Keycloak's description for a caller who linked no account at the brokered provider
/// (`IdentityBrokerService`). Compared to choose [`DelegationFailed::NotLinked`], never kept.
const NOT_LINKED: &str = "User not associated to identity provider";

/// The refusal a non-success answer becomes: [`DelegationFailed::NotLinked`] for Keycloak's
/// not-linked answer, otherwise [`DelegationFailed::Refused`] with the registered `error` code only.
fn refusal(status: u16, body: Option<&serde_json::Value>) -> DelegationFailed {
    let field = |name: &str| body?.get(name)?.as_str();
    let error = field("error");
    if status == 400 && error == Some("invalid_request") && field("error_description") == Some(NOT_LINKED) {
        return DelegationFailed::NotLinked;
    }
    DelegationFailed::Refused {
        status,
        error: registered(error),
    }
}

/// The RFC 6749 `error` code, kept only in its registered shape - `[a-z_]`, at most 64 bytes - which
/// no token can be.
pub(crate) fn registered(error: Option<&str>) -> Option<String> {
    error
        .filter(|code| code.len() <= 64 && code.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'_'))
        .map(String::from)
}

/// Validates the identity provider's answer at `now`. Pure, so every refusal has a cell without a socket.
pub(crate) fn answered(
    grant: Grant,
    status: u16,
    text: &str,
    audience: &RequestedAudience,
    now: u64,
) -> Result<Delegated, DelegationFailed> {
    let body: Option<serde_json::Value> = serde_json::from_str(text).ok();
    let field = |name: &str| body.as_ref()?.get(name)?.as_str();
    if !(200..300).contains(&status) {
        return Err(refusal(status, body.as_ref()));
    }
    if body.is_none() {
        return Err(DelegationFailed::Malformed { what: "not JSON" });
    }
    if (grant != Grant::OnBehalfOf && field("issued_token_type") != Some(ACCESS_TOKEN))
        || (grant != Grant::BrokerToken && !field("token_type").is_some_and(|kind| kind.eq_ignore_ascii_case("bearer")))
    {
        return Err(DelegationFailed::WrongTokenType);
    }
    let token = field("access_token").ok_or(DelegationFailed::Malformed { what: "no access_token" })?;
    let claims = claims_of(token).ok_or(DelegationFailed::Malformed {
        what: "not a compact JWT",
    })?;
    let carries = match claims.get("aud") {
        Some(serde_json::Value::String(single)) => single == audience.as_str(),
        Some(serde_json::Value::Array(many)) => many.iter().any(|one| one.as_str() == Some(audience.as_str())),
        _ => false,
    };
    if !carries {
        return Err(DelegationFailed::WrongAudience);
    }
    let not_after = claims
        .get("exp")
        .and_then(serde_json::Value::as_u64)
        .ok_or(DelegationFailed::Malformed { what: "no numeric exp" })?;
    if not_after <= now {
        return Err(DelegationFailed::AlreadyExpired);
    }
    Ok(Delegated::new(Secret::new(token), not_after))
}

/// The payload of a compact JWS, decoded and NOT verified - see the module header.
fn claims_of(token: &str) -> Option<serde_json::Value> {
    let mut segments = token.split('.');
    let (Some(_header), Some(payload), Some(_signature), None) =
        (segments.next(), segments.next(), segments.next(), segments.next())
    else {
        return None;
    };
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload).ok()?;
    serde_json::from_slice(&bytes).ok()
}

mod client_credentials;
mod linked;
mod pool;
pub use client_credentials::{ClientCredentials, ClientCredentialsFailed, Scope, UnusableScope};
pub use linked::{BrokeredLogin, StoredAnswer};
pub use pool::{GOOGLE_STS, GoogleSts};

#[cfg(test)]
mod tests;
