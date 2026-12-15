//! The deployment's own bearer: a fixed token, or one minted by OAuth 2.0 client credentials
//! (RFC 6749 section 4.4) and re-minted before it expires.
//!
//! **The one client-credentials implementation in the workspace.** A Foundry catalog reader, a
//! shared Foundry source and an impersonating Foundry source's startup identity all build theirs
//! with [`ClientCredentials::declared`] from one declared block, and mint through
//! [`TokenSource::bearer`]. An Entropy catalog reader declares its token endpoint outright, on
//! another host than its API, through [`ClientCredentials::at`], and authenticates by
//! [`ClientAuth::Basic`].
//!
//! **Either way the holder acts as the deployment.** The token is this process's own, not a
//! caller's, so every caller sees what it sees.
//!
//! What a minted answer is held to: a success status, JSON, `token_type` `Bearer`, and an
//! `access_token` that is a bearer value (printable ASCII, no space, at most
//! [`MAX_TOKEN_BYTES`]). The token is opaque here - nothing decodes it - so its lifetime is the
//! answer's `expires_in`. An answer without one is used for one read and minted again on the next.

use std::time::{Duration, Instant};

use base64::Engine as _;
use sutura_domain::identity::Secret;

use crate::delegation::{ExchangeClient, TokenEndpoint, Unsent};
use crate::{Budget, Endpoint, RotatingAgent};

/// The longest token, in bytes, either variant accepts.
pub const MAX_TOKEN_BYTES: usize = 16 * 1024;

/// The cap on a token endpoint's answer: a token, its type, its lifetime and its scope.
pub const MAX_TOKEN_RESPONSE_BYTES: u64 = 64 * 1024;

/// How long before its `expires_in` a minted token is replaced, so a read that starts on a token
/// never ends on a dead one.
pub const REFRESH_MARGIN: Duration = Duration::from_secs(60);

const CLIENT_CREDENTIALS: &str = "client_credentials";

/// Why a token is not a bearer value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UnusableToken {
    /// Empty, over [`MAX_TOKEN_BYTES`], or carrying a space or a byte that is not printable ASCII -
    /// which is what could end the header it is written into.
    #[error("the bearer token is empty, over {MAX_TOKEN_BYTES} bytes, or not printable ASCII without spaces")]
    NotABearerValue,
}

pub use sutura_domain::oauth::{InvalidScope, Scopes};

/// Why a declared client-credentials grant cannot be built. Carries no secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UnusableGrant {
    #[error("the client identifier is not usable")]
    ClientId(#[source] crate::delegation::UnusableClientId),
    #[error("the token path does not make a usable token endpoint")]
    TokenEndpoint(#[source] crate::InvalidEndpoint),
    #[error("the token endpoint is off the declared endpoint")]
    OffOrigin(#[source] OffOrigin),
}

/// A token endpoint that is not on the origin the reader was declared over.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the token endpoint {token_endpoint} is not on the declared endpoint {origin}")]
pub struct OffOrigin {
    token_endpoint: String,
    origin: String,
}

/// Why no bearer could be presented.
#[derive(Debug, thiserror::Error)]
pub enum TokenUnavailable {
    /// The read's own deadline was spent before a token was asked for.
    #[error("the read's deadline was spent before a token was minted")]
    DeadlineSpent,
    /// Another request was minting, and the read's deadline ran out waiting for its answer.
    #[error("the read's deadline was spent waiting for another request's mint")]
    WaitedOut,
    #[error("the token endpoint was not reached")]
    Unreachable(#[source] Box<ureq::Error>),
    #[error("the token endpoint's answer is over the {cap}-byte cap")]
    TooLarge { cap: u64 },
    /// A non-success status, with the RFC 6749 `error` code only when it has the registered shape.
    #[error("the token endpoint refused the client ({status}, {})", error.as_deref().unwrap_or("no error code"))]
    Refused { status: u16, error: Option<String> },
    #[error("the token endpoint's answer is not usable: {what}")]
    Malformed { what: &'static str },
    #[error("the token endpoint answered a token type other than Bearer")]
    WrongTokenType,
}

/// What one request presents: `Authorization: Bearer <token>`.
#[derive(Debug, Clone)]
pub struct Bearer(Secret);

impl Bearer {
    /// The header value, built per request so the token lives as text only as long as the request.
    #[must_use]
    #[expect(
        clippy::disallowed_methods,
        reason = "a bearer has to reach the wire as text; this is the one header value a reader sends"
    )]
    pub fn header(self) -> String {
        format!("Bearer {}", self.0.expose_secret())
    }
    /// The token itself, for a client that builds its own header.
    #[must_use]
    pub const fn secret(&self) -> &Secret {
        &self.0
    }
}

/// A token this process did not mint and does not keep - a caller's own, or one a question is
/// about to send - presented as it is, borrowed for one request.
///
/// **Its own type, not a [`TokenSource`]**, so a function that must send a caller's token cannot be
/// handed the deployment's identity instead, and nothing clones the secret to present it.
#[derive(Debug, Clone, Copy)]
pub struct BorrowedBearer<'a>(&'a Secret);

impl<'a> BorrowedBearer<'a> {
    /// # Errors
    ///
    /// [`UnusableToken`] for a token no header can carry.
    pub fn of(token: &'a Secret) -> Result<Self, UnusableToken> {
        #[expect(clippy::disallowed_methods, reason = "only the shape is read")]
        let usable = bearer_value(token.expose_secret());
        if !usable {
            return Err(UnusableToken::NotABearerValue);
        }
        Ok(Self(token))
    }

    /// The header value, built per request so the token lives as text only as long as the request.
    #[must_use]
    #[expect(
        clippy::disallowed_methods,
        reason = "a bearer has to reach the wire as text; this is the one header value a reader sends"
    )]
    pub fn header(self) -> String {
        format!("Bearer {}", self.0.expose_secret())
    }
}

/// Where a reader's bearer comes from.
#[derive(Debug)]
pub enum TokenSource {
    /// One token, read at boot and presented on every request until the process restarts.
    Fixed(Bearer),
    /// Minted at the declared token endpoint, and minted again once it nears its expiry.
    ClientCredentials(ClientCredentials),
}

impl TokenSource {
    /// # Errors
    ///
    /// [`UnusableToken`] for a token no header can carry.
    pub fn fixed(token: Secret) -> Result<Self, UnusableToken> {
        #[expect(clippy::disallowed_methods, reason = "only the shape is read")]
        let usable = bearer_value(token.expose_secret());
        if !usable {
            return Err(UnusableToken::NotABearerValue);
        }
        Ok(Self::Fixed(Bearer(token)))
    }

    /// The bearer for one request, minted inside what is left of `budget` when one is due.
    ///
    /// # Errors
    ///
    /// [`TokenUnavailable`]; never for [`Self::Fixed`].
    pub fn bearer(&self, budget: Budget) -> Result<Bearer, TokenUnavailable> {
        match self {
            Self::Fixed(bearer) => Ok(bearer.clone()),
            Self::ClientCredentials(grant) => grant.bearer(budget),
        }
    }
}

/// A token still worth presenting, and until when.
#[derive(Debug)]
struct Minted {
    bearer: Bearer,
    fresh_until: Instant,
}

/// How the client authenticates at the token endpoint (RFC 6749 section 2.3.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ClientAuth {
    /// `client_secret_post`: the identifier and secret in the form body.
    #[default]
    Post,
    /// `client_secret_basic`: HTTP Basic over the form-encoded identifier and secret, the one method
    /// every authorization server must support. The body carries the grant alone.
    Basic,
}

/// The client-credentials grant: this deployment's client, posted to a token endpoint - on the
/// reader's own origin unless declared outright by [`ClientCredentials::at`].
#[derive(Debug)]
pub struct ClientCredentials {
    endpoint: TokenEndpoint,
    client: ExchangeClient,
    scopes: Scopes,
    auth: ClientAuth,
    agent: RotatingAgent,
    minted: parking_lot::Mutex<Option<Minted>>,
}

impl ClientCredentials {
    /// A grant at `endpoint`, which must be on `origin` - the endpoint the reader reads - so the
    /// client secret goes to no host the reader would not already send the token to.
    ///
    /// # Errors
    ///
    /// [`OffOrigin`] for a token endpoint on another scheme, host or port.
    pub fn new(
        origin: &Endpoint,
        endpoint: TokenEndpoint,
        client: ExchangeClient,
        scopes: Scopes,
        agent: RotatingAgent,
    ) -> Result<Self, OffOrigin> {
        if !endpoint.is_on(origin) {
            return Err(OffOrigin {
                token_endpoint: String::from(endpoint.as_str()),
                origin: String::from(origin.as_str()),
            });
        }
        Ok(Self::at(endpoint, client, scopes, ClientAuth::Post, agent))
    }

    /// A grant at a token endpoint declared on its own, which may be on another host than the API the
    /// token is presented to - an identity provider apart from the service. **The client secret goes
    /// to that host**, so the endpoint must be one the operator wrote down, never one derived from
    /// anything a server returned.
    #[must_use]
    pub const fn at(
        endpoint: TokenEndpoint,
        client: ExchangeClient,
        scopes: Scopes,
        auth: ClientAuth,
        agent: RotatingAgent,
    ) -> Self {
        Self {
            endpoint,
            client,
            scopes,
            auth,
            agent,
            minted: parking_lot::Mutex::new(None),
        }
    }

    /// A grant from one declared block: the token endpoint is `origin` plus `token_path`, so it is on
    /// `origin` by construction, and checked to be anyway.
    ///
    /// # Errors
    ///
    /// [`UnusableGrant`], naming which declared value is unusable.
    pub fn declared(
        origin: &Endpoint,
        token_path: &str,
        client_id: &str,
        secret: Secret,
        scopes: Scopes,
        agent: RotatingAgent,
    ) -> Result<Self, UnusableGrant> {
        let client = ExchangeClient::new(client_id, secret).map_err(UnusableGrant::ClientId)?;
        let endpoint = TokenEndpoint::parse(&format!("{}{token_path}", origin.as_str())).map_err(UnusableGrant::TokenEndpoint)?;
        Self::new(origin, endpoint, client, scopes, agent).map_err(UnusableGrant::OffOrigin)
    }

    /// The held token while it is fresh, else a new one. The lock is held across the mint, so
    /// concurrent reads wait for one answer rather than each asking - and each waits no longer than
    /// its own budget: [`TokenUnavailable::WaitedOut`] past it.
    ///
    /// A minted token is fresh until its `expires_in`, less [`REFRESH_MARGIN`], counted from the
    /// instant the request was SENT, so the time the mint took counts against it.
    fn bearer(&self, budget: Budget) -> Result<Bearer, TokenUnavailable> {
        let waiting = budget.remaining().ok_or(TokenUnavailable::DeadlineSpent)?;
        let mut held = self.minted.try_lock_for(waiting).ok_or(TokenUnavailable::WaitedOut)?;
        if let Some(minted) = held.as_ref().filter(|minted| Instant::now() < minted.fresh_until) {
            return Ok(minted.bearer.clone());
        }
        let asked_at = Instant::now();
        let granted = budget
            .remaining()
            .ok_or(TokenUnavailable::DeadlineSpent)
            .and_then(|left| self.mint(left));
        *held = granted.as_ref().ok().and_then(|granted| granted.held(asked_at));
        drop(held);
        granted.map(|granted| granted.bearer)
    }

    fn mint(&self, left: Duration) -> Result<Granted, TokenUnavailable> {
        let mut form = vec![("grant_type", CLIENT_CREDENTIALS)];
        let authorization = match self.auth {
            ClientAuth::Post => {
                form.push(("client_id", self.client.id()));
                #[expect(
                    clippy::disallowed_methods,
                    reason = "the client secret is the value this request exists to send; it goes into one form \
                              body to the declared endpoint and into no error"
                )]
                form.push(("client_secret", self.client.secret().expose_secret()));
                None
            }
            ClientAuth::Basic => Some(basic(&self.client)),
        };
        if !self.scopes.as_str().is_empty() {
            form.push(("scope", self.scopes.as_str()));
        }
        let (status, text) = crate::delegation::post_with_authorization(
            &self.agent,
            &self.endpoint,
            left,
            MAX_TOKEN_RESPONSE_BYTES,
            authorization.as_ref(),
            &form,
        )
        .map_err(|unsent| match unsent {
            Unsent::Unreachable(cause) => TokenUnavailable::Unreachable(Box::new(cause)),
            Unsent::TooLarge(cap) => TokenUnavailable::TooLarge { cap },
        })?;
        #[expect(
            clippy::disallowed_methods,
            reason = "the answer is read here and nowhere else; no error built from it carries the token"
        )]
        answered(status, text.expose_secret())
    }
}

/// The `Authorization` value over the form-encoded identifier and secret, as RFC 6749 asks. A token
/// endpoint that does not decode them refuses an identifier or secret outside `[A-Za-z0-9*-._]`.
#[expect(
    clippy::disallowed_methods,
    reason = "the client secret is the value the grant exists to send; it is encoded straight into the \
              header value, itself a Secret, and no error carries it"
)]
fn basic(client: &ExchangeClient) -> Secret {
    let pair = Secret::new(format!(
        "{}:{}",
        form_encoded(client.id()),
        form_encoded(client.secret().expose_secret())
    ));
    Secret::new(format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(pair.expose_secret())
    ))
}

/// `application/x-www-form-urlencoded`, which RFC 6749 asks of both halves of a Basic credential.
fn form_encoded(raw: &str) -> String {
    let mut encoded = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || b"*-._".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            for nibble in [byte >> 4, byte & 0xF] {
                encoded.extend(char::from_digit(u32::from(nibble), 16).map(|digit| digit.to_ascii_uppercase()));
            }
        }
    }
    encoded
}

/// A minted token and the lifetime its answer declared.
#[derive(Debug)]
struct Granted {
    bearer: Bearer,
    lifetime: Option<Duration>,
}

impl Granted {
    /// What to hold for the next read, counting from `asked_at`, the instant its request was sent:
    /// nothing for a token without a lifetime, or one inside [`REFRESH_MARGIN`] of it.
    fn held(&self, asked_at: Instant) -> Option<Minted> {
        let fresh_for = self.lifetime?.checked_sub(REFRESH_MARGIN)?;
        Some(Minted {
            bearer: self.bearer.clone(),
            fresh_until: asked_at.checked_add(fresh_for)?,
        })
    }
}

/// Validates a token endpoint's answer. Pure, so every refusal has a cell without a socket.
fn answered(status: u16, text: &str) -> Result<Granted, TokenUnavailable> {
    let body: Option<serde_json::Value> = serde_json::from_str(text).ok();
    let field = |name: &str| body.as_ref()?.get(name);
    let text_of = |name: &str| field(name)?.as_str();
    if !(200..300).contains(&status) {
        return Err(TokenUnavailable::Refused {
            status,
            error: crate::delegation::registered(text_of("error")),
        });
    }
    if body.is_none() {
        return Err(TokenUnavailable::Malformed { what: "not JSON" });
    }
    if !text_of("token_type").is_some_and(|kind| kind.eq_ignore_ascii_case("bearer")) {
        return Err(TokenUnavailable::WrongTokenType);
    }
    let token = text_of("access_token").ok_or(TokenUnavailable::Malformed { what: "no access_token" })?;
    if !bearer_value(token) {
        return Err(TokenUnavailable::Malformed {
            what: "the access_token is not a bearer value",
        });
    }
    let lifetime = field("expires_in")
        .and_then(serde_json::Value::as_u64)
        .map(Duration::from_secs);
    Ok(Granted {
        bearer: Bearer(Secret::new(token)),
        lifetime,
    })
}

fn bearer_value(token: &str) -> bool {
    !token.is_empty() && token.len() <= MAX_TOKEN_BYTES && token.bytes().all(|byte| byte.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sutura_domain::identity::Secret;

    use super::{
        ClientAuth, ClientCredentials, InvalidScope, MAX_TOKEN_RESPONSE_BYTES, Scopes, TokenSource, TokenUnavailable, answered,
    };
    use crate::delegation::{ExchangeClient, TokenEndpoint};
    use crate::test_support::{FakeServer, Scripted};
    use crate::{Budget, Endpoint, ReadBounds};

    const CLIENT_SECRET: &str = "client-secret-never-logged";
    const TOKEN_PATH: &str = "/multipass/api/oauth2/token";

    fn budget() -> Budget {
        Budget::opened(Duration::from_secs(5))
    }

    fn granted(token: &str, expires_in: u64) -> Scripted {
        Scripted::ok(&serde_json::json!({
            "access_token": token,
            "token_type": "bearer",
            "expires_in": expires_in,
            "scope": "api:ontologies-read",
        }))
    }

    fn grant_at(server: &FakeServer) -> TokenSource {
        let bounds = ReadBounds::parse(5, 1024).expect("test bounds are nonzero");
        let origin = Endpoint::parse(&server.endpoint()).expect("a loopback origin parses");
        let endpoint = TokenEndpoint::parse(&format!("{}{TOKEN_PATH}", server.endpoint())).expect("a loopback endpoint parses");
        let client = ExchangeClient::new("catalog-reader", Secret::new(CLIENT_SECRET)).expect("a client id parses");
        let scopes = Scopes::parse(["api:ontologies-read", "api:admin-read"]).expect("two scope tokens");
        TokenSource::ClientCredentials(
            ClientCredentials::new(&origin, endpoint, client, scopes, crate::fixed(bounds, None)).expect("one origin"),
        )
    }

    #[test]
    fn a_read_waits_for_another_mint_no_longer_than_its_own_budget() {
        let server = FakeServer::start(Vec::new());
        let TokenSource::ClientCredentials(grant) = grant_at(&server) else {
            panic!("a grant");
        };
        let minting = grant.minted.lock();
        let started = std::time::Instant::now();
        let waited = grant.bearer(Budget::opened(Duration::from_millis(50)));
        assert!(matches!(waited, Err(TokenUnavailable::WaitedOut)), "{waited:?}");
        assert!(started.elapsed() < Duration::from_secs(2), "the wait outlived the budget");
        drop(minting);
        drop(server.finish());
    }

    #[test]
    fn a_minted_token_is_fresh_from_when_its_request_was_sent() {
        let granted = answered(200, r#"{"access_token":"t","token_type":"bearer","expires_in":100}"#).expect("a usable answer");
        let asked_at = std::time::Instant::now();
        let held = granted.held(asked_at).expect("a lifetime over the margin is held");
        assert_eq!(
            held.fresh_until,
            asked_at + (Duration::from_secs(100).saturating_sub(super::REFRESH_MARGIN)),
            "the time the mint took counts against freshness"
        );
    }

    #[test]
    fn a_fixed_token_is_presented_as_a_bearer() {
        let source = TokenSource::fixed(Secret::new("deployment-token")).expect("a bearer value");
        let bearer = source.bearer(budget()).expect("a fixed token is always available");
        assert_eq!(bearer.header(), "Bearer deployment-token");
    }

    #[test]
    fn a_token_that_could_end_its_header_is_refused() {
        for token in [
            "",
            "two words",
            "split\r\nx-injected: yes",
            &"a".repeat(super::MAX_TOKEN_BYTES + 1),
        ] {
            assert!(TokenSource::fixed(Secret::new(token)).is_err(), "{token:?} was accepted");
        }
    }

    #[test]
    fn the_client_and_its_scopes_are_posted_to_the_token_endpoint() {
        let server = FakeServer::start(vec![granted("minted-token", 3600)]);
        let source = grant_at(&server);
        let bearer = source.bearer(budget()).expect("the grant answers");
        let requests = server.finish();
        assert_eq!(bearer.header(), "Bearer minted-token");
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].request_line(), format!("POST {TOKEN_PATH} HTTP/1.1"));
        let body = requests[0].body();
        for field in [
            "grant_type=client_credentials",
            "client_id=catalog-reader",
            "client_secret=client-secret-never-logged",
            "scope=api%3Aontologies-read+api%3Aadmin-read",
        ] {
            assert!(body.split('&').any(|pair| pair == field), "{field} missing from {body}");
        }
    }

    #[test]
    fn a_fresh_token_is_reused_and_one_near_expiry_is_minted_again() {
        let server = FakeServer::start(vec![granted("long-lived", 3600)]);
        let source = grant_at(&server);
        let first = source.bearer(budget()).expect("the grant answers");
        let second = source.bearer(budget()).expect("the held token is fresh");
        assert_eq!(server.finish().len(), 1, "a fresh token was minted again");
        assert_eq!(first.header(), second.header());

        let server = FakeServer::start(vec![granted("short-lived", 30), granted("next", 30)]);
        let source = grant_at(&server);
        let first = source.bearer(budget()).expect("the grant answers");
        let second = source.bearer(budget()).expect("the grant answers again");
        assert_eq!(server.finish().len(), 2, "a token inside the refresh margin was reused");
        assert_eq!(
            (first.header().as_str(), second.header().as_str()),
            ("Bearer short-lived", "Bearer next")
        );
    }

    #[test]
    fn a_spent_deadline_mints_nothing() {
        let server = FakeServer::start(Vec::new());
        let source = grant_at(&server);
        let spent = source.bearer(Budget::opened(Duration::ZERO));
        assert!(matches!(spent, Err(TokenUnavailable::DeadlineSpent)), "{spent:?}");
        assert_eq!(server.finish().len(), 0, "a spent deadline dialled the token endpoint");
    }

    #[test]
    fn a_refused_client_keeps_the_registered_code_and_never_the_secret() {
        let body = format!(r#"{{"error":"invalid_client","error_description":"bad secret {CLIENT_SECRET}"}}"#);
        let server = FakeServer::start(vec![Scripted::status(401, &body)]);
        let source = grant_at(&server);
        let refused = source.bearer(budget()).expect_err("a 401 is a refusal");
        drop(server.finish());
        assert!(matches!(&refused, TokenUnavailable::Refused { status: 401, error: Some(code) } if code == "invalid_client"));
        for rendered in [refused.to_string(), format!("{refused:?}"), format!("{source:?}")] {
            assert!(!rendered.contains(CLIENT_SECRET), "the secret reached {rendered}");
        }
    }

    #[test]
    fn an_answer_over_the_cap_is_refused() {
        let oversized = vec![b' '; usize::try_from(MAX_TOKEN_RESPONSE_BYTES).expect("fits") + 1];
        let server = FakeServer::start(vec![Scripted::raw(200, oversized)]);
        let refused = grant_at(&server).bearer(budget());
        drop(server.finish());
        assert!(matches!(refused, Err(TokenUnavailable::TooLarge { .. })), "{refused:?}");
    }

    #[test]
    fn an_answer_that_is_no_bearer_token_is_refused() {
        let refused = |body: &str| answered(200, body).map(|granted| granted.bearer.header());
        assert!(matches!(
            refused("not json"),
            Err(TokenUnavailable::Malformed { what: "not JSON" })
        ));
        assert!(matches!(
            refused(r#"{"access_token":"t","token_type":"mac"}"#),
            Err(TokenUnavailable::WrongTokenType)
        ));
        assert!(matches!(
            refused(r#"{"token_type":"Bearer"}"#),
            Err(TokenUnavailable::Malformed { what: "no access_token" })
        ));
        assert!(matches!(
            refused(r#"{"access_token":"a b","token_type":"Bearer"}"#),
            Err(TokenUnavailable::Malformed { .. })
        ));
        let granted = answered(200, r#"{"access_token":"t","token_type":"Bearer"}"#).expect("no lifetime is usable");
        assert_eq!(granted.lifetime, None);
    }

    #[test]
    fn a_token_endpoint_off_the_declared_origin_is_refused() {
        let bounds = ReadBounds::parse(5, 1024).expect("test bounds are nonzero");
        let origin = Endpoint::parse("https://ontology.example.com").expect("an origin");
        for elsewhere in [
            "https://identity.example.com/oauth2/token",
            "https://ontology.example.com:8443/oauth2/token",
            "http://127.0.0.1/oauth2/token",
            "https://ontology.example.com.example.net/oauth2/token",
        ] {
            let endpoint = TokenEndpoint::parse(elsewhere).expect("a token endpoint");
            let client = ExchangeClient::new("catalog-reader", Secret::new(CLIENT_SECRET)).expect("a client id");
            let grant = ClientCredentials::new(&origin, endpoint, client, Scopes::default(), crate::fixed(bounds, None));
            assert!(grant.is_err(), "{elsewhere} was accepted for {}", origin.as_str());
        }
    }

    #[test]
    fn a_scope_that_is_no_scope_token_is_refused() {
        for scope in ["", "two words", "quo\"te", "back\\slash"] {
            assert_eq!(
                Scopes::parse([scope]),
                Err(InvalidScope::NotAScopeToken {
                    given: String::from(scope)
                })
            );
        }
        assert_eq!(Scopes::parse([]).expect("no scope is a scope list").as_str(), "");
    }

    fn basic_grant_at(server: &FakeServer, scopes: Scopes) -> TokenSource {
        let bounds = ReadBounds::parse(5, 1024).expect("test bounds are nonzero");
        let endpoint = TokenEndpoint::parse(&format!("{}/oauth2/token", server.endpoint())).expect("a loopback endpoint parses");
        let client = ExchangeClient::new("sutura:catalog", Secret::new("s3cr+t/value")).expect("a printable identifier");
        TokenSource::ClientCredentials(ClientCredentials::at(
            endpoint,
            client,
            scopes,
            ClientAuth::Basic,
            crate::fixed(bounds, None),
        ))
    }

    #[test]
    fn basic_auth_sends_the_form_encoded_client_in_the_header_and_only_the_grant_in_the_body() {
        let server = FakeServer::start(vec![granted("minted-token", 3600)]);
        let bearer = basic_grant_at(&server, Scopes::default())
            .bearer(budget())
            .expect("the grant answers");
        let requests = server.finish();
        assert_eq!(bearer.header(), "Bearer minted-token");
        let [request] = requests.as_slice() else {
            panic!("expected exactly one request, got {requests:?}");
        };
        // base64 of `sutura%3Acatalog:s3cr%2Bt%2Fvalue`, encoded outside this crate.
        assert_eq!(
            request.authorization(),
            Some("Basic c3V0dXJhJTNBY2F0YWxvZzpzM2NyJTJCdCUyRnZhbHVl")
        );
        assert_eq!(request.body(), "grant_type=client_credentials");
    }

    #[test]
    fn a_basic_grant_sends_its_scope_and_may_name_a_token_endpoint_on_another_host() {
        let server = FakeServer::start(vec![granted("minted-token", 3600)]);
        let scopes = Scopes::parse(["mcp:read", "catalog"]).expect("two scope tokens");
        drop(basic_grant_at(&server, scopes).bearer(budget()).expect("the grant answers"));
        let requests = server.finish();
        assert_eq!(requests[0].body(), "grant_type=client_credentials&scope=mcp%3Aread+catalog");
        let api = Endpoint::parse("https://api.example.com").expect("an origin");
        let elsewhere = TokenEndpoint::parse("https://identity.example.com/oauth2/token").expect("a token endpoint");
        assert!(!elsewhere.is_on(&api), "the cell needs an endpoint off the API's origin");
    }
}
