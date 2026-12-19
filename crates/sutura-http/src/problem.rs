//! The one body every failure comes back as, and the one thing that turns a failure into a
//! response.
//!
//! # A refusal is not in here, and the reason is not the status any more
//!
//! Worth stating first, because it is the distinction the whole surface turns on and the obvious
//! shorthand for it has stopped working. A *refusal* - the caller asked something they may not have -
//! now carries an error status too, from `crate::wire::refusal`. A *failure* is everything else: a
//! body that is not a question, a missing credential, a limit reached, a data system that did not
//! answer. Only failures reach this module.
//!
//! So the two are no longer told apart by `2xx` against `4xx`. What tells them apart is the **body**,
//! and that is the deliberate choice rather than a leftover: a refusal keeps
//! [`crate::wire::OutcomeBody::Refusal`] with its `outcome` discriminator, and a failure keeps
//! [`ProblemBody`]. `outcome` is the one-field test for which arrived, which matters most exactly
//! where a status is shared - `503` is `unavailable` or `at_capacity` from here, and
//! `source_unavailable` from there; `413` is a request body over the limit from here, and too much
//! data to certify an answer from there - the row cap, a data system that will not hand a result
//! back in one piece, or this deployment's own ceiling on the bytes a rendered answer may occupy.
//!
//! **A refusal is not routed through [`Failure`], and must not be.** `Failure` is what an `Err`
//! becomes, and `ToolOutcome::Refusal` is a domain *result*: a `Failure::Refused` variant would put a
//! governance outcome into the error enum and make the type system agree with the mistake this design
//! exists to prevent. `docs/adr/0005` is the record.
//!
//! # What a failure body may say
//!
//! [`Failure::Internal`] carries no detail, ever. The text of an internal error is a path, a table
//! name, a column name or a driver message, and handing any of those to an unauthenticated caller
//! is a description of the deployment. The detail is logged and the response says the status and
//! nothing else. Every other variant's detail is either fixed text or a message about the caller's
//! own request.

use axum::extract::rejection::JsonRejection;
use axum::response::{IntoResponse, Response};
use sutura_domain::model::MAX_IDENTIFIER_LEN;

/// A sentence about the caller's own request, and never anything else.
///
/// **The only two doors are [`Detail::of`] and the module-private [`Detail::from_rejection`].**
/// Both are this module's own reader of the value that ends up in [`Failure::NotAQuestion`] - the
/// chain walk and the redaction live here and nowhere else, so a call site that wants a `detail`
/// gets one of these two renderings or a type error, never a `format!` of its own.
///
/// **The limit:** this seal is rustc's ordinary privacy, not this repo's `check-newtype-leaks`
/// gate - a private tuple field plus a module-private constructor (`E0603`/`E0624` from another
/// module, confirmed by hand), nothing more. `Detail` is not on that gate's `SEALED` list; its
/// mechanism targets a different violation (a sequence-shaped witness narrowed by `.take(n)`),
/// which a scalar wrapper like this one does not fit anyway.
#[derive(Debug, Clone)]
pub struct Detail(String);

impl Detail {
    /// Walks `error`'s `#[source]` chain onto one line, for a caller.
    ///
    /// `Display` on a `thiserror` enum prints the outermost message only, and for a malformed
    /// question the outer message is the field and the cause is what was wrong with it - so both
    /// halves are needed for the message to be actionable.
    #[must_use]
    pub fn of(error: &dyn core::error::Error) -> Self {
        let mut out = error.to_string();
        let mut cursor = error.source();
        while let Some(cause) = cursor {
            out.push_str(": ");
            out.push_str(&cause.to_string());
            cursor = cause.source();
        }
        Self(out)
    }

    /// A `400` detail for a body that did not deserialize, with any unrecognized field name
    /// rendered only when it is a safe identifier.
    ///
    /// `body_text` and NOT [`Detail::of`]'s walk: each level of an `axum` rejection's chain restates
    /// the whole message, so walking it produces the same sentence three times in a row - observed
    /// in a response, not deduced. `body_text` is the one sentence the rejection is designed to hand
    /// a caller, and it names the offending key for an unknown field and the position for malformed
    /// JSON - with the key passed through [`redact_unrecognized_field`], because that key is
    /// caller-chosen text and may only be rendered when it is a well-formed identifier.
    fn from_rejection(rejection: &JsonRejection) -> Self {
        Self::from_rejection_text(rejection.body_text())
    }

    /// The shared body of [`Self::from_rejection`] and [`rejected_query`]'s own reading of a
    /// [`axum::extract::rejection::QueryRejection`] - both rejection types expose the identical
    /// `body_text`/`status` shape via `axum_core`'s `composite_rejection!`, so one function reads
    /// either's text the same redacted way.
    fn from_rejection_text(body_text: String) -> Self {
        Self(redact_unrecognized_field(body_text))
    }

    fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for Detail {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why the body did not become a question or a statement.
///
/// **Two outcomes from one rejection type, and the split was found by a test rather than by
/// reading.** The body-limit layer causes the JSON extractor to reject with a length-limit error,
/// which is a `JsonRejection` like a malformed body is - so mapping every rejection to `400` made a
/// body over the bound indistinguishable from a body with a typo in it, and the documented `413`
/// was a status nothing produced. Branching on the rejection's own status rather than on its
/// variant keeps that true across an `axum` release that adds a variant.
pub(crate) fn rejected(rejection: &JsonRejection) -> Failure {
    if rejection.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE {
        return Failure::TooLarge;
    }
    Failure::NotAQuestion {
        detail: Detail::from_rejection(rejection),
    }
}

/// `?model=...` (or any other key on `/catalog`'s query string) failed to deserialize - an unknown
/// key, since `CatalogQuery` denies them, or a `model` so malformed `serde` itself refuses it before
/// `ModelName::parse` ever runs. Always [`Failure::NotAQuestion`]: a query string carries no body
/// for a length bound to apply to, so [`rejected`]'s `413` arm has no analogue here.
pub(crate) fn rejected_query(rejection: &axum::extract::rejection::QueryRejection) -> Failure {
    Failure::NotAQuestion {
        detail: Detail::from_rejection_text(rejection.body_text()),
    }
}

/// What a `400` says in place of an unrecognised key or tag value it does not name.
const UNRECOGNIZED: &str = "the request names a field or value this route does not read";

const FIELD_MARKER: &str = "unknown field `";
const VARIANT_MARKER: &str = "unknown variant `";

/// What serde writes right after the offending text: the expected list, or that there is none.
const ANCHORS: [&str; 3] = ["`, expected ", "`, there are no fields", "`, there are no variants"];

/// The text itself when it names an unrecognised key or tag value that is identifier-shaped, one fixed
/// sentence when the one it names is not, or when it cannot be read.
///
/// `deny_unknown_fields` and an internally tagged enum name the offending text, and that text is
/// caller-chosen, so only an identifier-shaped one is rendered. The key is read between the first
/// marker and the LAST of the [`ANCHORS`], so caller text that contains an anchor is read as part of a
/// non-identifier key, as long as serde's own anchor comes after it. `serde_path_to_error` also renders
/// the key as a path prefix, which this reaches by replacing the whole text rather than editing it.
///
/// Limit: only the two markers are read, and a text with a marker and none of the anchors gets the
/// fixed sentence. Another rejection that quotes a caller value (a wrong type) is passed through.
fn redact_unrecognized_field(text: String) -> String {
    if !(text.contains(FIELD_MARKER) || text.contains(VARIANT_MARKER)) {
        return text;
    }
    match unrecognized_key(&text) {
        Some(key) if is_identifier(key) => text,
        _ => String::from(UNRECOGNIZED),
    }
}

/// The text between the first marker and the last anchor.
fn unrecognized_key(text: &str) -> Option<&str> {
    let rest = [FIELD_MARKER, VARIANT_MARKER]
        .into_iter()
        .filter_map(|marker| text.split_once(marker))
        .min_by_key(|(before, _)| before.len())?
        .1;
    ANCHORS
        .into_iter()
        .filter_map(|anchor| rest.rsplit_once(anchor))
        .max_by_key(|(key, _)| key.len())
        .map(|(key, _)| key)
}

/// Whether a key is a plain identifier of at most [`MAX_IDENTIFIER_LEN`] bytes, which is safe to render.
///
/// `[A-Za-z_][A-Za-z0-9_]*` and the length cap `sutura_domain`'s names share, without the hyphen some
/// of them admit.
fn is_identifier(key: &str) -> bool {
    let mut chars = key.chars();
    key.len() <= MAX_IDENTIFIER_LEN
        && match chars.next() {
            Some(first) if first.is_ascii_alphabetic() || first == '_' => chars.all(|c| c.is_ascii_alphanumeric() || c == '_'),
            _ => false,
        }
}

/// Why a request's `Sutura-Bill-To` header was not used. No variant echoes the value.
#[derive(Debug, thiserror::Error)]
pub enum UnusableBillTo {
    #[error("`Sutura-Bill-To` is not a billing account name: {0}")]
    NotAnAccount(sutura_domain::identity::UnusableBillingAccount),
    /// `/v1/sql/run` bills no statement to a named payer, so a named one is refused, never dropped.
    #[error("`Sutura-Bill-To` is not read on `/v1/sql/run`; send the statement without it")]
    RawStatement,
    /// More than one `Sutura-Bill-To` line: reading either is choosing which payer to believe, so none
    /// is read, as `Authorization` is.
    #[error("`Sutura-Bill-To` was sent more than once; send it once")]
    Repeated,
}

/// Why a request could not be answered.
///
/// One enum rather than a status code chosen per call site: the status, the code and the sentence
/// come from the variant, so two handlers cannot answer the same situation with different numbers.
#[derive(Debug)]
pub enum Failure {
    /// A credential is required and was absent, malformed or wrong.
    ///
    /// One variant for all three, deliberately: telling a caller which of the three they got wrong
    /// is telling them whether the secret they tried was close.
    Unauthorized,
    /// A bounded token was too large; only byte counts may leave this failure.
    TokenTooLong { found: usize, limit: usize },
    /// The caller is authenticated and was not granted the capability this route needs.
    ///
    /// **`403` and not `401`, and the difference is the whole point.** A `401` says *present a
    /// credential*; this says *the credential you presented is valid and does not carry this*. A
    /// client told `401` re-authenticates and gets the same token back, forever.
    ///
    /// **It names the scope, which is the one place in this module a refusal is deliberately more
    /// informative than the others**, and RFC 6750 section 3.1 is why: `insufficient_scope` is defined
    /// to carry the scope required, because the caller here is a client an operator configured and the
    /// fix is a grant at an authorization server. Without it, a deployment that switched
    /// `security.inbound` on before authoring scopes gets an empty tool list and a `403` with nothing
    /// to act on. The scope strings are `sutura_app::Capability::scope`'s own literals - published, and
    /// the same for every deployment - so this leaks a capability's existence and nothing about *this*
    /// deployment.
    ///
    /// `&'static str` rather than a `String`: the value can only be a capability's own literal, and a
    /// type that could hold caller text is a type somebody reflects caller text through.
    InsufficientScope { required: &'static str },
    /// The capability exists on this surface, but this DEPLOYMENT never turned it on - distinct
    /// from [`Self::InsufficientScope`], where the caller's own credential is what is missing.
    ///
    /// **`403`, the same status, a different code and sentence.** `docs/adr/0013`'s off-by-default
    /// raw SQL tool is the first capability this applies to: a caller told `insufficient_scope`
    /// for a route no scope can turn on would go obtain a grant that could never help. Checked
    /// BEFORE the scope, in `crate::capability::require_capability` - the deployment's own switch
    /// is the reason a caller with every scope this surface issues still cannot reach the route.
    ///
    /// `capability` is the capability's id, and the switch the sentence names is `tools.<id>.enabled`.
    ToolNotEnabled { capability: &'static str },
    /// The request's `Host` is not one this deployment answers.
    ///
    /// **`403`, and no `Host` echoed back**: the value is the caller's own text and the list it was
    /// refused against is this deployment's. An operator reading a client's complaint has something
    /// to act on: `server.allowed_hosts` is the key that admits another name.
    HostNotAllowed,
    /// The body is not a question. Carries a message naming the field.
    ///
    /// **No bare `String` to except any more.** `detail` is [`Detail`], a witness type whose only
    /// constructors - `Detail::of`'s chain walk and the module-private `Detail::from_rejection` -
    /// perform the redaction themselves, so the carve-out this doc used to argue for a `String`
    /// field is gone along with the field. `detail` is not free-form: it is `Detail::of`'s walk of
    /// one `sutura_domain::question::MalformedQuestion`'s cause chain, and that type's own note is
    /// where the property this relies on is stated and asserted - no variant of it, and no link of
    /// any variant's chain, carries the caller's own value. So this holds a rendered sentence about
    /// which field was wrong, never the field's contents. A cause chain that started carrying them
    /// again would reach a caller through here, which is why the assertion lives beside the chain
    /// and not beside this variant.
    NotAQuestion { detail: Detail },
    /// The `Sutura-Bill-To` header could not be used; the cause says why.
    UnusableBillTo { cause: UnusableBillTo },
    /// The body is larger than the configured bound.
    ///
    /// Separate from [`Self::NotAQuestion`] even though both arrive as the same extractor
    /// rejection: a caller who sent something too big has a different thing to fix than one who
    /// sent the wrong shape, and only the status tells them which.
    TooLarge,
    /// Too many requests from this address, too quickly.
    RateLimited,
    /// The request took longer than the configured bound.
    Timeout,
    /// Something on our side went wrong. Carries nothing.
    Internal,
    /// The data system did not answer. Distinguished from [`Self::Internal`] because it is the one
    /// failure that is worth retrying, and a caller cannot tell from a 500.
    Unavailable,
    /// The credential broker did not answer, so nothing could be executed as the asking subject - or
    /// the inbound key set could not be read when a token named a key id it does not hold.
    ///
    /// **Shares the status with [`Self::Unavailable`] and not the code.** Both are worth retrying, and
    /// the two are diagnosed in different places: one is a data system that is unwell and this is the
    /// authorization server the identity path depends on. `docs/adr/0014` states the requirement that
    /// the two stay distinguishable - a caller told the same sentence for both retries an outage that
    /// will clear the same way it retries one that will not.
    ///
    /// Carries nothing. Which issuer this deployment talks to is not the caller's business.
    IdentityUnavailable,
    /// The caller has no account linked at the identity provider a source runs them through.
    ///
    /// **`403`, not `503`**: retrying does not help, and the caller can act - link the account at
    /// the identity provider. It is about the caller's own linking state only.
    IdentityNotLinked,
    /// Every execution slot was taken for the whole admission window, so the question was shed.
    ///
    /// **`503` and not `429`, and the two say different things.** A `429` is "you personally asked
    /// too often", which is a claim about the caller - and the rate limiter already makes it, keyed
    /// on an address. This is "the service has no capacity right now", which is a claim about the
    /// deployment and is true whoever asked. A caller inside their own rate limit can reach this,
    /// and telling them to slow down would be advice they cannot act on.
    ///
    /// Shares the status with [`Self::Unavailable`] and not the code, because the two are retried
    /// the same way and diagnosed differently: one is a data system that is unwell, the other is
    /// this service being full. `code` is what a client branches on, and the pair of them is why
    /// the code exists at all.
    ///
    /// Carries how long to wait, already known: the admission window just spent waiting it out.
    AtCapacity { retry_after_seconds: u64 },
    /// This host would not supply the randomness a request's job-label id is drawn from.
    ///
    /// **A refusal and not an unlabelled answer**: under `shared-service-user` a job runs as the
    /// deployment, and the label is the only thing that joins it to the audit record of who asked.
    NoRandomness,
    /// The route exists and not under this method. `405`, with the methods it does answer.
    ///
    /// Raised only where `crate::capability::governed` names the route under another method; a
    /// route no row names stays [`Self::Internal`]. `allow` is built from the table, never from the
    /// request, so no caller text reaches the header.
    MethodNotAllowed { allow: AllowedMethods },
}

/// The value of an `Allow` header: the methods one route answers, in table order, never empty.
#[derive(Debug)]
pub struct AllowedMethods(String);

impl AllowedMethods {
    pub(crate) fn new(methods: impl IntoIterator<Item = axum::http::Method>) -> Self {
        let mut value = String::new();
        for method in methods {
            if !value.is_empty() {
                value.push_str(", ");
            }
            value.push_str(method.as_str());
        }
        Self(value)
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Failure {
    const fn status(&self) -> axum::http::StatusCode {
        use axum::http::StatusCode;
        match *self {
            Self::Unauthorized | Self::TokenTooLong { .. } => StatusCode::UNAUTHORIZED,
            Self::InsufficientScope { .. } | Self::ToolNotEnabled { .. } | Self::HostNotAllowed | Self::IdentityNotLinked => {
                StatusCode::FORBIDDEN
            }
            Self::NotAQuestion { .. } | Self::UnusableBillTo { .. } => StatusCode::BAD_REQUEST,
            Self::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            Self::Timeout => StatusCode::REQUEST_TIMEOUT,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
            Self::MethodNotAllowed { .. } => StatusCode::METHOD_NOT_ALLOWED,
            Self::Unavailable | Self::IdentityUnavailable | Self::AtCapacity { .. } | Self::NoRandomness => {
                StatusCode::SERVICE_UNAVAILABLE
            }
        }
    }

    /// How many seconds to wait before asking again, where there is an honest answer.
    ///
    /// Only [`Self::AtCapacity`], and only because there the number is already known: it is the
    /// admission window, which the caller just spent waiting out. So the header tells them nothing
    /// about this deployment that they did not measure themselves, which is the test every value
    /// leaving this module has to pass.
    ///
    /// Deliberately absent from [`Self::Unavailable`] and from [`Self::RateLimited`]. Nothing here
    /// knows when a data system will come back, and a number invented for the header would be a
    /// promise; the limiter emits its own quota headers, which are computed from its state rather
    /// than guessed.
    const fn retry_after(&self) -> Option<u64> {
        match *self {
            Self::AtCapacity { retry_after_seconds } => Some(retry_after_seconds),
            Self::Unauthorized
            | Self::TokenTooLong { .. }
            | Self::InsufficientScope { .. }
            | Self::ToolNotEnabled { .. }
            | Self::HostNotAllowed
            | Self::NotAQuestion { .. }
            | Self::UnusableBillTo { .. }
            | Self::TooLarge
            | Self::RateLimited
            | Self::Timeout
            | Self::Internal
            | Self::Unavailable
            | Self::IdentityUnavailable
            | Self::IdentityNotLinked
            | Self::NoRandomness
            | Self::MethodNotAllowed { .. } => None,
        }
    }

    /// The stable machine-readable code. What a client branches on.
    pub(crate) const fn code(&self) -> &'static str {
        self.classification().0
    }

    const fn classification(&self) -> (&'static str, Option<&'static str>) {
        use sutura_app::agent_result::AgentFailure;
        const fn agent_metadata(failure: AgentFailure) -> (&'static str, Option<&'static str>) {
            (failure.code(), Some(failure.retry().code()))
        }
        match *self {
            Self::Unauthorized | Self::TokenTooLong { .. } => ("unauthorized", None),
            Self::InsufficientScope { .. } => ("insufficient_scope", None),
            Self::ToolNotEnabled { .. } => ("tool_not_enabled", None),
            Self::HostNotAllowed => ("host_not_allowed", None),
            Self::NotAQuestion { .. } => ("not_a_question", None),
            Self::UnusableBillTo { .. } => ("unusable_bill_to", None),
            Self::TooLarge => ("too_large", None),
            Self::RateLimited => ("rate_limited", None),
            Self::Timeout => agent_metadata(AgentFailure::Timeout),
            Self::Internal => agent_metadata(AgentFailure::Internal),
            Self::Unavailable => agent_metadata(AgentFailure::Unavailable),
            Self::IdentityUnavailable => agent_metadata(AgentFailure::IdentityUnavailable),
            Self::IdentityNotLinked => agent_metadata(AgentFailure::IdentityNotLinked),
            Self::AtCapacity { .. } => agent_metadata(AgentFailure::AtCapacity),
            Self::NoRandomness => ("no_randomness", None),
            Self::MethodNotAllowed { .. } => ("method_not_allowed", None),
        }
    }

    /// The sentence a caller sees.
    fn detail(&self) -> String {
        match *self {
            Self::Unauthorized => String::from("this service requires a bearer token"),
            Self::TokenTooLong { found, limit } => {
                format!("token is {found} bytes; security.inbound.max_token_bytes is {limit}")
            }
            // The scope, and nothing else about this deployment. See the variant.
            Self::InsufficientScope { required } => {
                format!("your credential does not carry the scope `{required}`, which this operation requires")
            }
            // Named for what it is: obtaining a scope will not help here, and saying
            // `insufficient_scope` would send a caller looking for a grant that does not exist.
            Self::ToolNotEnabled { capability } => {
                format!(
                    "`{capability}` is not enabled on this deployment. The operator turns it on with \
                     `tools.{capability}.enabled`."
                )
            }
            Self::HostNotAllowed => String::from("this deployment does not answer this Host"),
            Self::NotAQuestion { ref detail } => detail.to_string(),
            Self::UnusableBillTo { ref cause } => cause.to_string(),
            Self::TooLarge => String::from("the body is larger than this service will read"),
            Self::RateLimited => String::from("too many requests; slow down and retry"),
            Self::Timeout => String::from("the request exceeded this service's time bound"),
            // Fixed text. See the module documentation: the real detail is in the log.
            Self::Internal => String::from("this request could not be completed"),
            Self::Unavailable => String::from("the data system did not answer"),
            // Named for what it is without naming which issuer, and worth retrying - which is the one
            // thing a caller can act on and the reason it is not folded into the line above.
            Self::IdentityUnavailable => String::from("the identity provider this deployment depends on did not answer; retry"),
            Self::IdentityNotLinked => String::from(
                "your account is not linked at the identity provider this source runs you through; link it, then retry",
            ),
            // No numbers. How many questions this deployment runs at once is its sizing, and a
            // caller who is being shed has no use for it - what they need is whether to retry,
            // which the status and `Retry-After` say.
            Self::AtCapacity { .. } => String::from("this service is at capacity; no question could be started in time. Retry"),
            Self::NoRandomness => String::from("this service could not draw an id for the request, so it ran nothing; retry"),
            Self::MethodNotAllowed { ref allow } => format!("this route answers only: {}", allow.0),
        }
    }

    /// Inbound verification has not started an agent operation, so retain its protocol body.
    pub(crate) fn inbound_identity_unavailable() -> Response {
        let failure = Self::IdentityUnavailable;
        let mut body = failure.body();
        body.retry = None;
        failure.respond(body)
    }

    fn respond(self, body: ProblemBody) -> Response {
        let outcome = crate::metrics::QuestionOutcome::failed(&self);
        let status = self.status();
        let body = axum::Json(body);
        let mut response = match (self.retry_after(), &self) {
            (Some(seconds), _) => (status, [(axum::http::header::RETRY_AFTER, seconds.to_string())], body).into_response(),
            (None, Self::MethodNotAllowed { allow }) => {
                (status, [(axum::http::header::ALLOW, allow.0.as_str())], body).into_response()
            }
            (None, _) => (status, body).into_response(),
        };
        response.extensions_mut().insert(outcome);
        response
    }

    /// The body, as a value a test can assert on without parsing a response.
    fn body(&self) -> ProblemBody {
        let (code, retry) = self.classification();
        ProblemBody {
            code,
            status: self.status().as_u16(),
            detail: self.detail(),
            retry,
        }
    }
}

/// The failure body.
///
/// Retry guidance is present for shared agent failures; protocol failures omit it.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[schema(as = ApiProblem)]
pub struct ProblemBody {
    /// A stable code, the same across every deployment and every version of this service.
    #[schema(example = "unauthorized")]
    code: &'static str,
    /// The HTTP status, repeated in the body so a client that logged only the body still has it.
    #[schema(example = 401)]
    status: u16,
    /// A sentence for a person. May name the configured token-byte bound, but never token material.
    detail: String,
    /// What an agent can safely do next, when applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    retry: Option<&'static str>,
}

impl ProblemBody {
    #[inline]
    pub const fn code(&self) -> &'static str {
        self.code
    }
}

impl IntoResponse for Failure {
    /// One body shape for every failure, plus a `Retry-After` where there is an honest number.
    ///
    /// Two arms rather than an always-present header with a sentinel value: `Retry-After: 0` is a
    /// promise that the next request will be answered, and a header that is sometimes a guess is
    /// worse than one that is sometimes absent.
    fn into_response(self) -> Response {
        let body = self.body();
        self.respond(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{Detail, Failure};

    #[test]
    fn an_internal_failure_says_nothing_about_the_deployment() {
        // The security property of this module. An internal error's text is a path, a table name or
        // a driver message, and any of those handed to a caller describes the deployment.
        let body = Failure::Internal.body();
        assert_eq!(body.code(), "internal");
        let rendered = serde_json::to_string(&body).expect("the body serializes");
        assert_eq!(
            rendered,
            r#"{"code":"internal","status":500,"detail":"this request could not be completed","retry":"unspecified"}"#
        );
    }

    #[test]
    fn an_unauthorized_failure_does_not_say_which_part_was_wrong() {
        // Absent, malformed and wrong are one variant on purpose: distinguishing them tells a
        // caller whether the secret they tried was close.
        assert_eq!(Failure::Unauthorized.body().code(), "unauthorized");
        assert_eq!(Failure::Unauthorized.status().as_u16(), 401);
    }

    #[test]
    fn every_failure_has_a_distinct_code_and_a_status_that_matches_its_kind() {
        let failures = [
            Failure::Unauthorized,
            Failure::InsufficientScope {
                required: "sutura:metrics.ask",
            },
            Failure::ToolNotEnabled {
                capability: "sutura:sql.run",
            },
            Failure::HostNotAllowed,
            Failure::NotAQuestion {
                detail: Detail(String::from("`grain` is not a grain")),
            },
            Failure::TooLarge,
            Failure::RateLimited,
            Failure::Timeout,
            Failure::Internal,
            Failure::Unavailable,
            Failure::IdentityUnavailable,
            Failure::AtCapacity { retry_after_seconds: 5 },
            Failure::NoRandomness,
        ];
        let mut codes: Vec<&str> = failures.iter().map(Failure::code).collect();
        let count = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), count, "two failures share a code");
        for failure in &failures {
            // A failure that came back as a success status would be reported as an answer by every
            // client library there is.
            assert!(failure.status().is_client_error() || failure.status().is_server_error());
            assert_eq!(failure.body().status, failure.status().as_u16());
        }
    }

    #[test]
    fn being_full_and_a_data_system_being_down_share_a_status_and_not_a_code() {
        // Both are `503` and both are worth retrying, which is why the status is the same. They are
        // diagnosed in completely different places, which is why the code is not: one is this
        // service having no capacity, the other is a data system that did not answer, and a client
        // - or an operator reading a dashboard - branches on the code.
        let full = Failure::AtCapacity { retry_after_seconds: 5 };
        assert_eq!(full.status(), Failure::Unavailable.status());
        assert_ne!(full.code(), Failure::Unavailable.code());
        assert_eq!(full.code(), "at_capacity");
        // And the sentence carries no number: how many questions this deployment runs at once is
        // its sizing.
        let detail = full.detail();
        assert!(!detail.contains(|c: char| c.is_ascii_digit()), "{detail}");
    }

    #[test]
    fn only_a_shed_request_carries_a_retry_after_and_it_is_the_window_the_caller_already_waited() {
        // The rule for this header: a number that is already known, or no header. Anything else is
        // a promise about when a data system will come back, which nothing here knows.
        assert_eq!(Failure::AtCapacity { retry_after_seconds: 5 }.retry_after(), Some(5));
        for quiet in [
            Failure::Unauthorized,
            Failure::InsufficientScope {
                required: "sutura:metrics.ask",
            },
            Failure::ToolNotEnabled {
                capability: "sutura:sql.run",
            },
            Failure::HostNotAllowed,
            Failure::TooLarge,
            Failure::RateLimited,
            Failure::Timeout,
            Failure::Internal,
            Failure::Unavailable,
            Failure::IdentityUnavailable,
        ] {
            assert_eq!(quiet.retry_after(), None, "{quiet:?} invented a retry hint");
        }
    }

    #[test]
    fn a_caller_with_no_linked_account_is_a_403_identity_not_linked() {
        let not_linked = Failure::IdentityNotLinked;
        assert_eq!(not_linked.status(), axum::http::StatusCode::FORBIDDEN);
        assert_eq!(not_linked.code(), "identity_not_linked");
    }

    #[test]
    fn an_identity_provider_outage_is_not_reported_as_a_data_system_outage() {
        // `docs/adr/0014` states this as a requirement rather than a nicety: the identity path is a
        // hard runtime dependency once a broker exchanges anything, and a caller told "the data
        // system did not answer" for an authorization-server outage retries the same way and
        // diagnoses the wrong dependency. Same status, because both clear on their own; different
        // code, because a client and a dashboard branch on the code.
        let identity = Failure::IdentityUnavailable;
        assert_eq!(identity.status(), Failure::Unavailable.status());
        assert_ne!(identity.code(), Failure::Unavailable.code());
        assert_eq!(identity.code(), "identity_unavailable");
        let detail = identity.detail();
        assert_ne!(detail, Failure::Unavailable.detail(), "two causes, two sentences");
        // And it names no issuer: which authorization server this deployment talks to is not the
        // caller's business, the same way `Internal` carries no path.
        assert!(!detail.contains("http"), "{detail}");
    }

    /// An authenticated caller without a grant is told which scope, and told it with a `403`.
    ///
    /// Three properties, and each is a decision rather than a detail: the status says *your
    /// credential is valid and does not carry this* rather than *present a credential*; the code is
    /// RFC 6750's own name for it; and the sentence carries the scope, which is the one thing an
    /// operator can act on. A `401` here would have a client re-authenticate forever, and a `403` with
    /// no scope named would have an operator guessing at their authorization server.
    #[test]
    fn an_authenticated_caller_without_the_scope_is_told_which_scope_and_told_it_with_a_403() {
        let failure = Failure::InsufficientScope {
            required: sutura_app::Capability::AskMetric.scope(),
        };
        assert_eq!(failure.status().as_u16(), 403);
        assert_eq!(failure.code(), "insufficient_scope");
        assert!(failure.detail().contains("sutura:metrics.ask"), "{}", failure.detail());
        // And it is not the same answer as a missing credential, in either half.
        assert_ne!(failure.status(), Failure::Unauthorized.status());
        assert_ne!(failure.code(), Failure::Unauthorized.code());
    }

    /// `#666`'s review, finding 2: a deployment switch and a missing scope are two different
    /// reasons a capability is unreachable, and telling a caller `insufficient_scope` for the
    /// first sends them to obtain a grant that will never help.
    #[test]
    fn a_deployment_switch_being_off_is_not_reported_as_a_missing_scope() {
        let off = Failure::ToolNotEnabled {
            capability: sutura_app::Capability::RunSql.id(),
        };
        assert_eq!(
            off.status(),
            Failure::InsufficientScope { required: "x" }.status(),
            "same 403"
        );
        assert_ne!(off.code(), Failure::InsufficientScope { required: "x" }.code());
        assert_eq!(off.code(), "tool_not_enabled");
        // The id and the switch, never the scope: nothing here reads as "go get a scope". The same
        // sentence as `/mcp` and stdio answer with, which `sutura-mcp`'s `not_enabled` writes itself.
        assert_eq!(
            off.detail(),
            "`run_sql` is not enabled on this deployment. The operator turns it on with `tools.run_sql.enabled`."
        );
    }

    #[test]
    fn a_malformed_question_carries_the_message_that_names_the_field() {
        // The one variant that reflects text, and the text is about the caller's own request.
        let failure = Failure::NotAQuestion {
            detail: Detail(String::from("`grain` is not one of: day, week, month, quarter, year")),
        };
        assert!(failure.detail().contains("grain"), "{}", failure.detail());
    }
}
