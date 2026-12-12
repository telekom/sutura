//! A refused question, on the wire: the status it comes back as, the code a client branches on, and
//! the sentence a person reads.
//!
//! # A refusal is not a `200`
//!
//! It was, and the argument for that is worth restating before it is taken apart, because it was not
//! a silly one: `ToolOutcome::Refusal` is a domain *result* rather than an `Err`, and a `4xx` was
//! said to invite a client library to retry - retrying a governance decision until it succeeds being
//! exactly the behaviour a refusal exists to prevent. The invariant is real and is untouched here.
//! The status conclusion drawn from it was wrong twice over.
//!
//! **The retry premise does not hold in general, and one refusal is now the documented exception.**
//! Nothing mainstream retries a `4xx` by default; the statuses retried by convention are `429` and
//! `408`. At the time this module was written no refusal mapped to either - **`docs/adr/0030`
//! amends that**: `RefusalReason::BudgetExhausted` is `429`, precisely because it is the one refusal
//! here that self-heals - the same question, asked again after the window this replica tracks
//! resets, is a different answer, which is what a `429`'s retry convention states and no other
//! variant here can. Checked against the current documentation rather than asserted:
//!
//! * `urllib3.util.Retry` - what `requests` mounts through its `HTTPAdapter` - drives status-based
//!   retries from `status_forcelist`, "a set of integer HTTP status codes that we should force a
//!   retry on", and documents its default as "By default, this is disabled with `None`." So no
//!   status is retried until somebody names one.
//! * `reqwest` 0.13's `retry` module documents its default policy as "to only retry requests where
//!   an error or low-level protocol NACK is encountered that is known to be safe to retry" - a
//!   transport condition, not a response status.
//! * `axios` retries nothing on its own. `axios-retry`, the plugin that adds it, defaults
//!   `retryCondition` to `isNetworkOrIdempotentRequestError`, documented as: "By default, it retries
//!   if it is a network error or a 5xx error on an idempotent request (GET, HEAD, OPTIONS, PUT or
//!   DELETE)."
//!
//! Go's `net/http` reference documents no status-driven retry anywhere in `Client`, `Transport` or
//! `RoundTripper`. 12 refusal reasons land on `422` below, documented the other way round from the
//! premise: "Clients that receive a `422` response should expect that repeating the request
//! without modification will fail with the same error."
//!
//! **And the `200` cost something the argument never priced.** A governance refusal that comes back
//! `200` is indistinguishable from an answer to everything that reads a status and not a body: an
//! ingress log, a dashboard, an error-rate alert, a client's `raise_for_status()`, a generated
//! client whose success branch is `2xx`. A deployment refusing every question looks perfectly
//! healthy. The refusal was legible only to code written against this specific envelope, which is
//! the one reader that did not need convincing.
//!
//! So a refusal now carries all three: a status, the machine-readable `code` it always had, and the
//! sentence. The body is unchanged apart from the status being repeated inside it.
//!
//! # The statuses, and why each one
//!
//! One exhaustive match, no wildcard arm. A refusal variant added to the domain fails to compile
//! here until somebody decides what it is on the wire - the same mechanism that already stops a new
//! governance outcome from reaching a caller as an unnamed one.
//!
//! Three statuses are shared by more than one variant, and that is deliberate rather than a
//! shortage: the status is what a monitor counts and the `code` is what a client branches on, so the
//! grouping is by *what the caller should do*, not one number per variant. [`crate::problem`]
//! already takes the same position where `unavailable` and `at_capacity` share `503`.

use axum::http::StatusCode;
use sutura_domain::query::{RefusalReason, ResultBound};

mod sentences;

use sentences::{
    address_outside_domains, credential_unavailable, dimension_not_conformed, resources_exhausted, too_many_legs,
    too_many_lookup_legs,
};

use super::RefusalBody;
use link::link_type_mismatch;

/// The status, the code and the sentence for one refusal.
///
/// **The `code` is the domain's, decided once by [`RefusalReason::code`] and read by every
/// transport**, so the two surfaces cannot drift apart - see that method for the argument. What is
/// still this transport's own is the status and the sentence.
///
/// **The match is exhaustive with no wildcard arm, deliberately**, and it decides the status and
/// the sentence together rather than in two matches that could drift apart. A refusal variant added
/// to the domain fails to compile here until it is given a status and a sentence - and it fails to
/// compile in [`RefusalReason::code`] until it is given a code.
// Kept as one match so a new refusal cannot be given a status without a sentence: splitting the two
// by concern is the exact drift this function exists to forbid.
pub(crate) fn refused(reason: &RefusalReason) -> (StatusCode, RefusalBody) {
    // The code is the domain's, read once - this transport spells no `code` of its own, so it
    // cannot drift from the agent surface. The match below decides the status and the sentence only.
    let code = reason.code();
    let (status, detail) = match *reason {
        RefusalReason::MetadataOnlyModel { ref metric } => sentences::metadata_only_model(metric),
        // 404. The name does not resolve in this snapshot, which is the plainest thing a status can
        // say. `definition_version` on an answer is what makes "in this snapshot" the honest
        // qualifier: the same name against a later bundle is a different question.
        RefusalReason::MetricUnknown { ref metric } => (
            StatusCode::NOT_FOUND,
            format!("this catalog defines no metric called `{metric}`"),
        ),
        // 422, the same pair that governs the dimension count. Named so the caller can act on the
        // number without a second request: the sentence carries what they asked for and the bound.
        RefusalReason::TooManyMetrics { requested, limit } => (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{requested} metrics were asked for and the maximum is {limit}"),
        ),
        // 422, with `TooManyMetrics`: every metric exists and the request is
        // well formed, and a dimension that does not end on the same model and column for each cannot serve both.
        RefusalReason::DimensionNotConformed {
            ref dimension,
            ref first,
            ref other,
        } => (
            StatusCode::UNPROCESSABLE_ENTITY,
            dimension_not_conformed(dimension, first, other),
        ),
        // 422. Well formed, and not a question: the caller believes something about the second
        // occurrence that we do not, which is why the domain refuses rather than deduplicating.
        RefusalReason::DuplicateMetricName { ref metric } => {
            (StatusCode::UNPROCESSABLE_ENTITY, format!("`{metric}` appears more than once"))
        }
        // 422. The metric exists, the request is well formed, and the grain asked for is one nobody
        // rendered - so the content is understood and cannot be processed, which is what 422 is for.
        // Not 404: the metric IS there, and a caller told the name was not found would go looking
        // for the wrong mistake.
        RefusalReason::GrainNotSupported { ref metric, grain } => (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("`{metric}` is not defined at `{grain}` grain"),
        ),
        // 403 for all three dimension refusals. Each is the catalog's answer to "may this be asked
        // of this metric" - the declared dimension set, the filterable flag, the value allowlist -
        // so 403's "understood the request but refuses to fulfill it" is the right sense, and
        // grouping them is what lets a monitor count attempts to ask outside the catalog as one
        // number.
        //
        // **The 403 is NOT a statement about the caller's credential**, and this surface has no
        // per-caller identity to make one with - see the crate documentation. No token widens a
        // metric's dimension set, which is why each sentence below names the dimension and the
        // metric: a caller must not read this as "go and get a better token".
        //
        // `DimensionNotPermitted` is the one of the three that could be argued to 422 instead - the
        // domain calls it "a name that does not resolve" - and it stays here because what it is
        // checked against is the metric's DECLARED dimension set, which is the same catalog
        // statement the other two read at finer grain. `docs/adr/0005` records the argument.
        RefusalReason::DimensionNotPermitted {
            ref metric,
            ref dimension,
        } => (
            StatusCode::FORBIDDEN,
            format!("`{metric}` does not declare a dimension called `{dimension}`"),
        ),
        RefusalReason::DimensionNotFilterable {
            ref metric,
            ref dimension,
        } => (
            StatusCode::FORBIDDEN,
            format!("`{dimension}` can be grouped by on `{metric}` but not filtered on"),
        ),
        RefusalReason::DimensionValueNotAllowed {
            ref metric,
            ref dimension,
        } => (
            StatusCode::FORBIDDEN,
            // The value is deliberately absent. See [`RefusalBody`].
            format!("that value is not one `{metric}` declares for `{dimension}`"),
        ),
        // 422. Well formed, and not a question: the caller believes something about the second
        // occurrence that we do not, which is why the domain refuses rather than deduplicating.
        RefusalReason::DuplicateDimension { ref dimension } => (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("`{dimension}` appears more than once"),
        ),
        // 422, and the caller can act on it without a second request to discover the number: the
        // sentence carries what they asked for and the bound.
        RefusalReason::TooManyDimensions { requested, limit } => (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{requested} group-by keys were asked for and the maximum is {limit}"),
        ),
        RefusalReason::TooManyFilters { requested, limit } => (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{requested} filters were asked for and the maximum is {limit}"),
        ),
        // 422. The range parsed and both endpoints are real dates, so this is not a `400`; it is the
        // availability boundary, and the answer to a well formed question is no.
        RefusalReason::TimeRangeTooLong { days, limit } => (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("the period spans {days} days and the maximum is {limit}"),
        ),
        // 413, and this is the one status here that is arguably wrong by the letter of the spec: 413
        // is defined over the *request* content - "the request entity was larger than limits defined
        // by server" - and what is too large here is the answer. It is used anyway, and the
        // objection is recorded rather than hidden: 413 is the status a person reading a dashboard
        // reads as "too large", which is exactly what this refusal has to be unmistakable about.
        // `code` is what disambiguates it from the body-limit `413` on this same route, and the two
        // bodies differ in shape as well - this one carries `outcome`. `docs/adr/0005` has the rest.
        //
        // No row count in the sentence, because there is none to give: the plan asks for one row
        // past the cap and stops, so what is known is "more than this". What the sentence carries
        // instead is that nothing was truncated to fit - a partial total under a certified name is
        // the failure this refusal exists to prevent - the cap itself, and the two things a caller
        // can narrow.
        //
        // **One status and one code for both bounds.** They are what a client branches on, and *too
        // much data* is one thing to branch on: the remedy is the same narrowing whichever side
        // measured it, and a second code would make an operator configure a dashboard for two
        // answers to one question. What differs is what can honestly be SAID, and that is
        // [`too_much_data`]'s own exhaustive match.
        //
        // **Never `503`.** The volume bound is the defect this arm was widened for: a result over
        // the data system's reply bound used to arrive as `ServiceError::Warehouse` and leave as
        // `503`, which is what a dead data system looks like - so a caller was told to retry against
        // a bound that returns the same reply.
        RefusalReason::ResultTooLarge { bound } => (StatusCode::PAYLOAD_TOO_LARGE, too_much_data(bound)),
        // 422, and choosing it is the whole point of this variant existing. Exhaustion used to reach
        // a caller as `503 unavailable` out of `ServiceError::Warehouse` - the same status a data
        // system that is down produces - so a caller was told to retry against a configured bound
        // that fires again in exactly the same place. 422 is the status whose own definition says
        // otherwise: "Clients that receive a 422 response should expect that repeating the request
        // without modification will fail with the same error", which is precisely true here.
        //
        // Not 503: the service is well, and the number that refused is one an operator wrote down.
        // Not 413, which this route already uses for a body over the limit and for `result_too_large`
        // - and what was too large here is neither the request nor the answer, it is the memory the
        // engine would have had to reserve on the way to one. Not 507 `Insufficient Storage`, which
        // is a 5xx and reads as the server's fault to every client that branches on the class.
        //
        // The sentence names the ceiling because that is a configured number and safe to hand back,
        // and names nothing about what the question demanded - see the domain variant for why.
        RefusalReason::ResourcesExhausted { ceiling_bytes } => {
            (StatusCode::UNPROCESSABLE_ENTITY, resources_exhausted(ceiling_bytes))
        }
        // 409. A question needing more lookup legs than the cap is answerable in principle and this
        // deployment will not answer it: each leg's source is a separate identity to satisfy, and a
        // plan that runs partly as somebody else is the failure the whole design is arranged against.
        // Up to the cap is served - that is what the status does NOT say.
        RefusalReason::PlanNeedsTooManyLookupLegs { legs, limit } => (StatusCode::CONFLICT, too_many_lookup_legs(legs, limit)),
        // 409. A question reading more data systems than one answer may is answerable in principle and
        // this deployment will not answer it: each data system is a separate identity to satisfy.
        RefusalReason::PlanSpansTooManySources { sources, limit } => (
            StatusCode::CONFLICT,
            format!("answering this would read from {sources} data systems, and one answer reads from {limit} at most"),
        ),
        // 409, with `PlanNeedsTooManyLookupLegs`: answerable in principle, and this deployment will not
        // run that many queries for one question.
        RefusalReason::QuestionNeedsTooManyLegs { legs, limit } => (StatusCode::CONFLICT, too_many_legs(legs, limit)),
        // A question that would need federation execution this deployment cannot do yet, a link shape
        // the combiner does not express, a measure that cannot recombine, an ill-formed federated
        // answer, or two tables sharing an identifier - all 409, because none of them is a data system
        // being down and a caller must not retry any of them as an outage. Each sentence is built by
        // its own small function below `refused` - split out once that match grew over
        // `clippy::too_many_lines`.
        RefusalReason::FederationNotExecutable => (StatusCode::CONFLICT, federation_not_executable()),
        RefusalReason::FederationLinkTypeMismatch {
            ref relationship,
            fact_type: ref fact,
            lookup_type: ref lookup,
        } => (StatusCode::CONFLICT, link_type_mismatch(relationship, fact, lookup)),
        RefusalReason::FederatedAnswerNotWellFormed { .. } => (StatusCode::CONFLICT, federated_answer_not_well_formed()),
        RefusalReason::PlanTablesShareAnIdentifier { .. } => (StatusCode::CONFLICT, plan_tables_share_an_identifier()),
        // 503, and with `WorkersNotReady` and `NodeLost` a refusal a caller may reasonably retry. It is
        // the variant an identity failure will use, and today it is raised by a name comparison -
        // the plan's data system against the adapter this process opened - so today's cause is a
        // deployment wired wrong rather than one that is briefly unwell. The status is still the
        // honest one for the variant's meaning, and the sentence is what an operator reads.
        //
        // **No `Retry-After`.** Nothing here knows when a data system comes back, and
        // `Failure::retry_after` already sets the rule for this surface: a number that is already
        // known, or no header, because a guess is a promise. `Failure::Unavailable` - the same
        // situation reached from the failure side - carries none for the same reason, and a refusal
        // that invented one would make the two disagree.
        RefusalReason::SourceUnavailable { ref source } => (
            StatusCode::SERVICE_UNAVAILABLE,
            format!("`{source}` could not be reached as the calling subject"),
        ),
        // 403, and this is the refusal that AMENDED `docs/adr/0005`'s note - "the 403s are not a
        // statement about a credential" - stop being true. It is one, so the sentence must not send
        // the caller looking for a better token FOR THIS SERVICE: what is missing is a grant at the
        // data system, and presenting a different bearer here changes nothing. Retrying is pointless
        // and the sentence says so, because the alternative reading of a 403 is "authenticate
        // harder".
        //
        // It names the source and nothing about which grant. Which permission a subject lacks is the
        // data system's to say; guessing it here would be this deployment holding a second opinion
        // about somebody else's authorization, and it would tell a caller something about a data
        // system they were just refused access to.
        RefusalReason::CredentialUnavailable { ref source } => (StatusCode::FORBIDDEN, credential_unavailable(source)),
        // 403, the status `CredentialUnavailable` gets: who the caller is decides it, and no
        // narrower question changes the address their identity provider sends.
        RefusalReason::AddressOutsideDomains { ref source } => (StatusCode::FORBIDDEN, address_outside_domains(source)),
        // 403, and this is the DATA SYSTEM itself refusing the executed statement at the
        // identity/authorization level - the query-time sibling of the boot-time
        // `preflight_was_refused` split. It used to reach here as `ServiceError::Warehouse` and
        // leave as `503`, the status a dead data system produces, so a caller was told to retry an
        // authorization decision that refuses again at the same place. 403 is *understood, refused*
        // - the data system answered, and answered no about who is asking - and it is not a status
        // a client retries.
        //
        // The sentence names the source and nothing about which permission or which identity: both
        // are that data system's to say, and echoing them would publish its authorization decision
        // into a log, a UI and an agent's context.
        RefusalReason::SourceRefused { ref source } => (
            StatusCode::FORBIDDEN,
            format!(
                "the data system `{source}` refused this question: the identity it would run as is \
                 not permitted to ask it. That is an authorization decision at that data system, not \
                 an outage, and asking the same question again returns this same refusal; the fix \
                 is a grant there, not another attempt"
            ),
        ),
        RefusalReason::BillToNotAllowed { ref source } => (StatusCode::FORBIDDEN, payer::not_billed(source)),
        RefusalReason::NoBillingProject { ref source } => (StatusCode::FORBIDDEN, payer::undecided(source)),
        // 422, for `ResourcesExhausted`'s exact reason: this used to be a data-system failure and
        // leave as a retryable `503`, and a deadline is a configured bound the deployment decided
        // and the data system enforced - something WAS judged. Retrying spends the whole budget at
        // the data system again, and on a networked adapter bills again; 422's own definition -
        // "repeating the request without modification will fail with the same error" - is what is
        // true here, load permitting. `docs/adr/0029` argues both directions once.
        //
        // The sentence names the configured budget and nothing about how long the question would
        // have taken, which nobody knows, and nothing about which leg spent it if this was a
        // federated answer - see the domain variant for why.
        RefusalReason::DeadlineExceeded { budget_seconds } => (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "this deployment stopped the question after {budget_seconds} seconds, its configured \
                 budget for one answer; narrow the period, group by fewer dimensions or add a filter \
                 and ask again. Retrying it unchanged returns this same refusal"
            ),
        ),
        // 429, and `docs/adr/0030` argues why this is the first refusal on this surface where that
        // status is honest rather than borrowed: every other refusal is permanent - the same
        // question refused now is refused again on an identical retry - and this one is not. The
        // same question, asked again once this replica's window resets, is answered.
        //
        // Not 422 (`ResourcesExhausted`, `DeadlineExceeded`): their own rule is "narrowing helps and
        // repeating does not", and narrowing a question that already fits the metric and the range
        // does not raise its own price. Not 403 (`CredentialUnavailable`, `SourceRefused`): those
        // grants do not reappear on a timer, and sharing their status would teach a caller that a
        // `403` from this service sometimes means "come back later" - spending the meaning those two
        // rows exist to keep.
        //
        // The sentence names the ceiling's own reset, in seconds - the same number `Retry-After`
        // carries, computed once and read by both (see `crate::wire::refusal::retry_after`) - and
        // nothing about how much was asked for: the ceiling is about spend already made, not this
        // question's shape, so no number here would tell a caller anything to narrow.
        RefusalReason::BudgetExhausted { reset_after_seconds } => (
            StatusCode::TOO_MANY_REQUESTS,
            format!(
                "this replica's per-subject spend ceiling is exhausted for the current window; \
                 asking again now returns this same refusal. It resets in {reset_after_seconds} \
                 seconds, after which the same question is usually answered rather than refused - \
                 unless this question's own estimate is itself over the ceiling, in which case it \
                 is refused every window and narrowing it is the only remedy, because the ceiling \
                 is otherwise about spend already made rather than about this question's shape"
            ),
        ),
        // 422, `ResourcesExhausted`'s reason applied to a row ceiling rather than a byte one: the
        // number that fired is one an operator wrote down, retrying unchanged returns this same
        // refusal, and the remedy is either narrowing the question or the operator raising the
        // ceiling - never a retry against a bound that returns the same reply.
        RefusalReason::TopOverUncertifiedRows { ceiling } => (
            StatusCode::UNPROCESSABLE_ENTITY,
            format!(
                "this question asks for a ranked, bounded result over two data systems, and the \
                 combined set before ranking already reached this deployment's ceiling of {ceiling} \
                 rows; the top rows of that set are not the top rows of the dimension. Narrow the \
                 range, add a filter, or ask the deployment's operator to raise this ceiling"
            ),
        ),
        // 409, the same status `FederationNotExecutable` and `PlanTablesShareAnIdentifier` use for
        // the same reason: the question is well formed and this deployment cannot express it as one
        // statement yet, which is a conflict between what was asked and what the plan stage builds
        // rather than a data system being down. Retrying it unchanged returns this same refusal.
        RefusalReason::CrossModelRatioWithoutSharedCalendar { ref metric, ref model } => (
            StatusCode::CONFLICT,
            format!(
                "`{metric}` measures a ratio side on model `{model}`, and the metric declares no \
                 shared calendar, so both facts cannot be bucketed through the same time dimension; \
                 ask a metric whose measure reads one model, or report it to a person"
            ),
        ),
        // 422, not 409: the question is understood and a different grouping answers it - the
        // file's own rule for a status is what the caller should do, and that is to regroup.
        RefusalReason::CrossModelRatioWithoutSharedDimension { ref metric, ref model } => {
            (StatusCode::UNPROCESSABLE_ENTITY, without_shared_dimension(metric, model))
        }
        // 409: which relationship serves a lookup leg is the catalog's to say, and a caller can
        // only leave dimensions out.
        RefusalReason::CrossModelRatioLinkAmbiguous { ref metric, ref model } => (StatusCode::CONFLICT, ambiguous(metric, model)),
        // 403: a remote leg this node will not certify or will not run at all is the same shape as
        // `SourceRefused` - this node answered, and answered no - never reached over this surface,
        // because `Capability::RunRemoteLeg` is removed from this surface's served tool set. Kept
        // exhaustive anyway, so a cross-crate `RefusalReason` match cannot drift silently.
        RefusalReason::RemoteLegNotCertified { ref source } => (
            StatusCode::FORBIDDEN,
            format!(
                "this node does not certify or does not run a remote leg through `{source}`; this is \
                 not an outage and asking the same leg again returns this same refusal"
            ),
        ),
        // 503, like `SourceUnavailable`, and as worth a retry: a pool that is starting has nodes a
        // moment later. No `Retry-After`, because nothing here knows when.
        RefusalReason::WorkersNotReady { wanted, ready } => (
            StatusCode::SERVICE_UNAVAILABLE,
            format!(
                "this question needed {wanted} other nodes to answer and {ready} were ready in time; asking again \
                 shortly may succeed"
            ),
        ),
        // 503 and worth a retry too: asked again, the question is planned across the nodes there then.
        RefusalReason::NodeLost => (
            StatusCode::SERVICE_UNAVAILABLE,
            String::from("a node this question was planned across could not be reached while it ran; asking again may succeed"),
        ),
    };
    (
        status,
        RefusalBody {
            code,
            status: status.as_u16(),
            detail,
        },
    )
}

// The sentences for the federation/plan-shape 409 group above, one function each - split out
// of [`refused`] once that match grew over `clippy::too_many_lines`. Each is well formed and
// cannot be expressed as one statement yet, which is a conflict between what was asked and what
// this deployment can build rather than a data system being down, so none of them is worth retrying
// as an outage.

fn federation_not_executable() -> String {
    String::from("this deployment has no adapter that can execute one half of a question spanning two data systems")
}

/// Narrowable: a different grouping answers it.
fn without_shared_dimension(metric: &sutura_domain::model::MetricName, model: &sutura_domain::model::ModelName) -> String {
    format!(
        "`{metric}` measures a ratio over two fact models, and this question does not group only by a \
         dimension both `{metric}`'s model and `{model}` link to; group by such a dimension, and by \
         nothing else"
    )
}

/// `CrossModelRatioLinkAmbiguous`: the catalog decides which relationship serves which leg, and a
/// caller can only ask for fewer dimensions from one remote model.
fn ambiguous(metric: &sutura_domain::model::MetricName, model: &sutura_domain::model::ModelName) -> String {
    format!(
        "`{metric}` measures a ratio over two fact models, and `{model}` does not declare exactly one \
         relationship for each lookup leg this question reads; ask for fewer dimensions from one \
         remote model, or report it to a person"
    )
}

/// D19 + A4's own reason: a non-finite ratio or an ambiguous join is the SAME plan against the
/// SAME rows failing again, which is what 409 says and what the `503` this used to leave as -
/// "worth retrying" - does not. Carries no cell: see `FederatedAnswerRefusal`'s own note on why a
/// join key or a float value never reaches this far.
fn federated_answer_not_well_formed() -> String {
    String::from(
        "answering this across two data systems hit a division by zero, a join key that matched \
         more than one row, a join key that can never match because the two data systems \
         store it as two different types, or a join key value that cannot be read as the kind \
         the catalog declares for it; asking again unchanged returns this same refusal. Ask \
         the same metric without the dimension on the second data system, or report it to a \
         person",
    )
}

/// The same reasoning `PlanNeedsTooManyLookupLegs` uses: the question is well formed, the metric
/// permits it, and this deployment cannot express it as one statement. That is a conflict between
/// what was asked and how the tables it reads are named.
///
/// D7: the sentence names NEITHER the identifier NOR either path. A schema identifier reaching
/// this surface reaches an agent's own context exactly as a table name in the generated prompt
/// would - `sutura_app::prompt`'s own rule - and this refusal is a TOOL OUTPUT an agent reads, not
/// the prompt itself, so the same rule applies here even though the identifier is only the bare
/// table name and not a project or dataset path. It says what else to try, because unlike the
/// two-source refusal there usually IS another question: a dimension that needs no join is still
/// answered.
fn plan_tables_share_an_identifier() -> String {
    String::from(
        "answering this would read two different tables that answer to one identifier, and one \
         statement cannot tell them apart; ask for a dimension that does not need that join, or \
         report it to a person",
    )
}

/// How long until a refusal's own window makes the same question answerable again, where that is a
/// fact this replica can name rather than a guess.
///
/// **[`RefusalReason::BudgetExhausted`] only**, for the reason `crate::problem::Failure::retry_after`
/// already states for its own one case: a number invented for this header is a promise, and nothing
/// else on this surface knows when its own answer changes. Read by [`crate::wire::Outcome`], which is
/// the one place a header is attached to a refusal.
pub(crate) const fn retry_after(reason: &RefusalReason) -> Option<u64> {
    match *reason {
        RefusalReason::BudgetExhausted { reset_after_seconds } => Some(reset_after_seconds),
        RefusalReason::MetricUnknown { .. }
        | RefusalReason::MetadataOnlyModel { .. }
        | RefusalReason::TooManyMetrics { .. }
        | RefusalReason::DimensionNotConformed { .. }
        | RefusalReason::QuestionNeedsTooManyLegs { .. }
        | RefusalReason::DuplicateMetricName { .. }
        | RefusalReason::GrainNotSupported { .. }
        | RefusalReason::DimensionNotPermitted { .. }
        | RefusalReason::DimensionNotFilterable { .. }
        | RefusalReason::DimensionValueNotAllowed { .. }
        | RefusalReason::DuplicateDimension { .. }
        | RefusalReason::TooManyDimensions { .. }
        | RefusalReason::TooManyFilters { .. }
        | RefusalReason::ResultTooLarge { .. }
        | RefusalReason::TimeRangeTooLong { .. }
        | RefusalReason::PlanSpansTooManySources { .. }
        | RefusalReason::PlanNeedsTooManyLookupLegs { .. }
        | RefusalReason::FederationNotExecutable
        | RefusalReason::FederationLinkTypeMismatch { .. }
        | RefusalReason::FederatedAnswerNotWellFormed { .. }
        | RefusalReason::PlanTablesShareAnIdentifier { .. }
        | RefusalReason::SourceUnavailable { .. }
        | RefusalReason::ResourcesExhausted { .. }
        | RefusalReason::CredentialUnavailable { .. }
        | RefusalReason::AddressOutsideDomains { .. }
        | RefusalReason::SourceRefused { .. }
        | RefusalReason::BillToNotAllowed { .. }
        | RefusalReason::NoBillingProject { .. }
        | RefusalReason::DeadlineExceeded { .. }
        | RefusalReason::TopOverUncertifiedRows { .. }
        | RefusalReason::CrossModelRatioWithoutSharedCalendar { .. }
        | RefusalReason::CrossModelRatioWithoutSharedDimension { .. }
        | RefusalReason::CrossModelRatioLinkAmbiguous { .. }
        | RefusalReason::RemoteLegNotCertified { .. }
        | RefusalReason::WorkersNotReady { .. }
        | RefusalReason::NodeLost => None,
    }
}

/// The sentence for a result that was too much data, per bound.
///
/// **A function of its own because the two bounds share a status and a code and cannot share a
/// sentence.** One of them has a number an operator configured and the other has no number at all, so
/// a single string would either invent a cap for the volume case or drop the cap from the row case.
///
/// Exhaustive with no wildcard arm: a third bound has to be answered here rather than inheriting the
/// row cap's wording, which would be a certified-looking figure for a bound nobody measured.
fn too_much_data(bound: ResultBound) -> String {
    match bound {
        ResultBound::Rows { limit } => format!(
            "the answer exceeded this service's cap of {limit} rows and was NOT truncated to fit; \
             narrow the period or group by fewer dimensions and ask again, or add a `top` clause to \
             ask for exactly the rows you want ranked by the metric or the period. {limit} is this \
             deployment's own bound and not one this request can raise; if it is consistently too \
             small, that is worth reporting to whoever operates this deployment"
        ),
        // No figure, because there is none this deployment was told - see `ResultBound::Volume`,
        // which says at length why inventing one would be worse than leaving it out. So the sentence
        // says which side the bound belongs to, that nothing was truncated to fit, and that a retry
        // is not the remedy.
        ResultBound::Volume => String::from(
            "the answer was more data than the data system would return at once and was NOT \
             truncated to fit; the bound is the data system's own and this service is not told what \
             it is, so narrow the period or group by fewer dimensions and ask again. Retrying it \
             unchanged returns this same refusal. Ask the deployment operator to investigate the source limit",
        ),
        ResultBound::SourceRows { limit } => format!(
            "a source stream exceeded its limit of {limit} rows; the answer was NOT truncated to fit. \
             Ask the deployment operator to add partition or reader capacity, or narrow the question. \
             This is a per-stream limit, not the final answer's row cap; this request cannot raise it"
        ),
        ResultBound::Materialization { limit_bytes } => format!(
            "a source result exceeded its materialisation budget of {limit_bytes} bytes; the answer \
             was NOT truncated to fit. Ask the deployment operator to add partition or reader capacity \
             or adjust configurable materialisation limits, or narrow the question. This is not the rendered answer size"
        ),
        ResultBound::SplitCapacity {
            estimated_rows,
            per_stream_rows,
            ready_readers,
        } => format!(
            "an estimated {estimated_rows} source rows cannot fit the available partition capacity: \
             {ready_readers} ready readers with a per-stream limit of {per_stream_rows} rows. \
             This is a planning estimate, not an observed stream overflow; the answer was NOT truncated to fit. Ask the deployment \
             operator to add partition or reader capacity, or narrow the question; the estimate is not a limit"
        ),
        // A figure again, and this one IS this deployment's own: unlike the row cap it is not a
        // count a caller can subtract dimensions from directly, so the sentence names the ceiling
        // rather than a number of rows or dimensions to remove.
        ResultBound::Encoded { limit_bytes } => format!(
            "the answer would occupy more than {limit_bytes} bytes once rendered and was NOT \
             truncated to fit; narrow the period or group by fewer dimensions and ask again"
        ),
    }
}

/// The rest of `tests::every_reason`'s fixture list, split into its own file for `cargo xtask
/// max-lines`'s per-file cap.
mod link;
#[cfg(test)]
mod lost;
mod payer;
#[cfg(test)]
mod second_half;
#[cfg(test)]
mod workers;

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use sutura_domain::model::{DimensionName, Grain, MetricName, TableName};
    use sutura_domain::query::{RefusalReason, ResultBound};

    use super::{refused, retry_after};

    pub(super) fn metric() -> MetricName {
        MetricName::parse("revenue").expect("a test metric is a metric")
    }

    fn dimension() -> DimensionName {
        DimensionName::parse("region").expect("a test dimension is a dimension")
    }

    /// One refusal reason, the status it is on the wire, and its code.
    ///
    /// Named rather than written out at the signature: `type_complexity` is a fair reading
    /// complaint about the tuple, and these three are exactly what a refused caller is given.
    pub(super) type Expected = (RefusalReason, StatusCode, &'static str);

    /// Every variant the domain has, with the status it is on the wire.
    ///
    /// A list rather than one test per variant, and it is the same list the exhaustive match above
    /// is checked against: a variant added to `RefusalReason` breaks the compile in `refused`, and
    /// this is where somebody then writes down what they decided.
    ///
    /// Split across two halves once `github.com/telekom/sutura#967` added a variant and pushed
    /// this list over `clippy::too_many_lines` - [`every_reason_the_second_half`] carries the rest.
    fn every_reason() -> Vec<Expected> {
        let mut reasons = vec![
            (
                RefusalReason::MetricUnknown { metric: metric() },
                StatusCode::NOT_FOUND,
                "metric_unknown",
            ),
            (
                RefusalReason::TooManyMetrics { requested: 9, limit: 8 },
                StatusCode::UNPROCESSABLE_ENTITY,
                "too_many_metrics",
            ),
            (
                RefusalReason::DuplicateMetricName { metric: metric() },
                StatusCode::UNPROCESSABLE_ENTITY,
                "duplicate_metric_name",
            ),
            (
                RefusalReason::GrainNotSupported {
                    metric: metric(),
                    grain: Grain::Year,
                },
                StatusCode::UNPROCESSABLE_ENTITY,
                "grain_not_supported",
            ),
            (
                RefusalReason::DimensionNotPermitted {
                    metric: metric(),
                    dimension: dimension(),
                },
                StatusCode::FORBIDDEN,
                "dimension_not_permitted",
            ),
            (
                RefusalReason::DimensionNotFilterable {
                    metric: metric(),
                    dimension: dimension(),
                },
                StatusCode::FORBIDDEN,
                "dimension_not_filterable",
            ),
            (
                RefusalReason::DimensionValueNotAllowed {
                    metric: metric(),
                    dimension: dimension(),
                },
                StatusCode::FORBIDDEN,
                "dimension_value_not_allowed",
            ),
            (
                RefusalReason::DuplicateDimension { dimension: dimension() },
                StatusCode::UNPROCESSABLE_ENTITY,
                "duplicate_dimension",
            ),
            (
                RefusalReason::TooManyDimensions { requested: 5, limit: 4 },
                StatusCode::UNPROCESSABLE_ENTITY,
                "too_many_dimensions",
            ),
            (
                RefusalReason::TooManyFilters {
                    requested: 17,
                    limit: 16,
                },
                StatusCode::UNPROCESSABLE_ENTITY,
                "too_many_filters",
            ),
            (
                RefusalReason::TimeRangeTooLong { days: 9000, limit: 3653 },
                StatusCode::UNPROCESSABLE_ENTITY,
                "time_range_too_long",
            ),
            (
                RefusalReason::ResultTooLarge {
                    bound: ResultBound::Rows { limit: 10_000 },
                },
                StatusCode::PAYLOAD_TOO_LARGE,
                "result_too_large",
            ),
            (
                RefusalReason::ResourcesExhausted {
                    ceiling_bytes: 1024 * 1024 * 1024,
                },
                StatusCode::UNPROCESSABLE_ENTITY,
                "resources_exhausted",
            ),
            (
                RefusalReason::PlanSpansTooManySources { sources: 5, limit: 4 },
                StatusCode::CONFLICT,
                "plan_spans_too_many_sources",
            ),
            (
                RefusalReason::PlanNeedsTooManyLookupLegs { legs: 4, limit: 3 },
                StatusCode::CONFLICT,
                "plan_needs_too_many_lookup_legs",
            ),
        ];
        reasons.extend(every_reason_the_second_half());
        reasons
    }

    use super::second_half::every_reason_the_second_half;

    #[test]
    fn every_refusal_carries_a_status_a_code_and_a_sentence() {
        // The whole contract of this module in one assertion, per variant. All three, because a
        // caller needs all three: the status for anything that reads a status alone, the code to
        // branch on, and the sentence for a person.
        for (reason, expected, code) in every_reason() {
            let (status, body) = refused(&reason);
            assert_eq!(status, expected, "{reason:?}");
            assert_eq!(body.code(), code, "{reason:?}");
            assert_eq!(
                body.status(),
                expected.as_u16(),
                "the body's status disagrees with the response's for {reason:?}"
            );
            assert!(!body.detail().is_empty(), "{reason:?} refused with no sentence");
        }
    }

    #[test]
    fn a_shared_table_identifier_never_reaches_the_wire() {
        // D7: this refusal is a tool output an agent reads exactly as it would read the
        // generated prompt, which never puts a schema name in an agent's context.
        let (_, body) = refused(&RefusalReason::PlanTablesShareAnIdentifier {
            table: TableName::parse("orders").expect("a test table is a table"),
        });
        assert!(!body.detail().contains("orders"), "{}", body.detail());
    }

    #[test]
    fn no_refusal_comes_back_as_a_success() {
        // The point of the change, stated as the property rather than as eleven numbers. A `200`
        // makes a governance refusal indistinguishable from an answer to an ingress log, a
        // dashboard, an error-rate alert or a generated client whose success branch is `2xx`.
        for (reason, _, _) in every_reason() {
            let (status, _) = refused(&reason);
            assert!(
                status.is_client_error() || status.is_server_error(),
                "{reason:?} came back as {status}"
            );
        }
    }

    #[test]
    fn every_refusal_has_a_distinct_code() {
        // The status is shared on purpose - 12 refusal reasons land on `422` - so the code is what
        // a client has to be able to branch on, and two variants sharing one would make that
        // impossible. THE NUMBER HERE IS PROSE: it said four while `docs/serving.md` mapped five,
        // then five while this file gained a sixth arm, and every OTHER gate stayed green both
        // times - `github.com/telekom/sutura#603`, `#670`, `#676`. `COUNTS`
        // (`xtask/src/guidance/claims/counts.rs`) now derives this number from the arms above and
        // refuses `check-guidance` if this comment, this file's own module header, `docs/serving.md`'s
        // or `routes/v1/query.rs`'s says anything else - the limit being that it holds only every
        // registered site, not every mention anywhere. A test pinning it to
        // `every_reason` was written and then removed: it passed against base as well, and `just
        // causality` refuses a test that cannot go red.
        let mut codes: Vec<&str> = every_reason().into_iter().map(|(_, _, code)| code).collect();
        let count = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), count, "two refusals share a code");
    }

    #[test]
    fn every_refusal_code_is_a_declared_reason_label() {
        // `sutura_refusals_total{reason}` counts each refusal under the code this module gives it, so
        // the series registered at boot have to include every code in this table: a refusal with no
        // series would count nowhere. Read off the rendered exposition, which is what an operator scrapes.
        let mut builder = sutura_runtime::metrics::RegistryBuilder::default();
        let _installed = crate::metrics::Metrics::install(&mut builder);
        let rendered = builder.build().render();
        for (_, _, code) in every_reason() {
            let series = format!("sutura_refusals_total{{reason=\"{code}\"}} 0");
            assert!(
                rendered.contains(&series),
                "{code} is a refusal code with no `reason` series: {rendered}"
            );
        }
    }

    #[test]
    fn a_filter_count_past_the_limit_names_what_was_asked_for_and_the_bound() {
        let (status, body) = refused(&RefusalReason::TooManyFilters {
            requested: 17,
            limit: 16,
        });
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body.detail(), "17 filters were asked for and the maximum is 16");
    }

    #[test]
    fn the_row_cap_refusal_says_what_happened_and_what_to_do_about_it() {
        // The case the change was asked for. A caller whose answer was declined for being too large
        // must be able to tell that from the sentence alone: what happened, that nothing was
        // silently cut down to fit, the cap, and which two things they can narrow.
        let (status, body) = refused(&RefusalReason::ResultTooLarge {
            bound: ResultBound::Rows { limit: 10_000 },
        });
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        let detail = body.detail();
        assert!(detail.contains("10000"), "the sentence does not name the cap: {detail}");
        assert!(detail.contains("NOT truncated"), "{detail}");
        assert!(detail.contains("narrow"), "{detail}");
    }

    #[test]
    fn the_encoded_bound_refusal_names_the_ceiling_and_not_a_row_count() {
        // The third arm: a result inside the row cap and inside every data system's own reply cap
        // can still cost more to encode than this deployment will spend, because the row cap counts
        // rows and this ceiling is bytes. The sentence has to name the ceiling this deployment
        // measured, at the same status and code the other two bounds use.
        let (status, body) = refused(&RefusalReason::ResultTooLarge {
            bound: ResultBound::Encoded {
                limit_bytes: 8 * 1024 * 1024,
            },
        });
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(body.code(), "result_too_large");
        let detail = body.detail();
        assert!(detail.contains("8388608"), "the sentence does not name the ceiling: {detail}");
        assert!(detail.contains("NOT truncated"), "{detail}");
        assert!(detail.contains("narrow"), "{detail}");
    }

    #[test]
    fn a_result_the_data_system_would_not_return_at_once_is_not_a_dead_data_system() {
        // THE defect this bound was added for, in the shape the exhaustion test above already has:
        // a result INSIDE the row cap that the data system will not hand back in one piece used to
        // arrive as `ServiceError::Warehouse` and leave as `503 unavailable` - the same status
        // `source_unavailable` is, the one refusal on this surface where retrying is reasonable. So
        // the caller was told to retry against a bound that returns the same reply.
        //
        // Both halves are asserted, because either alone passes on the wrong grouping: the status is
        // not 503, and the code is the row cap's own - one answer, one thing to branch on.
        let (status, body) = refused(&RefusalReason::ResultTooLarge {
            bound: ResultBound::Volume,
        });
        assert_ne!(status, StatusCode::SERVICE_UNAVAILABLE, "a retry returns the same reply");
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(body.code(), "result_too_large");
        let detail = body.detail();
        // And the sentence must NOT invent a bound. `ResultBound::Volume` carries no number on
        // purpose, so a digit here would be a figure this deployment was never told - which is the
        // one way this arm could be worse than the `503` it replaced.
        assert!(
            !detail.chars().any(char::is_numeric),
            "the sentence names a bound nobody measured: {detail}"
        );
        assert!(detail.contains("NOT truncated"), "{detail}");
        assert!(detail.contains("narrow"), "{detail}");
        assert!(detail.contains("unchanged"), "{detail}");
    }

    #[test]
    fn exhaustion_is_not_the_status_a_dead_data_system_comes_back_as() {
        // The defect the variant was added for. Before it existed, an engine operator that could not
        // reserve memory arrived as `DataFusionError::Execute` and left as `503 unavailable` - which
        // is what `source_unavailable` is, the one refusal on this surface where retrying is
        // reasonable. So the caller was told to retry against a configured bound that fires again in
        // the same place. Both halves are asserted, because either alone would pass on the wrong
        // grouping: the status is not 503, and the code is not the retryable one.
        let (status, body) = refused(&RefusalReason::ResourcesExhausted {
            ceiling_bytes: 1024 * 1024 * 1024,
        });
        assert_ne!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body.code(), "resources_exhausted");
        // The ceiling is a configured number, so the sentence may carry it - and an operator reading
        // a log needs it to know which key to change.
        let detail = body.detail();
        assert!(
            detail.contains("1073741824"),
            "the sentence does not name the ceiling: {detail}"
        );
        assert!(detail.contains("unchanged"), "{detail}");
    }

    #[test]
    fn a_stopped_deadline_names_its_budget_in_the_sentence() {
        // `docs/adr/0029`'s own claim for this wire: "the sentence names the configured budget in
        // seconds". `RefusalBody` is `{code, status, detail}`, so the sentence is the ONLY place
        // `budget_seconds` reaches this wire at all - the sibling of
        // `exhaustion_is_not_the_status_a_dead_data_system_comes_back_as`'s ceiling assertion.
        let (status, body) = refused(&RefusalReason::DeadlineExceeded { budget_seconds: 29 });
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body.code(), "deadline_exceeded");
        let detail = body.detail();
        assert!(
            detail.contains("29 seconds"),
            "the sentence does not name the budget: {detail}"
        );
    }

    #[test]
    fn a_missing_credential_at_a_source_is_not_a_request_to_authenticate_again() {
        // `docs/adr/0005` says the 403s on this surface are not a statement about a credential, and
        // this variant is the one that makes that stop being true - so the sentence has one job
        // beyond naming the source: it must not send the caller back to authenticate. A 401 would say
        // "present a credential", and a client that re-authenticates gets the same token and the same
        // refusal forever.
        let (status, body) = refused(&RefusalReason::CredentialUnavailable {
            source: sutura_domain::model::SourceName::parse("warehouse").expect("a test source is a source"),
        });
        assert_ne!(status, StatusCode::UNAUTHORIZED, "re-authenticating changes nothing here");
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body.code(), "credential_unavailable");
        let detail = body.detail();
        assert!(detail.contains("warehouse"), "the sentence names the source: {detail}");
        assert!(
            detail.contains("not about the token you presented"),
            "the sentence has to say the deployment token is not what is missing: {detail}"
        );
        // And it says the thing this whole port exists for: no fallback. The refusal is not "we could
        // not reach it", it is "we will not read it as somebody else".
        assert!(detail.contains("not read it as itself"), "{detail}");
    }

    #[test]
    fn a_rejected_filter_value_is_not_echoed_into_the_response() {
        // The domain refuses to carry the value in its refusal reason, and this is the assertion
        // that the wire shape does not put it back: a rejected value reflected into a response
        // reaches a log, a UI and an agent's context.
        let (status, body) = refused(&RefusalReason::DimensionValueNotAllowed {
            metric: metric(),
            dimension: dimension(),
        });
        assert_eq!(status, StatusCode::FORBIDDEN);
        let rendered = serde_json::to_string(&body).expect("the refusal serializes");
        assert!(rendered.contains("region"), "{rendered}");
        assert!(!rendered.contains("north"), "{rendered}");
    }

    #[test]
    fn a_spent_budget_is_429_and_names_its_own_reset() {
        // `docs/adr/0030`'s own claim: the first refusal on this surface that self-heals, so the one
        // status here borrowed from the retry-by-convention pair rather than the permanent 4xx family
        // every other refusal uses.
        let (status, body) = refused(&RefusalReason::BudgetExhausted { reset_after_seconds: 41 });
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(body.code(), "budget_exhausted");
        let detail = body.detail();
        assert!(
            detail.contains("41 seconds"),
            "the sentence does not name the reset: {detail}"
        );
    }

    #[test]
    fn only_a_spent_budget_carries_a_retry_after() {
        // The header this surface used to carry for NO refusal at all - see `crate::wire::Outcome`'s
        // own doc comment - now carries one, and only one: a guessed number for any other refusal
        // would be a promise this deployment cannot keep.
        assert_eq!(
            retry_after(&RefusalReason::BudgetExhausted { reset_after_seconds: 41 }),
            Some(41)
        );
        for (reason, ..) in every_reason() {
            if matches!(reason, RefusalReason::BudgetExhausted { .. }) {
                continue;
            }
            assert_eq!(retry_after(&reason), None, "{reason:?} must not invent a Retry-After");
        }
    }
}
