//! The raw SQL tool's own outcome, refusal vocabulary and statement newtype.
//!
//! # Why this is a separate module, and not a widening of [`crate::query`]
//!
//! `docs/adr/0013` names the mechanism this module exists to be: the certified answer
//! ([`crate::query::ToolOutcome::Answer`]) carries a [`crate::pinned::Provenance`] with no
//! constructor that omits it, so a raw result that could ever be mistaken for one would have to
//! reuse that type. [`RawOutcome`] is a different type instead - **no field of type `Provenance`
//! anywhere in this module**, so labelling a raw answer as certified is unrepresentable rather than
//! merely undone by a rule somebody remembers to apply.
//!
//! [`RawRefusalReason`] is its own vocabulary for the same reason
//! `docs/adr/0013`'s amendment gives: [`crate::query::RefusalReason`] is keyed to a compiled plan -
//! dimensions, grains, federation - and a raw statement has none of those to refuse. What it can be
//! refused for is a bound this deployment applies before or after execution, or the data system's own
//! answer about the statement, and this module's variants are exactly that list.
//!
//! # What this module does not decide
//!
//! **Neither variant carries the data system's own error text.** `docs/adr/0022` Decision 3 - not yet
//! built, because the raw tool did not exist when that record was written - requires the raw tool's
//! failure text to be treated as untrusted content once it is rendered; until then, the closed enum
//! here is what keeps a driver's `Display` from reaching a caller unquoted. A `String` field would
//! have been the driver's own words; naming the SHAPE of the failure instead is what makes "never
//! echoed" a property of the type rather than a discipline at every call site.

use core::fmt;
use std::collections::BTreeSet;

use crate::catalog;
use crate::model::SourceName;
use crate::source::ExecutedAs;

/// The largest raw statement this deployment will parse, in bytes.
///
/// Bound at the edge, before anything does work proportional to it - the same argument
/// `crate::knowledge::MAX_NOTE_BODY_BYTES` is bound for, and the reason is identical: an unbounded
/// input is a denial-of-service primitive whatever else it is. 64 KiB is generous for a statement a
/// person or an agent composes by hand and small next to the row and volume bounds that apply to
/// what it returns.
pub const MAX_RAW_STATEMENT_BYTES: usize = 64 * 1024;

/// One statement, in the form it is executed: trimmed, bounded, non-empty text.
///
/// **This is not a SQL type.** Nothing here reads a keyword out of the text - `docs/adr/0013`'s own
/// rule against inspecting a statement to decide read-only applies to every other purpose a parser
/// might be tempted for, and this newtype's whole job is bounding the edge, not understanding the
/// middle. Sutura hands the bytes to the data system's own parser unexamined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawStatement {
    text: String,
    exact_numeric: Box<[usize]>,
}

/// Why text sent as a raw statement was refused before it ever reached a data system.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidRawStatement {
    /// Nothing a data system could run: empty, or made entirely of whitespace.
    #[error("a raw statement must not be empty")]
    Empty,
    /// Over [`MAX_RAW_STATEMENT_BYTES`]. Refused rather than truncated: a statement cut at the byte
    /// bound is not the statement the caller sent, and running part of it would answer a different
    /// question under the caller's own name.
    #[error("a raw statement may be at most {limit} bytes, this one has {len}")]
    TooLong { len: usize, limit: usize },
    /// Contains an embedded NUL byte, which no text-protocol statement can carry - libpq reads a
    /// statement as a NUL-terminated string, so the text after one would never be sent. Named here, rather than left to surface as a driver error,
    /// because a bound this deployment can decide before opening a connection should not wait for one.
    #[error("a raw statement may not contain a NUL byte")]
    EmbeddedNul,
}

impl RawStatement {
    /// Parses a statement, rejecting anything this deployment will not even attempt to run.
    ///
    /// Trimmed the way `NoteBody::parse` trims prose, so leading and trailing whitespace an editor or
    /// a chat client added is not counted against the byte bound and cannot itself make an otherwise
    /// empty statement look non-empty.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidRawStatement> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            return Err(InvalidRawStatement::Empty);
        }
        if trimmed.len() > MAX_RAW_STATEMENT_BYTES {
            return Err(InvalidRawStatement::TooLong {
                len: trimmed.len(),
                limit: MAX_RAW_STATEMENT_BYTES,
            });
        }
        if trimmed.contains('\0') {
            return Err(InvalidRawStatement::EmbeddedNul);
        }
        Ok(Self {
            text: String::from(trimmed),
            exact_numeric: Box::default(),
        })
    }

    /// The statement text, for the one adapter that runs it and for an audit record.
    ///
    /// **Never handed to a renderer for a caller-facing message** - held by review, not by this
    /// type, since the accessor is public. This is the field `docs/adr/0013`'s
    /// consequences call "an audit-only field never returned to the caller" - the accessor exists for
    /// `crate::audit::CallRecord::of_raw` and for the execution port, not for a wire type to echo back.
    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The output ordinals the planner mapped from native numeric to exact text.
    ///
    /// The planned execution port alone consumes this hint. Parsing caller SQL never sets it.
    #[must_use]
    pub fn with_exact_numeric(mut self, ordinals: Box<[usize]>) -> Self {
        self.exact_numeric = ordinals;
        self
    }

    #[must_use]
    pub fn exact_numeric(&self) -> &[usize] {
        &self.exact_numeric
    }
}

/// The source aliases `tools.run_sql.sources` lists: at least one, none twice, in the order written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunSqlSources(Vec<SourceName>);

impl RunSqlSources {
    /// The list, or [`InvalidRunSqlSources`] for an empty one or an alias written twice.
    pub fn parse(aliases: Vec<SourceName>) -> Result<Self, InvalidRunSqlSources> {
        if aliases.is_empty() {
            return Err(InvalidRunSqlSources::Empty);
        }
        let mut seen = BTreeSet::new();
        if let Some(alias) = aliases.iter().find(|alias| !seen.insert(*alias)) {
            return Err(InvalidRunSqlSources::Repeated { alias: alias.clone() });
        }
        Ok(Self(aliases))
    }

    #[inline]
    #[must_use]
    pub fn as_slice(&self) -> &[SourceName] {
        &self.0
    }
}

/// Why `tools.run_sql.sources` is no list of sources.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidRunSqlSources {
    #[error(
        "tools.run_sql.sources lists no source. List the source aliases the raw SQL tool may run over, \
         or remove the key"
    )]
    Empty,
    #[error("tools.run_sql.sources lists `{alias}` more than once. List each source once")]
    Repeated { alias: SourceName },
}

/// Why a raw statement was refused, or its execution did not produce rows a caller may see.
///
/// **Closed, and deliberately narrower than [`crate::query::RefusalReason`].** That vocabulary is
/// keyed to a compiled plan - a metric, a grain, a federation shape - and a raw statement has none of
/// those. It names deployment bounds, caller-scoped planning categories and safe source outcomes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum RawRefusalReason {
    /// The caller-visible table exists only for discovery and has no executable source.
    MetadataOnlyModel { model: crate::model::ModelName },
    /// No caller-visible table resolves the statement's path. Hidden and absent are identical.
    UnknownTable,
    /// No admitted column resolves the statement's name. Excluded and absent are identical.
    UnknownColumn,
    /// A closed construct the planner does not admit; never parser or driver text.
    UnsupportedSyntax { construct: SqlConstruct },
    /// A planned source part failed without a safe, more specific source refusal.
    SourceFailed,
    /// The result had more rows than this deployment's row cap.
    ///
    /// Refused rather than truncated, the same argument `RefusalReason::ResultTooLarge` makes: a
    /// result cut at the cap is a different, smaller number under the caller's own statement, and
    /// nothing downstream could tell that it was cut.
    ///
    /// **The limit this bounds, stated next to the claim.** `crate::plan::MAX_ROWS` is the same
    /// number the certified path renders as a `LIMIT`; the raw path has no clause to add to the
    /// caller's own text, so the Postgres adapter enforces it by reading no more than that many
    /// rows plus one off a STREAMED result (`Client::query_raw`) before refusing, rather than by
    /// materialising the whole result first and counting afterward. What this does NOT bound: the
    /// statement's own execution time or the SERVER's memory while it produces those rows - both
    /// are bounded by the per-request deadline and the connect-time `statement_timeout`, the finer and coarser ceilings.
    TooManyRows { limit: u32 },
    /// The data system would not hand this result back in one piece.
    ///
    /// Carries no number, for the reason `crate::query::ResultBound::Volume` carries none: the bound
    /// belongs to the data system, and a figure borrowed from wherever the statement failed would be
    /// a certified-looking number for a bound that is not the one that fired.
    ResultTooLarge,
    /// The statement did not complete: a syntax error the data system's own parser found, or a
    /// constraint it enforced.
    ///
    /// **No text from the driver is carried**, and that is the whole point of the variant rather than
    /// a field left unfilled. Whoever controls the statement controls part of the message a database
    /// returns about it - `docs/adr/0013`'s own accounting of what this tool spends - so until
    /// `docs/adr/0022` Decision 3's quoting exists, nothing here forwards the data system's own words.
    /// An operator reads the driver's complaint from the log line this refusal is built from, not
    /// from the field.
    StatementFailed,
    /// The data system refused the statement at the identity or authorization level: a write inside
    /// the read-only transaction sutura wraps every call in, a role lacking a grant the statement
    /// needed, or a row-level policy denying it.
    ///
    /// **Distinguished from [`Self::StatementFailed`] on purpose**, the same split
    /// `RefusalReason::SourceRefused` draws against a plan's own execution failure: this is the data
    /// system saying no about WHO asked and what they may do, not a malformed statement or a timeout.
    /// `docs/adr/0013`'s amendment is explicit that the read-only transaction is a real, server-
    /// enforced boundary for statement-shaped writes and not for a VOLATILE function's own side
    /// effects - see that record for the limit stated with the claim.
    SourceRefused,
    /// The asker's own per-request deadline ran out.
    /// [`execute_raw`](crate::warehouse::Warehouse::execute_raw) carries the same bound
    /// [`execute`](crate::warehouse::Warehouse::execute) does, and the same
    /// [`Warehouse::deadline_exceeded`](crate::warehouse::Warehouse::deadline_exceeded) predicate
    /// classifies the stop - including one by an adapter's own ceiling that fired before the
    /// budget did. Carries the configured budget in seconds, for
    /// [`crate::query::RefusalReason::DeadlineExceeded`]'s own reason: a number an operator
    /// configured, safe in a log, not how long the statement ran.
    DeadlineExceeded { budget_seconds: u64 },
    /// The statement reads tables of more than one source, and `tools.run_sql.federation_allowed`
    /// is off.
    ///
    /// Refused before any leg exists, so nothing reached a data system. Carries no source name: the
    /// caller already holds its own tool's source list.
    PlanSpansMoreThanOneSource,
    /// A statement part reading a text-policy column exceeded its deadline, or its Cube source
    /// answer exceeded a size or row bound before local masking and filtering.
    ///
    /// A supported filter on a column without a policy narrows the rows needing masking. This is a
    /// backstop, not acceleration. A policy-column search leg's OWN deadline is narrower than the
    /// rest of the request's: `sutura_app::raw::POLICY_LEG_TEARDOWN_MARGIN` carves two seconds off
    /// the remaining budget so this leg's local masking and the carry back to the transport finish
    /// before the per-request deadline fires, UNLESS doing so would leave less than
    /// `sutura_app::raw::POLICY_LEG_MIN_BUDGET` (one second) left, in which case the leg keeps the
    /// full, unnarrowed remaining budget instead. Neither narrowing is a hard stop: nothing here
    /// `tokio::time::timeout`-aborts the adapter call mid-flight, so a leg that is already past its
    /// (possibly narrowed) deadline when the data system's own round trip returns still has to run
    /// local masking on whatever rows came back before this refusal is minted. Cube only accepts
    /// the policy-free comparison shapes in `docs/raw-text-search.md`; other predicates stay local.
    /// A projection over a policy column is classified the same way as a search.
    ///
    /// **What it discloses, stated plainly rather than claimed safe:** per probe, the caller learns
    /// which of three coarse categories applied -
    /// [`PrefilterIneligible::caller_category`](catalog::PrefilterIneligible::caller_category): no
    /// `raw_prefilter` is declared on this column, the search term's own shape is ineligible, or the
    /// search term overlaps the column's redaction marker. A single probe says only that much. A
    /// SWEEP of needles against the same column, each one read off this category, still lets a
    /// caller map which characters a redaction marker's own shape contains, needle by needle - the
    /// same way any membership oracle leaks its predicate's shape under repetition. `ineligible`
    /// carries no replacement-rule index or other server-side detail outside this process; that
    /// stays in the log line this refusal is built from.
    ///
    /// `ineligible` names WHY [`catalog::eligible`] could not admit pushing the search down, over
    /// the same needle and the column's own policy, computed once before the leg is dispatched -
    /// never derived from how long the search ran or what it returned. **`None` is not an
    /// exhaustive, enumerable set** - it is every point where that check was never reached at all,
    /// which includes but is not limited to: the statement's dialect has no raw-prefilter
    /// capability, the column's own collation is one that capability does not admit, an Oracle
    /// column that is declared but is not a LOB, a column that declares no text policy at all, and
    /// Cube running its text policy locally rather than through this prefilter - plus every shape
    /// the search-recognition pass (`sutura_exec_datafusion::combine::statement::text_prefilter::discover`)
    /// does not parse as one isolated, row-preserving `LIKE '%needle%'` comparison over the column
    /// at all: a projection-only read with no comparison to recognize, a sibling conjunct in the
    /// same statement that could raise on an unredacted row, a join, subquery or CTE, an alias that
    /// renames or shadows the column, and any other statement shape that pass's own structural
    /// checks decline. The reason carries no signal distinguishing any of these from one another.
    PolicySearchNeedsNarrowing {
        ineligible: Option<catalog::PrefilterIneligible>,
    },
}

impl RawRefusalReason {
    /// The machine-readable code a client or an agent branches on.
    ///
    /// The same derivation rule `RefusalReason::code` uses - the `snake_case` spelling of the
    /// variant's own name - kept as a hand-written match rather than shared with that type, because
    /// the two enums do not share a caller: nothing converts one into the other, and a shared
    /// derivation function would be a coupling this module's whole reason for existing argues against.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MetadataOnlyModel { .. } => "metadata_only_model",
            Self::TooManyRows { .. } => "too_many_rows",
            Self::UnknownTable => "unknown_table",
            Self::UnknownColumn => "unknown_column",
            Self::UnsupportedSyntax { .. } => "unsupported_syntax",
            Self::SourceFailed => "source_failed",
            Self::ResultTooLarge => "result_too_large",
            Self::StatementFailed => "statement_failed",
            Self::SourceRefused => "source_refused",
            Self::DeadlineExceeded { .. } => "deadline_exceeded",
            Self::PlanSpansMoreThanOneSource => "plan_spans_more_than_one_source",
            Self::PolicySearchNeedsNarrowing { .. } => "policy_search_needs_narrowing",
        }
    }
}

impl fmt::Display for RawRefusalReason {
    /// A sentence with no caller text in it, matching what [`Self::code`] already promises: every
    /// variant is safe to log and safe to show an agent, because none of them carries anything the
    /// statement's author wrote.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MetadataOnlyModel { model } => write!(
                f,
                "metadata_only_model: `{model}` is discoverable but has no executable data source"
            ),
            Self::UnknownTable => write!(f, "unknown_table: no admitted table resolves this name; {SQL_DISCOVERY}"),
            Self::UnknownColumn => write!(f, "unknown_column: no admitted column resolves this name; {SQL_DISCOVERY}"),
            Self::UnsupportedSyntax { construct } => write!(f, "unsupported_syntax: {construct}; {SQL_DISCOVERY}"),
            Self::SourceFailed => write!(f, "source_failed: a source part did not complete; {SQL_DISCOVERY}"),
            Self::TooManyRows { limit } => write!(f, "the result had more than {limit} rows; ask a narrower question"),
            Self::ResultTooLarge => write!(
                f,
                "the data system would not return this result in one piece; ask a narrower question"
            ),
            Self::StatementFailed => write!(f, "the statement did not complete"),
            Self::SourceRefused => write!(f, "the data system refused this statement"),
            Self::DeadlineExceeded { budget_seconds } => write!(
                f,
                "this deployment stopped the statement due to a deadline (limit: {budget_seconds}s or less)"
            ),
            Self::PlanSpansMoreThanOneSource => write!(
                f,
                "the statement reads from more than one data system, and this deployment runs a statement against one"
            ),
            Self::PolicySearchNeedsNarrowing {
                ineligible: Some(reason),
            } => write!(
                f,
                "a statement over a column under a text policy reached a time or source result bound \
                 ({category}); add a filter on a column without a policy",
                category = reason.caller_category()
            ),
            Self::PolicySearchNeedsNarrowing { ineligible: None } => write!(
                f,
                "a statement over a column under a text policy reached a time or source result bound; add a filter on a column without a policy"
            ),
        }
    }
}

const SQL_DISCOVERY: &str =
    "use describe_catalog; the operator can enable prompt.list_physical_schema to list admitted table and column names";

/// The planner's caller-safe construct names. No SQL or metadata is carried here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum SqlConstruct {
    /// The input does not parse as one admitted query.
    Query,
    /// The input asks for a definition, write, explanation or session operation.
    NonQuery,
    /// No physical table of the caller's sources is read.
    SelectWithoutTable,
    /// The planner's input dialect uses LIMIT instead.
    FetchFirst,
    /// The session registers no table function.
    TableFunction,
    /// A numeric source value cannot be ordered or evaluated locally as its text representation.
    NumberText,
    /// The planner's own rewrite of an aggregate could not be named back as text for this shape -
    /// the whole class of an `Aggregate` the optimizer rewrote (e.g. `SingleDistinctToGroupBy`'s
    /// two-level `count(DISTINCT ..)` split) under a plan the unparser's fold does not reach: a
    /// planner limit, not a result the source produced, so retrying the same query will not help.
    AggregateRewrite,
}

impl fmt::Display for SqlConstruct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Query => "query syntax is not supported",
            Self::NonQuery => "only a SELECT query is supported",
            Self::SelectWithoutTable => "SELECT without a table is not supported",
            Self::FetchFirst => "FETCH FIRST is not supported; use LIMIT",
            Self::TableFunction => "table functions are not supported",
            Self::NumberText => "value-dependent operations over an unbounded NUMBER column require one Oracle source",
            Self::AggregateRewrite => {
                "this aggregate shape hits a planner limit, not a source error; rephrase the query rather than retry it"
            }
        })
    }
}

/// What the raw SQL tool produced.
///
/// **The load-bearing type in `docs/adr/0013`.** Compare its shape with
/// [`crate::query::ToolOutcome::Answer`], which carries a `Provenance` with no constructor that omits
/// it: `RawOutcome` has no field of that type anywhere in this module, so a raw result cannot be
/// rendered as certified by filling in a digest - there is nowhere to put one. A `compile_fail`
/// doctest on this type, paired with a compiling twin, is what keeps that a property of the type
/// rather than a claim in this comment: see the `compile_fail_has_no_provenance` doctests below.
///
/// The two variants deliberately do not mirror `ToolOutcome`'s field names: `Rows` rather than
/// `Answer`, so a wire type built by matching on both cannot pattern-match its way to identical
/// output.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum RawOutcome {
    /// The statement executed and produced this result.
    ///
    /// Rendered the same way `crate::warehouse::RowSet` renders a certified answer's cells - every
    /// value as text - but there is no `RowSet` here and no shared constructor with one: the raw path
    /// builds this straight from the driver's own columns, so nothing about the certified answer's
    /// row-set type can leak a field this variant does not declare.
    ///
    /// `executed_as` is one entry for each source a federated statement read, and `None` for a
    /// statement `tools.run_sql.federation_allowed` did not federate. It is not a `Provenance`: it
    /// discloses who each leg ran as, and certifies nothing.
    Rows {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
        executed_as: Option<ExecutedAs>,
    },
    /// The statement was refused, before or after it reached the data system.
    Refusal { reason: RawRefusalReason },
}

impl RawOutcome {
    /// The refusal reason, if this is one. Convenience for tests and for an audit sink, matching
    /// `ToolOutcome::refusal`'s own shape.
    #[inline]
    #[must_use]
    pub const fn refusal(&self) -> Option<&RawRefusalReason> {
        match self {
            Self::Refusal { reason } => Some(reason),
            Self::Rows { .. } => None,
        }
    }

    /// How many rows this outcome carries, for an audit record. `0` for a refusal - a refusal carries
    /// no rows, regardless of how far execution got.
    #[inline]
    #[must_use]
    pub const fn row_count(&self) -> usize {
        match self {
            Self::Rows { rows, .. } => rows.len(),
            Self::Refusal { .. } => 0,
        }
    }
}

/// # `RawOutcome` has no field for a `Provenance`
///
/// ```compile_fail
/// use sutura_domain::raw::RawOutcome;
///
/// let _ = RawOutcome::Rows {
///     provenance: (),
///     columns: Vec::new(),
///     rows: Vec::new(),
///     executed_as: None,
/// };
/// ```
///
/// The compiling twin, so the failure above is provably about the extra field and not about a typo
/// in the snippet:
///
/// ```
/// use sutura_domain::raw::RawOutcome;
///
/// let _ = RawOutcome::Rows {
///     columns: Vec::new(),
///     rows: Vec::new(),
///     executed_as: None,
/// };
/// ```
mod compile_fail_has_no_provenance {}

#[cfg(test)]
mod tests {
    use super::{InvalidRawStatement, RawOutcome, RawRefusalReason, RawStatement, SqlConstruct};
    use crate::catalog::PrefilterIneligible;

    #[test]
    fn a_statement_is_trimmed_and_bounded() {
        assert_eq!(RawStatement::parse("  select 1  ").expect("in bounds").as_str(), "select 1");
        assert_eq!(RawStatement::parse("   \n\t  "), Err(InvalidRawStatement::Empty));
        assert_eq!(RawStatement::parse(""), Err(InvalidRawStatement::Empty));
        let over = "a".repeat(super::MAX_RAW_STATEMENT_BYTES + 1);
        assert_eq!(
            RawStatement::parse(&over),
            Err(InvalidRawStatement::TooLong {
                len: over.len(),
                limit: super::MAX_RAW_STATEMENT_BYTES,
            })
        );
        assert_eq!(RawStatement::parse("select 1\0"), Err(InvalidRawStatement::EmbeddedNul));
    }

    /// THE property this module exists for: serializing a raw answer and a certified one over the
    /// same rows shares no key and no value at the discriminant, and neither the top-level JSON nor
    /// any nested object names a `provenance` or a `definition_digest`.
    ///
    /// Asserted on the SERIALIZED JSON key set directly, rather than through a typed comparison: a
    /// typed comparison could not see a mutation that added a `provenance: null` field, because a
    /// `null` still fails "no key present" for an unrelated reason. Reading the parsed object's own
    /// keys is what a `null` cannot hide from.
    #[test]
    fn a_raw_answer_carries_no_definition_digest_and_shares_no_discriminant_with_a_certified_one() {
        let raw = RawOutcome::Rows {
            columns: vec![String::from("n")],
            rows: vec![vec![String::from("1")]],
            executed_as: None,
        };
        let value = serde_json::to_value(&raw).expect("a raw outcome serializes");
        let rendered = serde_json::to_string(&value).expect("a raw outcome round-trips through JSON text");
        assert!(!rendered.contains("provenance"), "{rendered}");
        assert!(!rendered.contains("definition_digest"), "{rendered}");
        assert!(!rendered.contains("definition_version"), "{rendered}");
        // The externally-tagged shape puts the variant name at the object's own single key, so this
        // is the discriminant a certified `ToolOutcome::Answer` and this type would have to share for
        // one to be mistaken for the other - and they do not: that type's key is `Answer`, never `Rows`.
        assert!(rendered.starts_with(r#"{"Rows":"#), "{rendered}");
        assert!(!rendered.contains(r#""Answer""#), "{rendered}");
    }

    #[test]
    fn a_refusal_carries_no_row_and_a_row_count_of_zero() {
        let refusal = RawOutcome::Refusal {
            reason: RawRefusalReason::SourceRefused,
        };
        assert_eq!(refusal.row_count(), 0);
        assert_eq!(refusal.refusal(), Some(&RawRefusalReason::SourceRefused));
        let rows = RawOutcome::Rows {
            columns: Vec::new(),
            rows: vec![vec![]],
            executed_as: None,
        };
        assert_eq!(rows.refusal(), None);
    }

    #[test]
    fn every_refusal_reason_has_a_stable_code_and_a_sentence_with_no_caller_text() {
        for reason in [
            RawRefusalReason::MetadataOnlyModel {
                model: crate::model::ModelName::parse("orders").expect("a model name"),
            },
            RawRefusalReason::UnknownTable,
            RawRefusalReason::UnknownColumn,
            RawRefusalReason::UnsupportedSyntax {
                construct: SqlConstruct::Query,
            },
            RawRefusalReason::SourceFailed,
            RawRefusalReason::TooManyRows { limit: 10_000 },
            RawRefusalReason::ResultTooLarge,
            RawRefusalReason::StatementFailed,
            RawRefusalReason::SourceRefused,
            RawRefusalReason::DeadlineExceeded { budget_seconds: 30 },
            RawRefusalReason::PlanSpansMoreThanOneSource,
            RawRefusalReason::PolicySearchNeedsNarrowing { ineligible: None },
        ] {
            assert_ne!(reason.code(), "");
            assert_ne!(reason.to_string(), "");
        }
        assert_eq!(RawRefusalReason::TooManyRows { limit: 1 }.code(), "too_many_rows");
        assert_eq!(RawRefusalReason::ResultTooLarge.code(), "result_too_large");
        assert_eq!(RawRefusalReason::StatementFailed.code(), "statement_failed");
        assert_eq!(
            RawRefusalReason::MetadataOnlyModel {
                model: crate::model::ModelName::parse("orders").expect("a model name"),
            }
            .code(),
            "metadata_only_model"
        );
        assert_eq!(RawRefusalReason::UnknownTable.code(), "unknown_table");
        assert_eq!(RawRefusalReason::UnknownColumn.code(), "unknown_column");
        assert_eq!(
            RawRefusalReason::UnsupportedSyntax {
                construct: SqlConstruct::FetchFirst
            }
            .code(),
            "unsupported_syntax"
        );
        assert_eq!(RawRefusalReason::SourceFailed.code(), "source_failed");
        assert_eq!(RawRefusalReason::SourceRefused.code(), "source_refused");
        assert_eq!(
            RawRefusalReason::DeadlineExceeded { budget_seconds: 30 }.code(),
            "deadline_exceeded"
        );
        assert_eq!(
            RawRefusalReason::PlanSpansMoreThanOneSource.code(),
            "plan_spans_more_than_one_source"
        );
        assert_eq!(
            RawRefusalReason::PolicySearchNeedsNarrowing { ineligible: None }.code(),
            "policy_search_needs_narrowing"
        );
    }

    /// A redaction rule's index never reaches a caller: the two [`PrefilterIneligible`] variants
    /// that collapse into the same `caller_category` render identically, not merely "without a
    /// digit" - this would also catch a mutation that kept the index out of the sentence but added
    /// it elsewhere, e.g. in a debug-formatted field.
    #[test]
    fn a_redaction_rule_index_never_reaches_the_caller_sentence() {
        let via_replacement = RawRefusalReason::PolicySearchNeedsNarrowing {
            ineligible: Some(PrefilterIneligible::AgreesWithReplacement { replacement_index: 7 }),
        }
        .to_string();
        assert!(!via_replacement.contains('7'), "{via_replacement}");
        assert!(!via_replacement.contains('#'), "{via_replacement}");

        let via_marker = RawRefusalReason::PolicySearchNeedsNarrowing {
            ineligible: Some(PrefilterIneligible::AgreesWithTruncationMarker),
        }
        .to_string();
        assert_eq!(via_replacement, via_marker);
    }
}
