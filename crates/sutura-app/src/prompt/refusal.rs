//! Everything about a refusal, in one file.
//!
//! The table, the total match that will not compile when the domain gains a variant, the accessor a
//! composition root prints from, and the section the prompt renders.
//!
//! **Its own module because `prompt.rs` was two lines under the thousand-line limit
//! `cargo xtask max-lines` enforces and cannot exempt**, at the cut `knowledge.rs` already made
//! once, and the seam is not the line count: this is the one place `RefusalReason` is read. Nothing
//! else in the prompt looks at a governance decision at all - the rest of the document is derived
//! from the tool list and the pinned bundle - so the file that holds the refusal wording is the file
//! that holds every reader of that enum, and a variant added to the domain lands here and nowhere
//! else.
//!
//! Why the wording is strong, why an operator cannot replace it, and why a refusal lives inside the
//! `Ok` at all are argued in `prompt.rs`'s own header.

use sutura_domain::query::RefusalReason;

use super::wrap;

/// One refusal, and what an agent should do about it.
///
/// `remedy` is the load-bearing field. A refusal an agent cannot act on is a refusal it retries, so
/// every entry either says what to change or says outright that there is nothing to change and the
/// answer is to stop.
pub(super) struct Guide {
    /// The reason as the tool surface names it: the domain's own machine code for this variant,
    /// which is [`RefusalReason::code`] itself. Every transport writes the same `&'static str`, so
    /// the guide's proof of WHICH variant fired is the domain's canonical name and cannot drift
    /// from the HTTP body's `code` or the agent surface's.
    pub(super) reason: &'static str,
    /// What happened, in the caller's terms.
    pub(super) meaning: &'static str,
    /// What to do next.
    pub(super) remedy: &'static str,
}

const METRIC_UNKNOWN: Guide = Guide {
    reason: "metric_unknown",
    meaning: "no metric of that name is defined here",
    remedy: "Use a name from the metric list below, exactly as spelled. Do not try a variant \
             spelling, a plural, or a name you remember from another deployment: the list is the \
             whole of what exists.",
};

const METADATA_ONLY_MODEL: Guide = Guide {
    reason: "metadata_only_model",
    meaning: "the model is available for discovery but has no executable data source",
    remedy: "Choose a metric whose models have a declared data source, or bind this model to one.",
};

const TOO_MANY_METRICS: Guide = Guide {
    reason: "too_many_metrics",
    meaning: "more metrics than one question may carry",
    remedy: "Ask two narrower questions instead.",
};

const DIMENSION_NOT_CONFORMED: Guide = Guide {
    reason: "dimension_not_conformed",
    meaning: "a dimension does not end on the same model and column for two of the named metrics, so it cannot be used for both",
    remedy: "Ask for those metrics separately, or leave that dimension out.",
};

const QUESTION_NEEDS_TOO_MANY_LEGS: Guide = Guide {
    reason: "question_needs_too_many_legs",
    meaning: "answering would run more queries against the data systems than one question may",
    remedy: "Ask for fewer metrics at a time.",
};

const DUPLICATE_METRIC_NAME: Guide = Guide {
    reason: "duplicate_metric_name",
    meaning: "the same metric was sent twice in one question",
    remedy: "Send it once - refused rather than de-duplicated.",
};

const GRAIN_NOT_SUPPORTED: Guide = Guide {
    reason: "grain_not_supported",
    meaning: "the metric exists and does not declare that time resolution",
    remedy: "Ask at a grain the metric lists - a finer grain is a number nobody certified.",
};

const DIMENSION_NOT_PERMITTED: Guide = Guide {
    reason: "dimension_not_permitted",
    meaning: "the metric does not declare that dimension",
    remedy: "Use one of the dimensions listed under that metric.",
};

const DIMENSION_NOT_FILTERABLE: Guide = Guide {
    reason: "dimension_not_filterable",
    meaning: "the dimension can be grouped by and not filtered - it declares no value list",
    remedy: "Drop the filter and group by the dimension instead.",
};

const DIMENSION_VALUE_NOT_ALLOWED: Guide = Guide {
    reason: "dimension_value_not_allowed",
    meaning: "the value is not one the definitions declare for that dimension",
    remedy: "Use a value from that dimension's list below - the refusal will not repeat yours back.",
};

const DUPLICATE_DIMENSION: Guide = Guide {
    reason: "duplicate_dimension",
    meaning: "the same dimension was sent twice in one question",
    remedy: "Send it once - refused rather than de-duplicated.",
};

const TOO_MANY_DIMENSIONS: Guide = Guide {
    reason: "too_many_dimensions",
    meaning: "more group-by keys than one question may carry",
    remedy: "Ask a narrower question, or ask two questions.",
};

const TOO_MANY_FILTERS: Guide = Guide {
    reason: "too_many_filters",
    meaning: "more filters than one question may carry",
    remedy: "Ask a narrower question, or ask two questions.",
};

// ONE guide for three bounds, and the prose says all three rather than the row cap alone. The
// refusal carries a `ResultBound` naming which one fired, and a caller reads that in the sentence
// the transport rendered; what the prompt lists is what a refusal MEANS and what to do about it,
// and those are the same for all three - too much data, ask a narrower question. A second guide
// would put a second entry under one variant name and give an agent two paragraphs saying one
// thing.
const RESULT_TOO_LARGE: Guide = Guide {
    reason: "result_too_large",
    meaning: "the answer was too much data to certify - more rows than the cap, more than the data \
              system would return at once, or more bytes than this deployment will encode into a \
              response - and it was refused rather than cut short",
    remedy: "Narrow the period, drop a dimension, or add a filter, and ask again. Nothing partial \
             is returned and nothing will be: a total over some of the groups is a different number \
             wearing the same name. Retrying the same question returns the same refusal. The \
             refusal names a number where one exists - the row cap, or this deployment's own byte \
             ceiling - and where the data system's own bound is, there is no number to read, so \
             narrow by a visible step rather than computing one. If it names the row cap, `top` on \
             the question is the other move: rank by the measure or the period, ask for the number \
             of rows you actually want, and this deployment answers exactly that many instead of \
             refusing the unbounded question - the cap is this deployment's own bound, and whoever \
             operates it is who can say whether it moves, so report it there if it is consistently \
             too small rather than retrying past it.",
};

const TIME_RANGE_TOO_LONG: Guide = Guide {
    reason: "time_range_too_long",
    meaning: "the period asked about is longer than one question may span",
    remedy: "Split it into consecutive shorter periods and ask about each - the refusal carries both day counts.",
};

const RESOURCES_EXHAUSTED: Guide = Guide {
    reason: "resources_exhausted",
    meaning: "answering would have needed more working memory than this deployment allows",
    remedy: "Narrow the period, drop a dimension, or add a filter, and ask again. Retrying unchanged \
             returns the same refusal - the ceiling is a configured number, not an outage.",
};

const PLAN_SPANS_TOO_MANY_SOURCES: Guide = Guide {
    reason: "plan_spans_too_many_sources",
    meaning: "answering would need to read from more data systems than this deployment lets one \
              answer read (the refusal names its limit)",
    remedy: "Ask for fewer metrics at a time, or for fewer dimensions that live in other data systems.",
};

const FEDERATED_ANSWER_NOT_WELL_FORMED: Guide = Guide {
    reason: "federated_answer_not_well_formed",
    meaning: "answering this across two data systems hit a division by zero, a join key that \
              matched more than one row, a join key that can never match because the two data \
              systems store it as two different types, or a join key value that cannot be read \
              as the kind the catalog declares for it - the same question and the same rows fail \
              the same way every time",
    remedy: "Do not retry it unchanged. Ask the same metric without the dimension on the second \
             data system, or report it to a person: it is a fact about the data, not about how \
             you asked.",
};

const PLAN_TABLES_SHARE_AN_IDENTIFIER: Guide = Guide {
    reason: "plan_tables_share_an_identifier",
    meaning: "answering would read two different tables that carry the same name, and one statement \
              cannot tell them apart",
    remedy: "Try a dimension that does not need that join - it is the join that puts both tables in \
             one statement, so a question without it is still answered. If every dimension you need \
             goes through it, report it to a person: it is a fact about where the tables live, not \
             about how you asked.",
};

const PLAN_NEEDS_TOO_MANY_LOOKUP_LEGS: Guide = Guide {
    reason: "plan_needs_too_many_lookup_legs",
    meaning: "answering would need more lookup legs than this deployment serves (the refusal names its limit)",
    remedy: "Ask for fewer dimensions that live in other data systems; each join into another data system costs one lookup leg.",
};

const FEDERATION_NOT_EXECUTABLE: Guide = Guide {
    reason: "federation_not_executable",
    meaning: "this deployment has no adapter that can execute one half of a question spanning two data \
              systems, so the question cannot be answered yet",
    remedy: "Not a data system being down, so do not retry as if it were. Ask the same metric \
             without the dimension on the second data system, or report it to a person.",
};

const FEDERATION_LINK_TYPE_MISMATCH: Guide = Guide {
    reason: "federation_link_type_mismatch",
    meaning: "the crossing relationship joins two columns the catalog declares as kinds of value that do not join",
    remedy: "Nothing you can change. Report it: it is a fact about how the two columns are declared.",
};

const SOURCE_UNAVAILABLE: Guide = Guide {
    reason: "source_unavailable",
    meaning: "the data system that metric lives in is not one this deployment opened",
    remedy: "Nothing you can change. Report it to a person. This is the one refusal that looks like \
             an outage and is still not one to retry: the answer will not become available by \
             asking again.",
};

const ADDRESS_OUTSIDE_DOMAINS: Guide = Guide {
    reason: "address_outside_domains",
    meaning: "the address the identity provider gives the person you are acting for is outside the \
              domains that data system is delegated for",
    remedy: "Nothing you can change in the question, and retrying returns it again. Say so: which \
             address the identity provider sends is a setting a person changes, not you.",
};

const CREDENTIAL_UNAVAILABLE: Guide = Guide {
    reason: "credential_unavailable",
    meaning: "the person you are acting for has no access to the data system that metric lives in, \
              and this deployment will not read it under its own identity instead",
    remedy: "Nothing you can change, and this is the one refusal where that matters most: a \
             narrower question, a different grain and a shorter period all return it again. Say so, \
             and say that access to that data system is what would be needed - a person can ask for \
             it, and you cannot.",
};

const BILL_TO_NOT_ALLOWED: Guide = Guide {
    reason: "bill_to_not_allowed",
    meaning: "the request named who pays, and a source the question reaches bills no job to a payer \
              named on the request - nothing ran",
    remedy: "Ask again without naming a payer. Who may name one is this deployment's setting, not \
             something the question can change.",
};

const NO_BILLING_PROJECT: Guide = Guide {
    reason: "no_billing_project",
    meaning: "no payer could be decided for a source's job: no group of the caller's is mapped to a \
              billing project, the question reads more than one project, and no payer was named - nothing \
              ran",
    remedy: "Ask a question over the tables of one project, or name a payer where the source allows one. \
             Which groups map to a payer is this deployment's setting.",
};

const SOURCE_REFUSED: Guide = Guide {
    reason: "source_refused",
    meaning: "the data system itself refused the question because the identity it would run as is \
              not permitted to ask it - an authorization decision made there, not an outage",
    remedy: "Nothing you can change in the question, and retrying it will be refused again at the \
             same place: this is not a data system being down and it is not waiting out. Report it \
             to the person you are acting for, and say that access to that data system is what \
             would be needed.",
};

const DEADLINE_EXCEEDED: Guide = Guide {
    reason: "deadline_exceeded",
    meaning: "this deployment stopped the question after its configured time budget, rather than \
              let it keep running",
    remedy: "Narrow the period, drop a dimension, or add a filter, and ask again. Retrying unchanged \
             returns the same refusal - the budget is a configured number, not an outage.",
};

// One of the three guides that say wait rather than narrow, `WORKERS_NOT_READY` and `NODE_LOST` the
// others - every other entry either has a change that helps or has none at all, and most of the
// time the SAME question, unmodified, becomes answerable once the window resets (`docs/adr/0030`).
// The one exception the remedy below states: a question whose OWN estimate already exceeds the
// ceiling is refused every window, forever, and waiting is the false remedy there - narrowing is
// the true one.
const BUDGET_EXHAUSTED: Guide = Guide {
    reason: "budget_exhausted",
    meaning: "the person you are acting for has spent this deployment's per-replica byte ceiling \
              for the current window",
    remedy: "Usually, do not narrow the question: the ceiling is about how much has already been \
             spent, not about this question's shape, so wait for the window named in the refusal \
             to reset and ask exactly the same question again. If the SAME question is refused \
             again immediately after a fresh window starts, its own estimate is over the ceiling \
             by itself - waiting will never help that case, and narrowing the question is the only \
             remedy.",
};

// A guide that says wait rather than narrow: nothing about the question is wrong, and the nodes it
// needs were still starting. Refused only when none was, so asking again is not a loop.
const WORKERS_NOT_READY: Guide = Guide {
    reason: "workers_not_ready",
    meaning: "the question needed other nodes of this deployment to answer, and none was ready in time",
    remedy: "Do not narrow the question: wait a few seconds and ask exactly the same question again. \
             If it is refused the same way repeatedly, report it to a person - this deployment has no \
             nodes to answer it with.",
};

// The last guide that says wait rather than narrow: nothing about the question is wrong, and asked
// again it is planned across the nodes there then.
const NODE_LOST: Guide = Guide {
    reason: "node_lost",
    meaning: "a node of this deployment the question was planned across could not be reached while it ran",
    remedy: "Do not narrow the question: ask exactly the same question again. If it is refused the same \
             way repeatedly, report it to a person - a node of this deployment keeps going away.",
};

const TOP_OVER_UNCERTIFIED_ROWS: Guide = Guide {
    reason: "top_over_uncertified_rows",
    meaning: "the question spans two data systems and asks for a ranked, bounded result, but the \
              combined set before ranking already reached this deployment's row ceiling - so the \
              top rows of that set would not be the top rows of the dimension",
    remedy: "Narrow the period, add a filter, or ask for a dimension that sits on the metric's own \
             data system instead of the second one - that shape ranks exactly, before the combine, \
             and never reaches this ceiling. Retrying the same question unchanged returns the same \
             refusal: this is a configured bound, not a passing outage, and only whoever operates \
             this deployment can raise it.",
};

// The two-fact guides are one line each on purpose: the rendered prompt sits at the
// thousand-line cap `cargo xtask max-lines` holds, and wrapped entries crossed it.
const CROSS_MODEL_RATIO_WITHOUT_SHARED_CALENDAR: Guide = Guide {
    reason: "cross_model_ratio_without_shared_calendar",
    meaning: "a two-fact ratio declaring no shared calendar",
    remedy: "Nothing you can change in the question. Report it: the metric needs a shared calendar declared.",
};

const CROSS_MODEL_RATIO_WITHOUT_SHARED_DIMENSION: Guide = Guide {
    reason: "cross_model_ratio_without_shared_dimension",
    meaning: "not grouped by only a shared dimension",
    remedy: "Group only by a dimension both fact models link to; if the metric has none, report it.",
};

const CROSS_MODEL_RATIO_LINK_AMBIGUOUS: Guide = Guide {
    reason: "cross_model_ratio_link_ambiguous",
    meaning: "a two-fact ratio whose second model does not name one relationship for each lookup leg",
    remedy: "Ask for fewer dimensions from one remote model: leaving out one of two that reach it, or all of them, can plan it. If the question needs them, report it: the catalog has to say which relationship serves which dimension.",
};

// Never reached by an agent this prompt is written for: running a remote leg is not a tool either
// transport offers. Kept here anyway so this match stays exhaustive against `RefusalReason`.
const REMOTE_LEG_NOT_CERTIFIED: Guide = Guide {
    reason: "remote_leg_not_certified",
    meaning: "a remote leg named a source this node does not certify or does not run a leg through",
    remedy: "Nothing you can change: this is a node-to-node refusal, not a question this prompt asks. \
             Report it to the person you are acting for.",
};

/// Every refusal a caller can be given, in the order the prompt lists them.
///
/// Ordered so the ones an agent can act on come first and the two it cannot come last, because a
/// reader who stops early should have read the actionable ones.
///
/// The exhaustiveness mechanism is `guide_for` below: a total match over every `RefusalReason`
/// variant, so a variant added to the domain does not compile until somebody opens this file. *What
/// that does not force is `sutura_domain::query::every_refusal` gaining a member, so the set equality
/// `prompt::tests` asserts against it is a second net rather than the first.*
pub(super) const GUIDES: &[&Guide] = &[
    &METRIC_UNKNOWN,
    &METADATA_ONLY_MODEL,
    &TOO_MANY_METRICS,
    &DIMENSION_NOT_CONFORMED,
    &DUPLICATE_METRIC_NAME,
    &GRAIN_NOT_SUPPORTED,
    &DIMENSION_NOT_PERMITTED,
    &DIMENSION_NOT_FILTERABLE,
    &DIMENSION_VALUE_NOT_ALLOWED,
    &DUPLICATE_DIMENSION,
    &TOO_MANY_DIMENSIONS,
    &TOO_MANY_FILTERS,
    &RESULT_TOO_LARGE,
    &TIME_RANGE_TOO_LONG,
    // Actionable, and last of the actionable ones: the remedy is the same narrowing
    // `ResultTooLarge` asks for, and an agent reaching this one has already read that.
    &RESOURCES_EXHAUSTED,
    // Actionable, and grouped with `ResourcesExhausted` for the same reason: a configured bound
    // this deployment enforces, not a passing outage, and the same narrowing remedy.
    &DEADLINE_EXCEEDED,
    // Grouped with the two configured-bound refusals above it rather than with the two an agent
    // cannot act on at all: there IS a move, and only it and the two entries after it have this
    // one - wait, do not narrow.
    &BUDGET_EXHAUSTED,
    &WORKERS_NOT_READY,
    &NODE_LOST,
    &PLAN_SPANS_TOO_MANY_SOURCES,
    &QUESTION_NEEDS_TOO_MANY_LEGS,
    &PLAN_NEEDS_TOO_MANY_LOOKUP_LEGS,
    &FEDERATION_NOT_EXECUTABLE,
    &FEDERATION_LINK_TYPE_MISMATCH,
    // With the federation family, for the same reason: the move is to drop the second-source
    // dimension, and it is not a passing outage.
    &FEDERATED_ANSWER_NOT_WELL_FORMED,
    // With the federation family: the move is again to narrow the question, and this one is a
    // configured bound rather than a missing capability - `top` DID rank the answer, it ranked a
    // set the ceiling had already cut.
    &TOP_OVER_UNCERTIFIED_ROWS,
    // Actionable, and the reason it sits after the source-count refusals rather than with the
    // narrowing ones: the move is to drop a JOIN rather than to narrow anything, and an agent
    // reaching it has already read that a refusal about the plan's shape is not one to retry
    // unchanged.
    &PLAN_TABLES_SHARE_AN_IDENTIFIER,
    // With the plan-shape family above it, for the same reason: the move is not to narrow anything,
    // it is to ask a different metric, and an agent reaching it has already read that a refusal
    // about the plan's shape is not one to retry unchanged.
    &CROSS_MODEL_RATIO_WITHOUT_SHARED_CALENDAR,
    &CROSS_MODEL_RATIO_WITHOUT_SHARED_DIMENSION,
    &CROSS_MODEL_RATIO_LINK_AMBIGUOUS,
    &SOURCE_UNAVAILABLE,
    &SOURCE_REFUSED,
    &BILL_TO_NOT_ALLOWED,
    &NO_BILLING_PROJECT,
    &CREDENTIAL_UNAVAILABLE,
    &ADDRESS_OUTSIDE_DOMAINS,
    // Never reached by an agent this prompt serves: no tool this surface offers names a remote leg.
    &REMOTE_LEG_NOT_CERTIFIED,
];

/// The guide for one refusal.
///
/// **This match exists in order not to compile.** It is total, so a variant added to
/// [`RefusalReason`] is a compile error here until somebody writes the guidance for it - which is
/// what makes the refusal section unable to fall silently behind the domain.
///
/// It used to live in `prompt::tests` under `#[cfg(test)]`, on the reasoning that nothing in the rendered
/// output needs an instance of a refusal. That stopped being true when a composition root needed the
/// same two sentences to print a refused question with: a second match in the binary would have been
/// a second table to keep in step, and a third copy of prose that already exists here and on the HTTP
/// surface. Moved rather than copied, so there is still exactly one match.
pub(super) const fn guide_for(reason: &RefusalReason) -> &'static Guide {
    match *reason {
        RefusalReason::MetadataOnlyModel { .. } => &METADATA_ONLY_MODEL,
        RefusalReason::MetricUnknown { .. } => &METRIC_UNKNOWN,
        RefusalReason::TooManyMetrics { .. } => &TOO_MANY_METRICS,
        RefusalReason::DuplicateMetricName { .. } => &DUPLICATE_METRIC_NAME,
        RefusalReason::GrainNotSupported { .. } => &GRAIN_NOT_SUPPORTED,
        RefusalReason::DimensionNotPermitted { .. } => &DIMENSION_NOT_PERMITTED,
        RefusalReason::DimensionNotConformed { .. } => &DIMENSION_NOT_CONFORMED,
        RefusalReason::DimensionNotFilterable { .. } => &DIMENSION_NOT_FILTERABLE,
        RefusalReason::DimensionValueNotAllowed { .. } => &DIMENSION_VALUE_NOT_ALLOWED,
        RefusalReason::DuplicateDimension { .. } => &DUPLICATE_DIMENSION,
        RefusalReason::TooManyDimensions { .. } => &TOO_MANY_DIMENSIONS,
        RefusalReason::TooManyFilters { .. } => &TOO_MANY_FILTERS,
        RefusalReason::ResultTooLarge { .. } => &RESULT_TOO_LARGE,
        RefusalReason::TimeRangeTooLong { .. } => &TIME_RANGE_TOO_LONG,
        RefusalReason::ResourcesExhausted { .. } => &RESOURCES_EXHAUSTED,
        RefusalReason::QuestionNeedsTooManyLegs { .. } => &QUESTION_NEEDS_TOO_MANY_LEGS,
        RefusalReason::PlanNeedsTooManyLookupLegs { .. } => &PLAN_NEEDS_TOO_MANY_LOOKUP_LEGS,
        RefusalReason::FederationNotExecutable => &FEDERATION_NOT_EXECUTABLE,
        RefusalReason::FederationLinkTypeMismatch { .. } => &FEDERATION_LINK_TYPE_MISMATCH,
        RefusalReason::FederatedAnswerNotWellFormed { .. } => &FEDERATED_ANSWER_NOT_WELL_FORMED,
        RefusalReason::PlanTablesShareAnIdentifier { .. } => &PLAN_TABLES_SHARE_AN_IDENTIFIER,
        RefusalReason::PlanSpansTooManySources { .. } => &PLAN_SPANS_TOO_MANY_SOURCES,
        RefusalReason::SourceUnavailable { .. } => &SOURCE_UNAVAILABLE,
        RefusalReason::SourceRefused { .. } => &SOURCE_REFUSED,
        RefusalReason::BillToNotAllowed { .. } => &BILL_TO_NOT_ALLOWED,
        RefusalReason::NoBillingProject { .. } => &NO_BILLING_PROJECT,
        RefusalReason::CredentialUnavailable { .. } => &CREDENTIAL_UNAVAILABLE,
        RefusalReason::AddressOutsideDomains { .. } => &ADDRESS_OUTSIDE_DOMAINS,
        RefusalReason::DeadlineExceeded { .. } => &DEADLINE_EXCEEDED,
        RefusalReason::BudgetExhausted { .. } => &BUDGET_EXHAUSTED,
        RefusalReason::TopOverUncertifiedRows { .. } => &TOP_OVER_UNCERTIFIED_ROWS,
        RefusalReason::CrossModelRatioWithoutSharedCalendar { .. } => &CROSS_MODEL_RATIO_WITHOUT_SHARED_CALENDAR,
        RefusalReason::CrossModelRatioWithoutSharedDimension { .. } => &CROSS_MODEL_RATIO_WITHOUT_SHARED_DIMENSION,
        RefusalReason::CrossModelRatioLinkAmbiguous { .. } => &CROSS_MODEL_RATIO_LINK_AMBIGUOUS,
        RefusalReason::RemoteLegNotCertified { .. } => &REMOTE_LEG_NOT_CERTIFIED,
        RefusalReason::WorkersNotReady { .. } => &WORKERS_NOT_READY,
        RefusalReason::NodeLost => &NODE_LOST,
    }
}

/// What a refusal means and what to do about it: `(meaning, remedy)`, in the order the prompt renders
/// them.
///
/// **The accessor a composition root prints from, and it publishes no new prose.** `sutura-cli` used
/// to hand a person the Rust `Debug` of a governance decision, which names the variant and says
/// nothing about what to do; the wording it needed was already written twice - here for the
/// agent-facing prompt, and on the HTTP surface for a client - so this is a third READER of the first
/// table rather than a third table.
///
/// `&'static str` because [`GUIDES`] owns the wording: nothing here composes a message and nothing
/// here reads the refusal's own fields. A caller that wants those still has the [`RefusalReason`] it
/// passed in.
#[must_use]
pub const fn guidance(reason: &RefusalReason) -> (&'static str, &'static str) {
    let guide = guide_for(reason);
    (guide.meaning, guide.remedy)
}

/// The refusal section, which is the one an agent most needs and most often lacks.
pub(super) fn refusals() -> String {
    let mut lines = vec![
        String::from("## A refusal is an answer, not an error\n"),
        String::from(REFUSAL_INTRO),
        String::new(),
        String::from("Every reason you can be given, and what to do about each:\n"),
    ];
    for guide in GUIDES {
        lines.push(wrap("- ", &format!("**{}** - {}.", guide.reason, guide.meaning), "  "));
        lines.push(wrap("  ", guide.remedy, "  "));
    }
    lines.join("\n")
}

const REFUSAL_INTRO: &str = "\
A declined question was answered with a `refusal`: a typed reason and one sentence saying what to
change. It is not a timeout, outage, or malformed request.

**Over HTTP a refusal arrives with an error status**, but it is still a governed answer. Act on the
body's machine-readable `code`, listed below in lower case with underscores.

**Do not retry a refused question unchanged.** Repeating the same question will not change the
answer, and a loop that keeps asking is a loop that consumes the deployment's budget to learn
nothing. Either change the question in the specific way the reason names, or tell the user what was
declined and why. Never report a refusal to a user as a failure of the system, and never describe it
as a temporary problem.

A refusal never echoes your own text back. `DimensionValueNotAllowed` names the dimension and stops
there, so treat the lists in this document as the authority on what a value may be.";
