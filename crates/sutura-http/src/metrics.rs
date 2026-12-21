//! The metric series the HTTP surface observes, and the one place their labels are closed.
//!
//! # It is a boundary, not a pass-through
//!
//! This module owns the transport's half of `docs/adr/0015`'s series table: the outcome counters
//! (questions by `code`, refusals by `reason`), the duration histogram, the admission series, the
//! rate-limit visibility, the unauthorized counter and the answer-rows histogram. The registry
//! lives in `sutura-runtime`; this type holds the handles and names the series. Every labeled
//! registration and update accepts `sutura_runtime::metrics::Label`; the values are chosen here
//! from the transport's own fixed code vocabulary and the complete set is registered at boot, so an
//! unknown observation cannot mint a series (Decision 5).
//!
//! # Registration is boot-only, and this type is the WHOLE of it here
//!
//! [`Metrics::install`] is the only place in this crate that registers a series, and it takes a
//! [`sutura_runtime::metrics::RegistryBuilder`] to do it - never a built
//! [`sutura_runtime::metrics::Registry`]. Five series whose value is the deployment rather than a
//! request - `sutura_engine_worker_threads`, `sutura_catalog_metrics`, when a per-replica spend
//! ceiling is configured the `sutura_spend_headroom_bytes` gauge and the
//! `sutura_spend_bytes_total` counter, and when other nodes are declared the
//! `sutura_worker_slots_wanted` gauge - are registered against the same builder by
//! [`crate::state::ServiceState::new`], which is the one place that has both the settings and the
//! served bundle. A built registry cannot be registered against, so the set is closed once the
//! builder is consumed.
//!
//! # What this does NOT hold
//!
//! The three engine-pool series `docs/adr/0015` specifies - reserved bytes, the limit and refusals -
//! are deliberately absent, following that record's own *absent rather than zero*: the pool bounds
//! the engine's own operators and nothing else, and a gauge an operator would alert on as process
//! memory is worse than no gauge. Nothing here closes that gap.

use std::time::Duration;

use sutura_app::question::{QuestionEnd, QuestionMeter};

use sutura_runtime::metrics::{Counter, Gauge, Histogram, Label, LabeledCounter, LabeledGauge, RegistryBuilder, label};

use crate::problem::Failure;

/// The bucket arrays the histograms are built with.
///
/// `DURATION` brackets the request timeout (default 30s) and the admission window; `ANSWER_ROWS`
/// brackets the row cap. Both are closed fixed arrays.
mod buckets {
    /// Seconds.
    pub(super) const DURATION: &[f64] = &[0.01, 0.05, 0.1, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0];
    /// Seconds of admission wait.
    pub(super) const ADMISSION_WAIT: &[f64] = &[0.001, 0.01, 0.1, 1.0, 5.0, 30.0];
    /// Rows.
    pub(super) const ANSWER_ROWS: &[f64] = &[1.0, 10.0, 100.0, 1000.0, 10_000.0, 100_000.0];
}

/// The closed set of `code` labels for `sutura_questions_total`.
///
/// Every label is a literal here or exactly `Failure::code`'s vocabulary, with one exception:
/// `budget_exhausted` is pulled out of the domain's `RefusalReason::code` vocabulary rather than
/// left inside the generic `refused` bucket - see [`QuestionOutcome::refused`] for why a spend
/// refusal is the one `RefusalReason` this series counts as itself. The registry APIs accept
/// [`Label`] rather than text and pre-register this whole set, so an observation outside it cannot
/// create a series. `every_failure_code_is_a_label` has the exhaustive match that makes a new
/// `Failure` variant require an explicit decision here.
pub(crate) const QUESTION_CODES: &[Label] = &[
    ANSWER,
    label("at_capacity"),
    BUDGET_EXHAUSTED,
    label("host_not_allowed"),
    label("identity_not_linked"),
    label("identity_unavailable"),
    label("insufficient_scope"),
    label("internal"),
    label("method_not_allowed"),
    label("no_randomness"),
    label("not_a_question"),
    label("rate_limited"),
    REFUSED,
    label("timeout"),
    label("too_large"),
    label("tool_not_enabled"),
    UNAUTHORIZED,
    label("unavailable"),
    label("unusable_bill_to"),
];

/// The closed set of `reason` labels for `sutura_refusals_total`: exactly `RefusalReason::code`'s
/// vocabulary, and nothing a caller wrote.
///
/// The value a refusal is counted under is the `&'static str` the wire body already carries, so the
/// transport spells no second mapping; this is only the registration list, which the registry needs
/// whole at boot. `every_refusal_code_is_a_declared_reason_label` holds every code the wire table
/// lists in it. A code the table does not list is not checked against this list, and a refusal
/// under an unregistered code counts nowhere (the registry ignores an unregistered key).
const REFUSAL_REASONS: &[Label] = &[
    label("address_outside_domains"),
    label("bill_to_not_allowed"),
    label("budget_exhausted"),
    label("credential_unavailable"),
    label("cross_model_ratio_link_ambiguous"),
    label("cross_model_ratio_without_shared_calendar"),
    label("cross_model_ratio_without_shared_dimension"),
    label("deadline_exceeded"),
    label("dimension_not_conformed"),
    label("dimension_not_filterable"),
    label("dimension_not_permitted"),
    label("dimension_value_not_allowed"),
    label("duplicate_dimension"),
    label("duplicate_metric_name"),
    label("federated_answer_not_well_formed"),
    label("federation_link_type_mismatch"),
    label("federation_not_executable"),
    label("grain_not_supported"),
    label("metric_unknown"),
    label("no_billing_project"),
    label("node_lost"),
    label("plan_needs_too_many_lookup_legs"),
    label("plan_spans_too_many_sources"),
    label("plan_tables_share_an_identifier"),
    label("question_needs_too_many_legs"),
    label("remote_leg_not_certified"),
    label("resources_exhausted"),
    label("result_too_large"),
    label("source_refused"),
    label("source_unavailable"),
    label("time_range_too_long"),
    label("too_many_dimensions"),
    label("too_many_filters"),
    label("too_many_metrics"),
    label("top_over_uncertified_rows"),
    label("workers_not_ready"),
];

const ANSWER: Label = label("answer");
const BUDGET_EXHAUSTED: Label = label("budget_exhausted");
const REFUSED: Label = label("refused");
const UNAUTHORIZED: Label = label("unauthorized");

/// The closed set of `tier` labels for the rate-limit families.
///
/// One value per limiter tier `crate::router` builds: the probe/documentation surface, the versioned
/// API, and `/metrics`. A value here that no tier passes is a series that renders zero forever.
pub(crate) const PUBLIC_TIER: Label = label("public");
pub(crate) const GENERAL_TIER: Label = label("general");
pub(crate) const METRICS_TIER: Label = label("metrics");
pub(crate) const TIERS: &[Label] = &[PUBLIC_TIER, GENERAL_TIER, METRICS_TIER];

/// The outcome a terminal question response declares to the outer accounting layer.
///
/// A response extension, rather than a body inspection: failure details remain encapsulated in
/// `ProblemBody`, and the accounting layer cannot mistake an unrelated response with the same
/// status for a question outcome.
#[derive(Debug, Clone, Copy)]
pub(crate) struct QuestionOutcome {
    code: Label,
    /// The refusal's own code, for `sutura_refusals_total`; `None` for everything that is not a
    /// refusal.
    reason: Option<Label>,
    rows: Option<usize>,
}

impl QuestionOutcome {
    pub(crate) const fn failed(failure: &Failure) -> Self {
        Self {
            code: label(failure.code()),
            reason: None,
            rows: None,
        }
    }

    /// An outcome as the port reports it. The codes of a failure are `Failure::code`'s own, so the
    /// agent surface spells no second vocabulary for what `/v1` already counts.
    fn of(end: QuestionEnd) -> Self {
        match end {
            QuestionEnd::Answered { rows } => Self::answered(rows),
            QuestionEnd::Refused { code } => Self::refused(code),
            QuestionEnd::AtCapacity => Self::failed(&Failure::AtCapacity { retry_after_seconds: 0 }),
            QuestionEnd::TimedOut => Self::failed(&Failure::Timeout),
            QuestionEnd::DataSystemUnavailable => Self::failed(&Failure::Unavailable),
            QuestionEnd::IdentityUnavailable => Self::failed(&Failure::IdentityUnavailable),
            QuestionEnd::IdentityNotLinked => Self::failed(&Failure::IdentityNotLinked),
            QuestionEnd::Internal => Self::internal(),
        }
    }

    pub(crate) const fn answered(rows: usize) -> Self {
        Self {
            code: ANSWER,
            reason: None,
            rows: Some(rows),
        }
    }

    /// `code` is the domain's own `RefusalReason::code`. On `/v1` it is
    /// [`crate::wire::RefusalBody::code`], read back off the rendered wire body rather than
    /// re-derived from the reason, so this series cannot name a code that body disagrees with; on
    /// `/mcp` it is the reason's own `code()`.
    ///
    /// Every code but `budget_exhausted` counts under the generic `refused` bucket of
    /// `sutura_questions_total`, and spend is the one refusal a deployment needs to watch approach
    /// rather than merely discover once it fires - see `docs/adr/0030`. Every code, that one
    /// included, is also counted under its own `reason` in `sutura_refusals_total`, so a refusal
    /// rate is readable per reason without widening the `code` family.
    pub(crate) fn refused(code: &'static str) -> Self {
        Self {
            code: if code == "budget_exhausted" {
                BUDGET_EXHAUSTED
            } else {
                REFUSED
            },
            reason: Some(label(code)),
            rows: None,
        }
    }

    const fn internal() -> Self {
        Self {
            code: label("internal"),
            reason: None,
            rows: None,
        }
    }

    pub(crate) fn is_unauthorized(self) -> bool {
        self.code == UNAUTHORIZED
    }
}

/// The transport's metrics handles, installed for one service state.
///
/// `Clone` is cheap and shares the same underlying atomics. The built [`sutura_runtime::metrics::Registry`]
/// is shared with the `/metrics` route separately, through the state, never through this type.
#[derive(Debug, Clone)]
pub struct Metrics {
    /// `sutura_questions_total{code}`.
    questions: LabeledCounter,
    /// `sutura_refusals_total{reason}`.
    refusals: LabeledCounter,
    /// `sutura_question_duration_seconds`.
    duration: Histogram,
    /// `sutura_execution_slots` - the capacity denominator.
    slots: Gauge,
    /// `sutura_execution_slots_in_use` - true in-flight work (a slot is held until the work ends).
    slots_in_use: Gauge,
    /// `sutura_admission_shed_total`.
    shed: Counter,
    /// `sutura_admission_wait_seconds`.
    wait: Histogram,
    /// `sutura_rate_limited_total{tier}`.
    rate_limited: LabeledCounter,
    /// `sutura_rate_limit_buckets{tier}` - how many keys a limiter tier's store is holding.
    rate_limit_buckets: LabeledGauge,
    /// `sutura_unauthorized_total`.
    unauthorized: Counter,
    /// `sutura_answer_rows`.
    answer_rows: Histogram,
}

impl Metrics {
    /// Registers every transport series against `builder`, and returns the handles to observe them.
    ///
    /// The only registration site in this crate. It takes a builder because registration is
    /// boot-only - the caller registers the deployment-wide series beside these, then builds the
    /// registry, and a built registry has no registration door.
    #[must_use]
    pub fn install(builder: &mut RegistryBuilder) -> Self {
        let questions = builder.labeled_counter("sutura_questions_total", "code", QUESTION_CODES);
        let refusals = builder.labeled_counter("sutura_refusals_total", "reason", REFUSAL_REASONS);
        let duration = builder.histogram("sutura_question_duration_seconds", buckets::DURATION);
        let slots = builder.gauge("sutura_execution_slots");
        let slots_in_use = builder.gauge("sutura_execution_slots_in_use");
        let shed = builder.counter("sutura_admission_shed_total");
        let wait = builder.histogram("sutura_admission_wait_seconds", buckets::ADMISSION_WAIT);
        let rate_limited = builder.labeled_counter("sutura_rate_limited_total", "tier", TIERS);
        let rate_limit_buckets = builder.labeled_gauge("sutura_rate_limit_buckets", "tier", TIERS);
        let unauthorized = builder.counter("sutura_unauthorized_total");
        let answer_rows = builder.histogram("sutura_answer_rows", buckets::ANSWER_ROWS);
        Self {
            questions,
            refusals,
            duration,
            slots,
            slots_in_use,
            shed,
            wait,
            rate_limited,
            rate_limit_buckets,
            unauthorized,
            answer_rows,
        }
    }

    /// The capacity denominator, reported when the bound is known.
    pub fn set_capacity(&self, bound: usize) {
        self.slots.set(bound as u64);
    }

    /// Records a slot starting; the returned guard releases it when dropped.
    ///
    /// The guard is `#[must_use]` on its type precisely so a call site has to name what it does with
    /// it: the guard must be owned by the blocking work a slot was granted for, so a caller that
    /// times out and drops the request cannot release the in-use count before the work ends.
    pub fn slot_started(&self) -> SlotGuard {
        self.slots_in_use.adjust(1);
        SlotGuard(self.slots_in_use.clone())
    }
    /// Records one question's end: a completed matched `POST /v1/query` response, or one reported
    /// by a transport through [`QuestionMeter::completed`].
    ///
    /// Code and duration move together here, so no terminal path can update one without the other.
    /// The histogram deliberately carries no outcome label.
    pub(crate) fn completed_question(&self, outcome: Option<QuestionOutcome>, elapsed: Duration) {
        let outcome = outcome.unwrap_or_else(|| {
            tracing::error!("a matched question response declared no outcome; recording it as internal");
            QuestionOutcome::internal()
        });
        self.questions.inc(outcome.code);
        if let Some(reason) = outcome.reason {
            self.refusals.inc(reason);
        }
        self.duration.observe(elapsed.as_secs_f64());
        if let Some(rows) = outcome.rows {
            // Answer rows are bounded by the domain contract. Metrics must remain non-panicking if
            // that contract is violated, so saturate before widening.
            self.answer_rows.observe(f64::from(u32::try_from(rows).unwrap_or(u32::MAX)));
        }
    }

    /// Records an unauthorized attempt. **Surface-wide, by design** - a `401` from the token gate or
    /// from `/metrics`'s own gate is a credential problem, not a question outcome, and it must not
    /// move the question family. The outer completion layer owns that accounting.
    pub fn unauthorized(&self) {
        self.unauthorized.inc();
    }

    /// Records a rate-limit refusal for a tier. **Surface-wide, by design** - the limiter stands
    /// outside the question handler and can honestly attribute only the tier it refused on. It must
    /// not move the question family itself; the route-aware completion layer does that only for a
    /// matched question response.
    pub fn rate_limited(&self, tier: Label) {
        self.rate_limited.inc(tier);
    }

    /// Records how many keys a limiter tier's store is holding.
    pub fn limiter_buckets(&self, tier: Label, count: usize) {
        self.rate_limit_buckets.set(tier, count as u64);
    }
}

/// A held execution slot being counted as in use; released when the work ends.
#[must_use]
pub struct SlotGuard(Gauge);

impl Drop for SlotGuard {
    fn drop(&mut self) {
        self.0.adjust(-1);
    }
}

/// The question series, counted through the port both transports report to.
impl QuestionMeter for Metrics {
    fn waited(&self, waited: Duration) {
        self.wait.observe(waited.as_secs_f64());
    }

    /// A slot not granted, distinct from a fault.
    ///
    /// Counts only the admission event. The question's end and duration arrive through `completed`.
    fn shed(&self) {
        self.shed.inc();
    }

    fn completed(&self, end: QuestionEnd, elapsed: Duration) {
        self.completed_question(Some(QuestionOutcome::of(end)), elapsed);
    }
}

#[cfg(test)]
mod tests {
    use sutura_runtime::metrics::RegistryBuilder;

    use super::{Metrics, QuestionOutcome};
    use crate::problem::{Detail, Failure};

    /// Every `Failure` variant is a label this module declares.
    ///
    /// The match is exhaustive with no wildcard arm, so a variant added to [`Failure`] does not
    /// compile until its code is either in `QUESTION_CODES` or explicitly argued away here. That is
    /// the mechanism the constant's own doc names, and the assertion then holds the two in step.
    #[test]
    fn every_failure_code_is_a_label() {
        let every = [
            Failure::Unauthorized,
            Failure::TokenTooLong {
                found: 8193,
                limit: 8192,
            },
            Failure::InsufficientScope {
                required: "catalog.read",
            },
            Failure::ToolNotEnabled {
                capability: "sutura:sql.run",
            },
            Failure::HostNotAllowed,
            Failure::NotAQuestion {
                detail: Detail::of(&std::io::Error::other("a bad body")),
            },
            Failure::TooLarge,
            Failure::RateLimited,
            Failure::Timeout,
            Failure::Internal,
            Failure::Unavailable,
            Failure::IdentityUnavailable,
            Failure::IdentityNotLinked,
            Failure::AtCapacity { retry_after_seconds: 1 },
            Failure::NoRandomness,
            Failure::MethodNotAllowed {
                allow: crate::problem::AllowedMethods::new([axum::http::Method::GET]),
            },
            Failure::UnusableBillTo {
                cause: crate::problem::UnusableBillTo::RawStatement,
            },
        ];
        for failure in &every {
            // No wildcard: a new failure cannot compile this test until its relationship to the
            // closed metric vocabulary is decided explicitly.
            match failure {
                Failure::Unauthorized
                | Failure::TokenTooLong { .. }
                | Failure::InsufficientScope { .. }
                | Failure::ToolNotEnabled { .. }
                | Failure::HostNotAllowed
                | Failure::NotAQuestion { .. }
                | Failure::UnusableBillTo { .. }
                | Failure::TooLarge
                | Failure::RateLimited
                | Failure::Timeout
                | Failure::Internal
                | Failure::Unavailable
                | Failure::IdentityUnavailable
                | Failure::IdentityNotLinked
                | Failure::AtCapacity { .. }
                | Failure::NoRandomness
                | Failure::MethodNotAllowed { .. } => {}
            }
            assert!(
                super::QUESTION_CODES.contains(&sutura_runtime::metrics::label(failure.code())),
                "{} is a Failure code with no declared label",
                failure.code()
            );
        }
    }

    #[test]
    fn a_saturated_row_count_does_not_panic() {
        // The contract violation is impossible on the answer path, but a metric must not be the
        // thing that aborts the process under `panic = "abort"`. This is the boundary itself.
        let mut builder = RegistryBuilder::default();
        let metrics = Metrics::install(&mut builder);
        metrics.completed_question(Some(QuestionOutcome::answered(usize::MAX)), std::time::Duration::ZERO);
        let rendered = builder.build().render();
        assert!(rendered.contains("sutura_answer_rows_count 1"), "{rendered}");
    }

    /// A spend refusal counts as `budget_exhausted`, distinct from every other refusal, which
    /// still counts as the generic `refused` bucket.
    ///
    /// Two different codes reaching two different series is the discrimination itself - a counter
    /// that simply moved on any refusal would pass a test that only checked the budget case.
    #[test]
    fn a_budget_refusal_is_counted_apart_from_other_refusals() {
        let mut builder = RegistryBuilder::default();
        let metrics = Metrics::install(&mut builder);
        metrics.completed_question(Some(QuestionOutcome::refused("budget_exhausted")), std::time::Duration::ZERO);
        metrics.completed_question(Some(QuestionOutcome::refused("metric_unknown")), std::time::Duration::ZERO);
        metrics.completed_question(Some(QuestionOutcome::refused("metric_unknown")), std::time::Duration::ZERO);
        let rendered = builder.build().render();
        assert!(
            rendered.contains("sutura_questions_total{code=\"budget_exhausted\"} 1"),
            "{rendered}"
        );
        assert!(rendered.contains("sutura_questions_total{code=\"refused\"} 2"), "{rendered}");
    }

    /// A refusal is counted under its own reason, beside the coarse `code` it already moved.
    ///
    /// The control inside the cell: an answer and a code the family was not registered with move no
    /// reason, and the unregistered one mints no series - the closed set is what keeps a label
    /// bounded.
    #[test]
    fn a_refusal_is_counted_under_its_own_reason() {
        let mut builder = RegistryBuilder::default();
        let metrics = Metrics::install(&mut builder);
        let elapsed = std::time::Duration::ZERO;
        for code in [
            "result_too_large",
            "result_too_large",
            "metric_unknown",
            "budget_exhausted",
            "not_a_reason",
        ] {
            metrics.completed_question(Some(QuestionOutcome::refused(code)), elapsed);
        }
        metrics.completed_question(Some(QuestionOutcome::answered(1)), elapsed);
        let rendered = builder.build().render();
        for expected in [
            "sutura_refusals_total{reason=\"result_too_large\"} 2",
            "sutura_refusals_total{reason=\"metric_unknown\"} 1",
            "sutura_refusals_total{reason=\"budget_exhausted\"} 1",
            "sutura_refusals_total{reason=\"source_refused\"} 0",
            "sutura_questions_total{code=\"refused\"} 4",
        ] {
            assert!(rendered.contains(expected), "{expected} is not in {rendered}");
        }
        assert!(
            !rendered.contains("not_a_reason"),
            "an unregistered reason minted a series: {rendered}"
        );
    }

    /// The agent surface's meter path: a not-linked failure counts under its own code.
    #[test]
    fn an_agent_question_from_a_caller_with_no_linked_account_counts_identity_not_linked() {
        use sutura_app::question::{QuestionEnd, QuestionMeter as _};
        use sutura_app::surface::{ErasedCause, SurfaceFailure};
        let mut builder = RegistryBuilder::default();
        let metrics = Metrics::install(&mut builder);
        let failure = SurfaceFailure::NotLinked {
            cause: ErasedCause::from("no account linked"),
        };
        metrics.completed(QuestionEnd::from(&failure), std::time::Duration::ZERO);
        let rendered = builder.build().render();
        assert!(
            rendered.contains("sutura_questions_total{code=\"identity_not_linked\"} 1"),
            "{rendered}"
        );
    }
}
