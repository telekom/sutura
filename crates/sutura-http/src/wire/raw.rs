//! The raw SQL tool's wire shape: what `POST /v1/sql/run` takes, and what it answers.
//!
//! Its own module for the reason `wire/refusal.rs` has one: a seam the thousand-line limit on
//! `wire.rs` does not have room for.
//!
//! It shares the discriminator's NAME (`outcome`), the `columns`/`rows` keys a row-carrying body
//! needs whichever tool produced it, and the same content-negotiation `axum::Json` gives every
//! response here - never the discriminator's VALUE, and never a provenance-shaped key. See below.
//!
//! # The discriminant, restated for this transport
//!
//! `docs/adr/0013` requires no shared discriminant VALUE and no provenance-shaped key with a
//! certified answer's - WEAKER than "no field name in common": `columns` and `rows` are the same
//! two keys on both bodies, because both carry rows and need the same two labels for them.
//!
//! [`RawOutcomeBody`] tags `outcome: "raw_rows"` / `outcome: "raw_refusal"` - never `"answer"` or
//! `"refusal"` - and carries no `provenance` or `definition_digest` key at any depth, matching
//! `sutura_mcp::wire::raw::RawContent`'s shape on the other transport.
//!
//! The two are kept equal by review, the same limit `sutura_mcp::wire` states for the certified pair.

#![expect(
    clippy::too_long_first_doc_paragraph,
    reason = "this lint's own diagnostic carries no span in this build, and bisection (disabling \
              this module clears it, re-enabling it reproduces it) places it somewhere in this \
              file's doc comments; every paragraph here is one to two source lines, so the reason \
              rather than the exact line is what this comment can state"
)]

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sutura_domain::raw::{RawOutcome, RawRefusalReason, RawStatement};

/// One raw statement, as the request body.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RunSqlBody {
    /// The literal SQL statement to run, as one statement.
    #[schema(example = "select count(*) from orders")]
    statement: String,
}

/// Why a `run_sql` request body was not a statement.
#[derive(Debug, thiserror::Error)]
pub enum MalformedStatement {
    #[error("`statement` is not a statement this deployment will attempt")]
    Statement {
        #[source]
        cause: sutura_domain::raw::InvalidRawStatement,
    },
}

impl TryFrom<RunSqlBody> for RawStatement {
    type Error = MalformedStatement;

    fn try_from(body: RunSqlBody) -> Result<Self, Self::Error> {
        Self::parse(body.statement).map_err(|cause| MalformedStatement::Statement { cause })
    }
}

/// What running a raw statement produced.
///
/// Tagged so it cannot be mistaken for a certified answer's [`super::OutcomeBody`] - see the module
/// documentation.
///
/// **The variant NAMES carry no `Raw` prefix** (`clippy::enum_variant_names` over this
/// already-`Raw`-prefixed type) - only their serialized tags do, pinned by an explicit
/// `#[serde(rename)]` on each, so no container-level `rename_all` can turn `Refusal` into the
/// certified path's own `outcome: "refusal"`, the one collision `docs/adr/0013` forbids.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(tag = "outcome")]
pub enum RawOutcomeBody {
    #[serde(rename = "raw_rows")]
    Rows {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
        /// Which identity each source a federated statement read ran as, one entry per source - beside
        /// the rows and never a `provenance`. Absent where the statement went through to one source.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        executed_as: Vec<super::LegBody>,
    },
    #[serde(rename = "raw_refusal")]
    Refusal {
        #[schema(example = "source_refused")]
        code: &'static str,
        #[schema(example = 403)]
        status: u16,
        detail: String,
    },
}

/// A raw outcome, and the status the transport says it with.
///
/// [`super::Outcome`]'s shape, over [`RawOutcome`] instead of a certified
/// [`sutura_domain::query::ToolOutcome`].
#[derive(Debug)]
pub struct RunSqlOutcome {
    status: StatusCode,
    body: RawOutcomeBody,
}

impl RunSqlOutcome {
    #[inline]
    #[must_use]
    pub const fn status(&self) -> StatusCode {
        self.status
    }

    #[inline]
    #[must_use]
    pub const fn body(&self) -> &RawOutcomeBody {
        &self.body
    }
}

impl From<RawOutcome> for RunSqlOutcome {
    fn from(outcome: RawOutcome) -> Self {
        match outcome {
            RawOutcome::Rows {
                columns,
                rows,
                executed_as,
            } => Self {
                status: StatusCode::OK,
                body: RawOutcomeBody::Rows {
                    columns,
                    rows,
                    executed_as: executed_as.as_ref().map_or_default(super::legs),
                },
            },
            RawOutcome::Refusal { reason } => {
                let status = refused_status(&reason);
                Self {
                    status,
                    body: RawOutcomeBody::Refusal {
                        code: reason.code(),
                        status: status.as_u16(),
                        detail: reason.to_string(),
                    },
                }
            }
        }
    }
}

/// The status one raw refusal comes back as.
///
/// One exhaustive match, no wildcard arm - a variant added to [`RawRefusalReason`] fails to compile
/// here until somebody decides what it is on the wire.
///
/// The same mechanism `super::refusal::refused` already holds for the certified vocabulary.
const fn refused_status(reason: &RawRefusalReason) -> StatusCode {
    match *reason {
        // 413: too much data, the same status a certified answer's row cap or volume bound uses.
        RawRefusalReason::TooManyRows { .. } | RawRefusalReason::ResultTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        // 422: the statement is well formed as far as this deployment can tell without parsing it,
        // and it did not complete - a syntax error or a constraint. `docs/adr/0022`'s
        // Decision 3 governs what the DETAIL may say once it is built; this is only the status.
        // `PolicySearchNeedsNarrowing` shares it too: the caller must narrow the statement, and
        // retrying it as is runs past the deadline again. `DeadlineExceeded` shares it, the same status the certified path's own
        // `RefusalReason::DeadlineExceeded` gets (`sutura_http::wire::refusal`): a statement this
        // deployment stopped, not a data system that failed to answer, so a caller must narrow the
        // statement rather than retry it as is.
        RawRefusalReason::StatementFailed
        | RawRefusalReason::MetadataOnlyModel { .. }
        | RawRefusalReason::UnknownTable
        | RawRefusalReason::UnknownColumn
        | RawRefusalReason::UnsupportedSyntax { .. }
        | RawRefusalReason::SourceFailed
        | RawRefusalReason::DeadlineExceeded { .. }
        | RawRefusalReason::PolicySearchNeedsNarrowing { .. } => StatusCode::UNPROCESSABLE_ENTITY,
        // 403: the data system refused it at the identity/authorization level - the same status a
        // capability this caller lacks gets, because both say "you may not do this," never "retry".
        RawRefusalReason::SourceRefused => StatusCode::FORBIDDEN,
        // 409, the status `RefusalReason::PlanNeedsTooManyLookupLegs` gets: answerable in principle, and
        // this deployment is arranged not to combine sources in one statement. The request is well
        // formed and conflicts with how this deployment is arranged, which is neither a malformed
        // request (400) nor a server fault (500), so the caller is told to ask the certified tools or
        // the operator, never to retry.
        RawRefusalReason::PlanSpansMoreThanOneSource => StatusCode::CONFLICT,
    }
}

impl IntoResponse for RunSqlOutcome {
    fn into_response(self) -> Response {
        (self.status, axum::Json(self.body)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use sutura_domain::raw::{RawOutcome, RawRefusalReason};

    use super::{RawOutcomeBody, RunSqlOutcome};

    #[test]
    fn a_raw_answer_is_two_hundred_and_shares_no_discriminant_with_a_certified_one() {
        let columns = vec![String::from("n")];
        let rows = vec![vec![String::from("1")]];
        let columns_ptr = columns.as_ptr();
        let rows_ptr = rows.as_ptr();
        let outcome = RunSqlOutcome::from(RawOutcome::Rows {
            columns,
            rows,
            executed_as: None,
        });
        assert_eq!(outcome.status(), axum::http::StatusCode::OK);
        assert!(matches!(outcome.body(), RawOutcomeBody::Rows { .. }));
        if let RawOutcomeBody::Rows { columns, rows, .. } = outcome.body() {
            assert_eq!(columns.as_ptr(), columns_ptr);
            assert_eq!(rows.as_ptr(), rows_ptr);
        }
        let rendered = serde_json::to_string(outcome.body()).expect("a raw body serializes");
        assert!(rendered.contains(r#""outcome":"raw_rows""#), "{rendered}");
        assert!(!rendered.contains(r#""outcome":"answer""#), "{rendered}");
        assert!(!rendered.contains("provenance"), "{rendered}");
        assert!(!rendered.contains("definition_digest"), "{rendered}");
    }

    /// `TooManyRows`'s status is pinned through the real router in `crate::harness::run_sql`.
    #[test]
    fn statement_refusals_and_source_refusals_have_their_statuses() {
        for (reason, status) in [
            (RawRefusalReason::ResultTooLarge, axum::http::StatusCode::PAYLOAD_TOO_LARGE),
            (
                RawRefusalReason::StatementFailed,
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                RawRefusalReason::MetadataOnlyModel {
                    model: sutura_domain::model::ModelName::parse("orders").expect("a model name"),
                },
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (RawRefusalReason::UnknownTable, axum::http::StatusCode::UNPROCESSABLE_ENTITY),
            (RawRefusalReason::UnknownColumn, axum::http::StatusCode::UNPROCESSABLE_ENTITY),
            (
                RawRefusalReason::UnsupportedSyntax {
                    construct: sutura_domain::raw::SqlConstruct::FetchFirst,
                },
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (RawRefusalReason::SourceFailed, axum::http::StatusCode::UNPROCESSABLE_ENTITY),
            (RawRefusalReason::SourceRefused, axum::http::StatusCode::FORBIDDEN),
            (
                RawRefusalReason::DeadlineExceeded { budget_seconds: 29 },
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (RawRefusalReason::PlanSpansMoreThanOneSource, axum::http::StatusCode::CONFLICT),
            (
                RawRefusalReason::PolicySearchNeedsNarrowing { ineligible: None },
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            ),
        ] {
            let outcome = RunSqlOutcome::from(RawOutcome::Refusal { reason });
            assert_eq!(outcome.status(), status, "{outcome:?}");
        }
    }
}
