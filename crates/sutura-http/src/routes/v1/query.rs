//! Asking one certified question.
//!
//! # A refusal says so in the status, the code and the sentence
//!
//! The single most important thing about this handler, and it is the opposite of what this comment
//! said until now. `ToolOutcome::Refusal` is still a *result* and not an `Err` - that invariant is
//! the domain's and is untouched - but a caller is told about it three ways: an explicit status, the
//! stable `code` in the body, and a sentence that says what to do. `crate::wire::refusal` holds the
//! mapping, one exhaustive match, with the reason for each status written beside it.
//!
//! **The old argument was that a `4xx` invites a client library to retry, and that retrying a
//! governance decision until it succeeds is what the refusal exists to prevent.** The second half is
//! true. The first half is not, and it is checkable rather than arguable: no mainstream client
//! retries a `4xx` by default. `urllib3.util.Retry` - what `requests` mounts - documents
//! `status_forcelist` as "By default, this is disabled with `None`", so no status is retried at all
//! until somebody names one. `reqwest` 0.13's `retry` module documents its default as "to only retry
//! requests where an error or low-level protocol NACK is encountered that is known to be safe to
//! retry" - a transport condition, not a status. `axios` retries nothing on its own, and
//! `axios-retry` defaults to "a network error or a 5xx error on an idempotent request". Go's
//! `net/http` reference documents no status-driven retry anywhere. The statuses that *are* retried by
//! convention are `429` and `408`, and no refusal maps to either. 12 refusal reasons land on `422`,
//! documented the other way round: "Clients that receive a `422` response should expect that
//! repeating the request without modification will fail with the same error."
//!
//! **What the `200` actually cost is what nobody priced.** A refusal answered `200` is
//! indistinguishable from an answer to everything that reads a status and not a body: an ingress
//! log, a dashboard, an error-rate alert, a client's `raise_for_status()`, a generated client whose
//! success branch is `2xx`. A deployment refusing every question read as perfectly healthy. So the
//! statuses in this handler's documented responses are now about both kinds of thing - a refusal,
//! and the failures that are not one - and each entry says which codes reach it.
//!
//! # Why the call goes onto the blocking pool
//!
//! `Warehouse` is a synchronous port, and the in-process engine behind it drives its own
//! single-threaded runtime and blocks on it. Calling that from an `async` handler on a worker
//! thread panics - a runtime cannot be entered from within a runtime - and the panic happens at
//! collect time, deep inside the engine, which is a long way from the line that caused it.
//! `spawn_blocking` is not an optimisation here; it is the only correct way to call this port.
//!
//! The current span is carried across, so the lines the engine emits belong to the same request as
//! the lines this handler emits. That is `sutura_runtime::spawn_carrying_span` rather than three
//! lines written here, and `tokio::task::spawn_blocking` is banned in `clippy.toml` to keep the
//! next call site from having to remember: a pool thread has no current span, and a line emitted
//! outside the request's span is a line nothing ties to the request - which is invisible, because
//! the code compiles and the answer is right.
//!
//! # The slot, and exactly what it bounds
//!
//! **A slot is taken before the blocking task is spawned, and it is moved into that task.** Both
//! halves matter, and the second is the one that is easy to get wrong.
//!
//! The request timeout is a deadline on the *reply*. When it expires the caller is answered `408`
//! and this handler's future is dropped - and `tokio` documents that a started `spawn_blocking`
//! task cannot be aborted and that runtime shutdown waits for one. So the question keeps running
//! after the caller has been answered. Before the slot there was nothing bounding how many were
//! doing that: the blocking pool defaults to 512 threads with an unbounded queue, so a caller
//! asking questions that cost more than the timeout accumulated them at the rate limit and the only
//! real bound was memory - which also defeats the bounded shutdown this service advertises.
//!
//! What the slot fixes is the *count*. What it does not fix, and cannot:
//!
//! * **It does not cancel anything.** The `Warehouse` port is synchronous and carries no
//!   cancellation token, so a timed-out question runs to completion holding its slot. That is
//!   precisely why the slot is moved into the blocking task rather than held by this future: a slot
//!   released when the caller gives up would count *callers*, and the backlog would be unbounded
//!   again with a number in front of it that looked like a limit. The honest statement is that the
//!   backlog is now a number somebody chose instead of memory - not that a timeout cancels work.
//! * **It is not per-caller.** One caller can fill every slot and shed everybody else. Nothing here
//!   can tell two callers apart, because there is no identity to tell them apart by - see the crate
//!   documentation. The rate limiter bounds an address's *rate*; this bounds the deployment's
//!   *concurrency*.
//! * **It does not bound how long one question takes.** A single question that runs for an hour
//!   holds its slot for an hour, and no configuration here changes that.
//!
//! A panicking blocking task releases the slot by unwinding out of the closure, which is what
//! happens under a test profile. The shipped profiles set `panic = "abort"`, so there the process is
//! gone and the slot is moot.

use axum::Extension;
use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use sutura_app::agent_result::{CertifiedResult, ExecutionFailure};
use sutura_app::question::QuestionMeter as _;
use sutura_domain::query::{Query, ToolOutcome};
use sutura_domain::warehouse::deadline::Deadline;
use sutura_runtime::AtCapacity;

use crate::problem::Failure;
use crate::state::ServiceState;
use crate::surface::SurfaceFailure;
use crate::wire::{Outcome, OutcomeBody, QuestionBody};

/// The tag this route is grouped under in the generated document.
const TAG: &str = "query";

/// Answers one modelled question, or says why it will not.
#[utoipa::path(
    post,
    path = "/query",
    // The capability this operation IS - `sutura_app::Capability::AskMetric::id()`'s literal, written
    // out because a `#[utoipa::path]` attribute takes a literal. See the note on the catalog route.
    operation_id = "ask_metric",
    tag = TAG,
    request_body = QuestionBody,
    responses(
        (
            status = 200,
            description = "ANSWERED. Carries rows and the provenance of the definitions that \
                           produced them. This is the only status that means the question was \
                           answered: a refusal is a 4xx or a 5xx, listed below and carrying \
                           `outcome: refusal`.",
            body = OutcomeBody
        ),
        (
            status = 400,
            description = "The body is not a modelled question (`not_a_question`; the detail names \
                           the field), or `Sutura-Bill-To` is not a billing account name or is \
                           sent more than once (`unusable_bill_to`).",
            body = crate::problem::ProblemBody
        ),
        (status = 401, description = "No valid bearer token was presented.", body = crate::problem::ProblemBody),
        (
            status = 403,
            description = "FIVE THINGS, and the body shape tells the first three from the others - \
                           `outcome: refusal` for the first three, `code` with no `outcome` for the \
                           other two.\n\n\
                           REFUSED ABOUT THE METRIC (`outcome: refusal`): the catalog does not \
                           permit this of this metric. `code` says which: \
                           `dimension_not_permitted` (the metric declares no such dimension), \
                           `dimension_not_filterable` (it can be grouped by and not filtered on), \
                           `dimension_value_not_allowed` (the value is outside the declared \
                           allowlist - the value itself is never echoed back). NOT a statement \
                           about your credential: no token widens a metric's dimension set.\n\n\
                           REFUSED ABOUT A CREDENTIAL AT THE DATA SYSTEM (`outcome: refusal`, \
                           `code: credential_unavailable`): the asking subject has no access at the \
                           data system this metric reads, and this deployment will not read it \
                           under its own identity instead. The missing grant is THERE and not here, \
                           so re-authenticating with this service changes nothing and neither does \
                           a narrower question.\n\n\
                           REFUSED ABOUT THE PAYER (`outcome: refusal`, `code: \
                           bill_to_not_allowed`): the data system this metric reads does not bill \
                           a job to the payer this request states, such as one `Sutura-Bill-To` \
                           names. Nothing ran.\n\n\
                           FAILED (`code: insufficient_scope`): your credential IS valid and does \
                           not carry the scope this operation requires; the detail names it. It \
                           says nothing about any metric - a caller who is granted the scope gets \
                           exactly the same rows anybody else would.\n\n\
                           REFUSED BEFORE ANY CREDENTIAL IS READ (`code: host_not_allowed`, no \
                           `outcome`): this deployment does not answer the `Host` the request names. \
                           Nothing in your credential or your question changes it; the operator \
                           lists the name in `server.allowed_hosts`.",
            body = OutcomeBody
        ),
        (
            status = 404,
            description = "REFUSED - `outcome: refusal`, `code: metric_unknown`. This catalog \
                           snapshot defines no metric of that name. `GET /v1/catalog` lists the \
                           ones it does.",
            body = OutcomeBody
        ),
        (status = 408, description = "The request exceeded this service's time bound.", body = crate::problem::ProblemBody),
        (
            status = 409,
            description = "REFUSED - `outcome: refusal`. The question is answerable in principle \
                           and this deployment will not answer it, so `code` says which of the \
                           things below stands in the way. `federation_not_executable`: this build has no \
                           adapter that can execute one half of a question spanning two data \
                           systems. `plan_spans_too_many_sources`: it would read more distinct data \
                           systems than one answer may. `plan_needs_too_many_lookup_legs`: it would \
                           read more lookup legs than one answer may. `question_needs_too_many_legs`: it would run \
                           more queries against the data systems than one answer may. \
                           `cross_model_ratio_link_ambiguous`: a ratio over two fact models has a \
                           second fact that does not declare exactly one relationship for each \
                           lookup leg. \
                           `federation_link_type_mismatch`: the two columns the crossing \
                           relationship joins are declared as different kinds of value, so no row \
                           can match. None is an outage and none is worth retrying unchanged; asking without the dimension on the second \
                           data system is what sometimes helps.",
            body = OutcomeBody
        ),
        (
            status = 413,
            description = "TWO THINGS, and `code` is what tells them apart. `too_large`: the \
                           REQUEST body is larger than this service will read - that body is the \
                           failure shape. `result_too_large`: the ANSWER was too much data and was \
                           NOT truncated to fit - the row cap, a data system that would not hand it \
                           back in one piece, or this deployment's own bound on the bytes a rendered \
                           answer may occupy - that body is `outcome: refusal`, and the detail names \
                           what bound it was and what to narrow.",
            body = OutcomeBody
        ),
        (
            status = 422,
            description = "REFUSED - `outcome: refusal`. The question is well formed and out of \
                           bounds. `code` says which bound: `time_range_too_long`, \
                           `too_many_dimensions`, `duplicate_dimension`, `grain_not_supported` \
                           (the metric exists; that grain is not defined for it), \
                           `resources_exhausted` (answering needed more working memory than this \
                           deployment's ceiling, and it was refused rather than allowed to exhaust \
                           the process - narrow the period or group by fewer dimensions), or \
                           `deadline_exceeded` (this deployment stopped the question after its \
                           configured budget; the detail carries the number of seconds). \
                           Repeating the request unchanged will fail the same way; the detail \
                           carries the limit.",
            body = OutcomeBody
        ),
        (
            status = 429,
            description = "TWO THINGS, and `code` tells them apart - and they do not share a body \
                           shape, so `body` below names only one of them. `rate_limited`: too many \
                           requests from this address - that body carries no detail and is this \
                           row's `ProblemBody`. `budget_exhausted` (`outcome: refusal`, the \
                           `422` row's `OutcomeBody` shape instead): the asking subject has spent \
                           this deployment's per-replica byte ceiling for the current window - \
                           `Retry-After` names the seconds until it resets, and the SAME question \
                           asked again after that is USUALLY answered rather than refused, unlike \
                           every other refusal on this route - unless that question's own estimate \
                           is itself over the ceiling, in which case it is refused every window and \
                           narrowing it is the only remedy.",
            body = crate::problem::ProblemBody
        ),
        (status = 500, description = "Something on our side went wrong. The body carries no detail.", body = crate::problem::ProblemBody),
        (
            status = 503,
            description = "Worth retrying, and `code` says which of five things happened. \
                           `unavailable`: the data system did not answer. `no_randomness`: the host \
                           gave no randomness for the request's job-label id, so nothing ran. \
                           `identity_unavailable`: \
                           the credential broker or the key set this deployment depends on did not \
                           answer, which is a different dependency being unwell and is diagnosed \
                           elsewhere. \
                           `at_capacity`: every \
                           execution slot was taken for the whole admission window, so this \
                           question was shed rather than queued - that response carries a \
                           `Retry-After` in seconds. `source_unavailable`: REFUSED - \
                           `outcome: refusal` - the data system the plan names could not be \
                           reached as the calling subject. No `Retry-After` on the other four: \
                           nothing here knows when a data system, an identity provider or the \
                           host's random source comes back, and a guessed number would be a promise.",
            body = crate::problem::ProblemBody
        ),
    )
)]
pub(crate) async fn ask(
    State(state): State<ServiceState>,
    // Leg 1's conclusion, whichever case this deployment is in. **A REQUIRED extractor, not
    // `Option`, and not a body field.** `crate::capability::establish_asked` is the one middleware
    // that inserts `sutura_app::Asked` - after a signature check where this deployment has leg 1,
    // and unconditionally otherwise - so a required `Extension<Asked>` cannot be reached by anything
    // a caller writes, and it answers `500` on its own account if that layer were ever skipped,
    // rather than reading an absent value as the deployment's own identity. See
    // `crate::capability` for the whole mechanism.
    axum::Extension(asked): axum::Extension<sutura_app::Asked>,
    // Opened by `middleware::enforce_timeout`, before admission - the same extension mechanism
    // `asked` above uses, and for the analogous reason: a handler has no state of its own to carry
    // a per-request value through, and this one cannot be reached by anything a caller writes
    // because nothing a caller sends can insert a request extension.
    Extension(deadline): Extension<Deadline>,
    headers: axum::http::HeaderMap,
    body: Result<Json<QuestionBody>, JsonRejection>,
) -> Result<Outcome, Failure> {
    let Json(body) = body.map_err(|rejection| crate::problem::rejected(&rejection))?;
    let payer = named_payer(&headers)?;
    let query = match Query::try_from(body) {
        Err(crate::wire::MalformedQuestion::Refused(reason)) => return Ok(Outcome::from(&ToolOutcome::Refusal { reason })),
        parsed => parsed.map_err(|cause| match cause {
            // The caller asked nothing wrong here; this deployment's own clock could not be read.
            // `Failure::Internal` carries no detail for the same reason every other internal defect
            // does not: what broke is ours to fix, not the caller's business.
            crate::wire::MalformedQuestion::Range(sutura_runtime::relative_range::RangeResolutionError::Clock(clock_cause)) => {
                tracing::error!(error = %clock_cause, "this deployment's clock could not be read");
                Failure::Internal
            }
            other => Failure::NotAQuestion {
                detail: crate::problem::Detail::of(&other),
            },
        })?,
    };

    // The fields are declared on the span in `crate::router::request_span`, as `Empty`, and filled in
    // here because this is the first line at which the body has parsed and the values exist.
    sutura_app::question::received(&tracing::Span::current(), &query, asked.context());

    // Before the task is spawned, and not inside it: a slot acquired inside the blocking task would
    // be a thread already taken while waiting for permission to take one.
    let admission_wait = sutura_app::question::AdmissionWait::start(state.metrics());
    let slot = state.admission().admit().await.map_err(|shed| {
        state.metrics().shed();
        refused(&shed)
    })?;
    drop(admission_wait);
    // An execution slot is now held. The in-use guard joins the admission `slot` inside the
    // blocking work: both are owned by that work, so a caller that times out and drops this request
    // does not release either until the question actually finishes.
    let slot_guard = state.metrics().slot_started();

    let surface = state.surface();
    // What `establish_asked` already derived, and nothing the caller *sent*. Cloned rather than
    // borrowed: the closure below moves onto the blocking pool and outlives this extractor's value.
    let context = asked.context().clone().naming(payer);
    // `spawn_carrying_span` rather than `tokio::task::spawn_blocking`, and the bare call is now on
    // the `disallowed-methods` list in `clippy.toml`: the pool thread has no current span, so a
    // bare spawn writes every line the engine emits outside this request. The three lines that fix
    // it were correct here and nothing made the NEXT call site write them - see
    // `sutura_runtime::blocking`.
    let joined = sutura_runtime::spawn_carrying_span(move || {
        // The audit record for this outcome is written INSIDE this call, before it returns - so it
        // is written on the blocking thread, inside the span this helper carries across, and it is
        // written whether or not the caller is still waiting for the response.
        let answered = surface.answer(&context, &query, deadline);
        // Read here, on the same thread and right after the call that could have moved it - never
        // from `/metrics` itself, which must not touch the ledger's own lock at scrape time
        // (`docs/adr/0015` Decision 1). Read regardless of whether `answered` is an answer, a
        // refusal or a `SurfaceFailure`: a charge is a reservation never released, so the ledger
        // can have moved even where the call went on to fail.
        let headroom = surface.spend_headroom_bytes();
        // Explicitly, and here rather than at the top of the closure: the admission `slot` and the
        // in-use `slot_guard` are released when the WORK finishes, which is what makes the bound a
        // bound on execution. Dropping them earlier would let a second question start on top of
        // this one, and a caller that timed out must not release them while the work runs.
        //
        // Inside the span as well, because the helper scopes the whole closure: a diagnostic
        // emitted while releasing is still attributable to this request.
        drop(slot);
        drop(slot_guard);
        (answered, headroom)
    })
    .await;
    let outcome = match joined {
        Ok((answered, headroom)) => {
            state.record_spend_headroom(headroom);
            match answered {
                Ok(answered) => CertifiedResult::Produced(answered),
                Err(ref failure) => CertifiedResult::Failed(classify_and_log(failure)),
            }
        }
        Err(cause) => {
            tracing::error!(error = %cause, "answering panicked");
            CertifiedResult::Failed(ExecutionFailure::Internal)
        }
    };
    // One decision, one place: `wire::refusal` chooses the status, and nothing here restates it.
    //
    // NO LOG LINE FOR THE OUTCOME, and the `tracing::info!` per outcome that used to be here was
    // REPLACED rather than joined. `Surface::answer` writes one audit record per outcome, before it
    // returns, carrying the row count, the definition version and the refusal variant - every field
    // that line had except one - plus the principal chain, which is the thing that line's own doc
    // comment said it could not carry. Two channels saying nearly the same thing is a second place
    // for a field to be added to and forgotten.
    //
    // The one field that did not move is the HTTP STATUS, and it is not lost. The status is this
    // crate's and `sutura-app` cannot see it, so it could not travel on the record - and it does not
    // need to: `tower_http`'s response line already carries the status and the latency at `info`,
    // inside the same request span, configured in `crate::router`. The argument for putting the
    // status on the old line was that an operator correlating with an ingress log needs the number,
    // and that response line already carries it.
    match outcome {
        CertifiedResult::Produced(outcome) => Ok(Outcome::from(&outcome)),
        CertifiedResult::Failed(failure) => Err(http_failure(failure)),
    }
}

/// The payer `Sutura-Bill-To` names, if the request sends one.
///
/// # Errors
///
/// [`Failure::UnusableBillTo`] for a value that is not a billing account name, or for more than one
/// line: with two payers named, taking either would be choosing for the caller.
fn named_payer(headers: &axum::http::HeaderMap) -> Result<Option<sutura_domain::identity::BillingAccount>, Failure> {
    let mut lines = headers.get_all(BILL_TO).iter();
    let Some(value) = lines.next() else {
        return Ok(None);
    };
    if lines.next().is_some() {
        return Err(Failure::UnusableBillTo {
            cause: crate::problem::UnusableBillTo::Repeated,
        });
    }
    sutura_domain::identity::BillingAccount::parse(&String::from_utf8_lossy(value.as_bytes()))
        .map(Some)
        .map_err(|cause| Failure::UnusableBillTo {
            cause: crate::problem::UnusableBillTo::NotAnAccount(cause),
        })
}

/// The header a caller names its payer in.
pub(super) const BILL_TO: &str = "sutura-bill-to";

/// Turns a shed question into the response, and says so once in the log.
///
/// `warn` and not `error`: shedding is the control working. It is also the line an operator sizes
/// from, so it carries the bound and the window the caller waited - which the response body
/// deliberately does not, because those numbers are this deployment's sizing.
pub(super) fn refused(shed: &AtCapacity) -> Failure {
    tracing::warn!(
        max_concurrent_queries = shed.bound(),
        admission_timeout_seconds = shed.waited().as_secs(),
        "shed a question: every execution slot was taken for the whole admission window"
    );
    Failure::AtCapacity {
        retry_after_seconds: shed.waited().as_secs(),
    }
}

/// Maps a failure to a status, and logs the part the caller must not be told.
///
/// The split is the point. A data system that did not answer is a `503` and worth retrying; our own
/// bundle or generator being wrong is a `500` and is not. Neither response carries the message,
/// because a driver's complaint names a table, a column or a file.
pub(super) fn failed(failure: &SurfaceFailure) -> Failure {
    http_failure(classify_and_log(failure))
}

pub(super) fn classify_and_log(failure: &SurfaceFailure) -> sutura_app::agent_result::ExecutionFailure {
    // The chain is walked to text HERE, at the sink that writes it, and not inside the error. That
    // is the whole of the difference between a failure that can be inspected and one that has
    // already been turned into prose - see `crate::surface`.
    let chain = crate::surface::cause_chain(failure);
    match *failure {
        SurfaceFailure::Warehouse { ref cause } => {
            tracing::error!(error = %cause, chain = ?chain, "the data system did not answer");
        }
        SurfaceFailure::Compile { ref cause } => {
            tracing::error!(error = %cause, chain = ?chain, "this deployment could not compile this question");
        }
        SurfaceFailure::Broker { ref cause } => {
            tracing::error!(error = %cause, chain = ?chain, "the credential broker did not answer");
        }
        SurfaceFailure::NotLinked { ref cause } => {
            tracing::warn!(error = %cause, chain = ?chain, "the caller has no linked account at the identity provider");
        }
        SurfaceFailure::Miswired { ref cause } => {
            tracing::error!(error = %cause, chain = ?chain, "the credentials that came back do not fit this request");
        }
    }
    sutura_app::agent_result::ExecutionFailure::from(failure)
}

pub(super) const fn http_failure(failure: sutura_app::agent_result::ExecutionFailure) -> Failure {
    match failure {
        ExecutionFailure::Unavailable => Failure::Unavailable,
        ExecutionFailure::IdentityUnavailable => Failure::IdentityUnavailable,
        ExecutionFailure::IdentityNotLinked => Failure::IdentityNotLinked,
        ExecutionFailure::Internal => Failure::Internal,
    }
}

/// What the admission bound does to a second question, through the assembled router.
///
/// Here rather than in `crate::harness` because the subject is this handler: the permit is acquired
/// on this line, before the blocking task is spawned, and moved into it. Driven through the real
/// router all the same, because a bound that a handler holds and a router does not install is the
/// failure mode the whole change is about.
#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use axum::body::Body;
    use axum::extract::ConnectInfo;
    use axum::http::{Request, StatusCode};
    use sutura_config::{Environment, Settings, Sources};
    use tower::ServiceExt as _;

    use crate::state::ServiceState;
    use crate::surface::LocalService;
    use crate::testing::{bundle, catalog_of, sink, warehouse_that_can_be_held};

    /// A well formed question the fake will answer.
    const QUESTION: &str = r#"{"metrics":["revenue"],"grain":"month","range":{"start":"2026-06-01","end":"2026-07-01"}}"#;

    /// A router over a warehouse whose answers can be held, and the switch that holds them.
    fn app(overlay: &str) -> (axum::Router, crate::testing::Held) {
        let settings =
            Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay)).expect("the test settings load");
        let (engine, held) = warehouse_that_can_be_held();
        let service = LocalService::start(
            &catalog_of(bundle()),
            engine,
            sink(),
            crate::testing::broker(),
            sutura_domain::plan::RefusingCombiner,
            1 << 30,
        )
        .expect("the test bundle validates");
        let router = crate::router(&crate::testing::state_over(Arc::new(service), settings)).expect("the test router assembles");
        (router, held)
    }

    /// TWO routers over ONE bound, composed the way a process serving two transports would be.
    ///
    /// **The instrument for `telekom/sutura#340`.** `ServiceState::new` used to derive its own
    /// `Admission` from the settings it was handed, so two states were two permit sets - two
    /// controls each reporting a limit the other can exceed, which is the shape
    /// `sutura_runtime::admission`'s module documentation calls not-a-bound. It takes the bound now,
    /// and what this hands back is the pair a reviewer has to be able to break: build a second
    /// bound instead of cloning this one and the test below goes green on the defect.
    ///
    /// Two states rather than an HTTP surface and an agent surface, because this crate cannot
    /// depend on `sutura-mcp` - `sutura-http` and `sutura-mcp` are adapters of the same class, and
    /// a normal dependency between them is what `cargo xtask check-boundaries` refuses, even though
    /// `sutura-cli`, the one composition root, links both. Two states are two independent TAKERS of
    /// the bound, which is the property under test; the transport they belong to is not.
    ///
    /// One service behind both, for the same reason a dual-transport root would share one: the
    /// resource the bound is about is the process's blocking pool and data system, not the router.
    fn two_states(overlay: &str) -> (axum::Router, axum::Router, crate::testing::Held, sutura_runtime::Admission) {
        let settings = || {
            Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay)).expect("the test settings load")
        };
        // ONE call, and both states get a clone of it - every clone shares one permit set.
        let admission = sutura_runtime::Admission::from_settings(settings().runtime());
        let (engine, held) = warehouse_that_can_be_held();
        let service: Arc<dyn crate::surface::Surface> = Arc::new(
            LocalService::start(
                &catalog_of(bundle()),
                engine,
                sink(),
                crate::testing::broker(),
                sutura_domain::plan::RefusingCombiner,
                1 << 30,
            )
            .expect("the test bundle validates"),
        );
        let assemble = |state: &ServiceState| crate::router(state).expect("the test router assembles");
        let first = assemble(&ServiceState::new(
            Arc::clone(&service),
            Arc::new(settings()),
            admission.clone(),
        ));
        let second = assemble(&ServiceState::new(
            Arc::clone(&service),
            Arc::new(settings()),
            admission.clone(),
        ));
        (first, second, held, admission)
    }

    /// One question, with the peer address `axum::serve` would have attached.
    ///
    /// Takes the router by value so the future borrows nothing and can be handed to `tokio::spawn`,
    /// which is what every test here needs: the point is two questions in flight at once.
    async fn ask_once(app: axum::Router) -> (StatusCode, String, Option<String>) {
        let mut request = Request::builder()
            .method("POST")
            .uri("/v1/query")
            .header("content-type", "application/json")
            .body(Body::from(QUESTION))
            .expect("the test request is well formed");
        let peer: std::net::SocketAddr = "203.0.113.7:44444".parse().expect("a test peer address is an address");
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = app.oneshot(request).await.expect("the router is infallible as a service");
        let status = response.status();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .map(String::from);
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .expect("the test response body is readable");
        (status, String::from_utf8_lossy(&bytes).into_owned(), retry_after)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_second_question_is_shed_rather_than_queued_when_the_bound_is_one() {
        // **The finding this exists for.** The request timeout drops the handler future; it does not
        // cancel a started `spawn_blocking` task, and `tokio` documents that such a task cannot be
        // aborted. So before the permit there was nothing bounding how many questions were running:
        // a caller could accumulate expensive ones that keep running after each `408`, exhaust the
        // blocking pool, and defeat the bounded shutdown this service advertises.
        //
        // A bound of one and a held warehouse is the whole shape of it. The first question takes the
        // only slot and does not return; the second must be SHED, and shed inside the admission
        // window rather than left waiting for the request timeout.
        let (app, held) = app(
            "runtime:\n  max_concurrent_queries: 1\n  admission_timeout_seconds: 1\nserver:\n  request_timeout_seconds: 30\n",
        );
        held.arm();
        let first = tokio::spawn(ask_once(app.clone()));
        // Inside the warehouse, so it holds the only slot: admitted before the blocking pool gets the work.
        held.until_holding(1).await;

        let began = Instant::now();
        let (status, body, retry_after) = ask_once(app.clone()).await;
        let waited = began.elapsed();

        // Released before the assertions, so a failing one does not also leave the blocking pool
        // holding the runtime open for the fake's own cap.
        held.release();
        let _first = first.await;

        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert!(
            body.contains(r#""code":"at_capacity""#),
            "the shed request did not carry the documented body: {body}"
        );
        assert!(body.contains(r#""status":503"#), "{body}");
        assert_eq!(retry_after.as_deref(), Some("1"), "a shed request carries no Retry-After");
        // The admission timeout is what bounded the wait, not the request timeout thirty times it.
        assert!(waited >= Duration::from_secs(1), "shed before the window elapsed: {waited:?}");
        assert!(
            waited < Duration::from_secs(10),
            "the wait was not bounded by the window: {waited:?}"
        );

        let (metrics_status, exposition) =
            crate::testing::call(&app, crate::testing::request("GET", "/metrics", None, Body::empty())).await;
        assert_eq!(metrics_status, StatusCode::OK, "{exposition}");
        assert!(
            exposition.contains("\nsutura_admission_shed_total 1\n"),
            "the rejected admission was not counted as shed: {exposition}"
        );
        assert!(
            exposition.contains("\nsutura_admission_wait_seconds_count 2\n"),
            "the successful holder and shed waiter must both be observed: {exposition}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_slot_comes_back_when_the_work_finishes_rather_than_when_the_caller_gives_up() {
        // The other half, and the reason the permit is moved INTO the blocking task. A slot released
        // by the handler future would be handed back the moment a caller was answered `408`, while
        // the question it started was still running - so the bound would count callers rather than
        // work, and the backlog would be unbounded again with a number in front of it that looked
        // like a limit.
        //
        // Asserted the only way it can be from outside: hold the first question, watch the second be
        // shed, then release and watch a third be answered. A slot that never came back would shed
        // the third too.
        let (app, held) = app("runtime:\n  max_concurrent_queries: 1\n  admission_timeout_seconds: 1\n");
        held.arm();
        let first = tokio::spawn(ask_once(app.clone()));
        // Inside the warehouse, so it holds the only slot: admitted before the blocking pool gets the work.
        held.until_holding(1).await;
        assert_eq!(
            ask_once(app.clone()).await.0,
            StatusCode::SERVICE_UNAVAILABLE,
            "the bound was not in effect, so this proves nothing about the release"
        );

        held.release();
        let (status, body, _) = first.await.expect("the first question's task ran");
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body, _) = ask_once(app.clone()).await;
        assert_eq!(status, StatusCode::OK, "the slot was never handed back: {body}");
        assert!(body.contains(r#""outcome":"answer""#), "{body}");
    }

    /// **`telekom/sutura#340`.** One bound handed to two states is ONE permit set, so a question
    /// admitted through one of them is a slot the other no longer has.
    ///
    /// This is the assertion that a second permit set fails, and it fails it on the number rather
    /// than on a name: with the bound at one, the first state's held question takes the only slot
    /// and the second state must SHED. A `ServiceState` that derived its own bound - which is what
    /// this crate did until #340 - answers the second question `200`, because it has a full permit
    /// set of its own that nothing else can see.
    ///
    /// **Non-vacuous by construction**: the third question, after the release, has to be ANSWERED
    /// through the same second router. Without that half a second router broken in any other way
    /// would satisfy the `503` and read as this property holding.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn one_bound_handed_to_two_states_is_one_permit_set() {
        let (first, second, held, admission) =
            two_states("runtime:\n  max_concurrent_queries: 1\n  admission_timeout_seconds: 1\n");
        assert_eq!(admission.bound(), 1, "the overlay's bound did not reach either state");
        held.arm();
        let running = tokio::spawn(ask_once(first));
        // Through the FIRST state; inside the warehouse, so it holds the only slot (admitted before the blocking pool).
        held.until_holding(1).await;
        assert_eq!(
            admission.free(),
            0,
            "the question in flight took no slot from the bound this test handed BOTH states, so a state built a permit set of its own"
        );

        // Through the SECOND. One permit set means there is nothing left for it.
        let (status, body, _) = ask_once(second.clone()).await;

        held.release();
        let (running_status, running_body, _) = running.await.expect("the held question's task ran");

        assert_eq!(
            status,
            StatusCode::SERVICE_UNAVAILABLE,
            "the second state admitted a question while the first state's bound was full, so the two hold two permit sets: {body}"
        );
        assert!(body.contains(r#""code":"at_capacity""#), "{body}");
        assert_eq!(running_status, StatusCode::OK, "{running_body}");
        // The other direction, so the `503` above is capacity and not a second router that answers
        // nothing: with the slot back, the SAME second router answers.
        let (status, body, _) = ask_once(second).await;
        assert_eq!(status, StatusCode::OK, "the second router answers nothing at all: {body}");
        assert!(body.contains(r#""outcome":"answer""#), "{body}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_configured_bound_is_the_number_of_questions_that_run_at_once() {
        // A bound above one, so the assertion is about the NUMBER rather than about the existence of
        // a permit set - the bug a bound of one cannot catch is an off-by-one that admits two.
        // Three slots, three held questions, and the fourth is shed.
        let (app, held) = app("runtime:\n  max_concurrent_queries: 3\n  admission_timeout_seconds: 1\n");
        held.arm();
        let mut running = Vec::new();
        for _ in 0_u8..3 {
            running.push(tokio::spawn(ask_once(app.clone())));
        }
        // Inside the warehouse, so they hold all three slots: admitted before the blocking pool gets the work.
        held.until_holding(3).await;
        let (status, body, _) = ask_once(app.clone()).await;
        held.release();
        for task in running {
            let _answered = task.await;
        }
        assert_eq!(
            status,
            StatusCode::SERVICE_UNAVAILABLE,
            "a fourth question got a slot: {body}"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_unrecognized_field_key_that_is_not_an_identifier_is_not_echoed() {
        // The one direction `deny_unknown_fields` must not serve: the OFFENDING KEY is
        // caller-chosen text, and naming it is only safe when it is a well-formed identifier
        // (`harness`'s test pins that a plain `subject` IS named). A key that is not one - here, a
        // hyphenated name - must not be reflected verbatim into the 400 detail.
        let (app, _held) = app("");
        let hostile = r#"{"metrics":["revenue"],"grain":"month","range":{"start":"2026-06-01","end":"2026-07-01"},"foo-bar":1}"#;
        let (status, body) =
            crate::testing::call(&app, crate::testing::request("POST", "/v1/query", None, Body::from(hostile))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "an unknown field was accepted: {body}");
        assert!(
            !body.contains("foo-bar"),
            "a non-identifier unknown-field key was echoed: {body}"
        );
    }

    async fn count_is_refused_before_parsing(mut body: serde_json::Value, field: &str, values: serde_json::Value, code: &str) {
        body[field] = values;
        let (app, _held) = app("");
        let (status, response) = crate::testing::call(
            &app,
            crate::testing::request("POST", "/v1/query", None, Body::from(body.to_string())),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{response}");
        let response: serde_json::Value = serde_json::from_str(&response).expect("a refusal is JSON");
        assert_eq!(response["outcome"], "refusal");
        assert_eq!(response["reason"]["code"], code);
    }

    fn count_body() -> serde_json::Value {
        serde_json::json!({
            "metrics": ["revenue"],
            "grain": "month",
            "range": {"start": "2026-06-01", "end": "2026-07-01"},
            "dimensions": [],
            "filters": []
        })
    }

    #[tokio::test]
    async fn an_excess_metric_count_refuses_before_an_invalid_metric_is_parsed() {
        let mut metrics = vec!["revenue"; 9];
        metrics[0] = "bad name";
        count_is_refused_before_parsing(count_body(), "metrics", serde_json::json!(metrics), "too_many_metrics").await;
    }

    #[tokio::test]
    async fn an_excess_dimension_count_refuses_before_an_invalid_dimension_is_parsed() {
        let mut dimensions = vec!["region"; 5];
        dimensions[0] = "bad name";
        count_is_refused_before_parsing(
            count_body(),
            "dimensions",
            serde_json::json!(dimensions),
            "too_many_dimensions",
        )
        .await;
    }

    #[tokio::test]
    async fn an_excess_filter_count_refuses_before_an_invalid_filter_is_parsed() {
        let mut filters = vec![serde_json::json!({"op": "eq", "dimension": "region", "value": "north"}); 17];
        filters[0]["dimension"] = serde_json::json!("bad name");
        count_is_refused_before_parsing(count_body(), "filters", serde_json::json!(filters), "too_many_filters").await;
    }

    /// A broker whose one delegation hop finds no account linked for the caller, the error chain
    /// the declared broker builds.
    struct LinksNoAccount;

    impl sutura_domain::identity::CredentialBroker for LinksNoAccount {
        type Error = sutura_config::DeclaredPrincipalsUnusable;

        fn mint(
            &self,
            _context: &sutura_domain::identity::RequestContext,
            _sources: &sutura_domain::identity::SourceSet,
        ) -> Result<sutura_domain::identity::Minted, Self::Error> {
            Err(sutura_config::DeclaredPrincipalsUnusable::Delegation {
                source: crate::testing::source(),
                cause: sutura_domain::identity::DelegationFailed::AtHop {
                    hop: 1,
                    cause: Box::new(sutura_domain::identity::DelegationFailed::NotLinked),
                },
            })
        }
    }

    #[tokio::test]
    async fn a_caller_with_no_linked_account_is_a_403_identity_not_linked_on_v1() {
        let settings = Settings::load(&Sources::defaults(Environment::Development)).expect("the test settings load");
        let app = crate::testing::serving(bundle(), crate::testing::fake_warehouse(), LinksNoAccount, settings, None);
        let (status, body) = crate::testing::call(
            &app,
            crate::testing::request("POST", "/v1/query", None, Body::from(crate::testing::A_QUESTION)),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert!(body.contains(r#""code":"identity_not_linked""#), "{body}");
    }

    async fn ask_billing(payer: &str) -> (StatusCode, String) {
        let settings = Settings::load(&Sources::defaults(Environment::Development)).expect("the test settings load");
        let app = crate::testing::serving(
            bundle(),
            crate::testing::fake_warehouse(),
            crate::testing::broker(),
            settings,
            None,
        );
        let mut request = crate::testing::request("POST", "/v1/query", None, Body::from(crate::testing::A_QUESTION));
        drop(request.headers_mut().insert(
            "sutura-bill-to",
            axum::http::HeaderValue::from_str(payer).expect("a test header value is a header value"),
        ));
        crate::testing::call(&app, request).await
    }

    #[tokio::test]
    async fn a_bill_to_header_that_is_not_an_account_is_a_400_naming_the_header() {
        let (status, body) = ask_billing("sales dev").await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(body.contains(r#""code":"unusable_bill_to""#), "{body}");
        assert!(body.contains("Sutura-Bill-To") && !body.contains("sales dev"), "{body}");
    }

    #[tokio::test]
    async fn a_payer_named_on_a_source_that_bills_none_is_refused_never_dropped() {
        let (status, body) = ask_billing("caller-pays-1").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert!(body.contains(r#""code":"bill_to_not_allowed""#), "{body}");
    }
}
