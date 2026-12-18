//! `docs/adr/0013`'s raw SQL tool: the port-facing execution path, split out of `lib.rs` because
//! that file hit the thousand-line limit `cargo xtask max-lines` enforces.
//!
//! [`run_sql`] passes a statement through to the one open source. `answer_sql` is the tool a
//! surface serves: the combiner plans the statement over the tables of the sources `tools.run_sql`
//! lists, each source's part a leg through [`Warehouse::execute_raw`], and the statement passes
//! through only where the combiner plans none. Every execution failure becomes a refusal rather
//! than a [`RunSqlError`] - see [`run_sql`] for why.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sutura_domain::catalog::{Model, PrefilterIneligible};
use sutura_domain::identity::{
    Agreed, BoundToTheRequest, CredentialBroker, Expiry, PresentedDisagreesWithPosture, RequestContext, SourceSet,
};
use sutura_domain::model::{ModelName, QualifiedTable, SourceName};
use sutura_domain::pinned::PinnedDefinitions;
use sutura_domain::pinned::view::ScopedView;
use sutura_domain::plan::{
    FederationCombiner, MAX_ROWS, MetadataOnlyTable, PolicyRead, StatementLegs, StatementQuestion, StatementStopped,
    StatementTable,
};
use sutura_domain::raw::{RawOutcome, RawRefusalReason, RawStatement, RunSqlSources};
use sutura_domain::source::ExecutedAs;
use sutura_domain::warehouse::deadline::{Budget, Deadline};
use sutura_domain::warehouse::schema::TypeDialect;
use sutura_domain::warehouse::{RawRows, Value, Warehouse};

/// Carved out of a policy-column search leg's own deadline, on top of `docs/adr/0029`'s fixed
/// one-second `RequestTimeout::REPLY_MARGIN`.
///
/// That margin is reserved so the transport's own backstop (`sutura_http::middleware::enforce_timeout`)
/// has a second of slack after the port's deadline fires to carry the port's OWN refusal back to the
/// caller. A policy-column search leg spends part of that slack before `enforce_timeout` ever gets a
/// chance to race: the data system's own round trip has to notice its deadline passed (an idle or call
/// timeout, not instant cancellation) and this leg still runs local masking on whatever rows came back
/// before the refusal is even minted. Narrowing what this leg hands the port by this much moves the
/// adapter's own deadline earlier, so that teardown-plus-masking work happens INSIDE the one second
/// `REPLY_MARGIN` already reserves, rather than eating into it from a standing start.
///
/// **Not measured against a live Oracle adapter** - no served Oracle tier runs where this was written,
/// and `AGENTS.md` asks to reproduce and paste an error rather than assert one, so this number is
/// chosen only to exceed `REPLY_MARGIN` itself, not to match a measured teardown cost. **Limit:** an
/// adapter whose own teardown and this leg's local masking together still exceed this margin loses the
/// same race `docs/adr/0029` already names as open - this narrows the window a policy-column search
/// leg gets to answer with its own name, it does not close it, and nothing here changes the margin
/// every other leg still runs under.
///
/// **Only applied when it leaves a usable budget**, checked against [`POLICY_LEG_MIN_BUDGET`], a
/// separate and smaller floor - not this margin itself. A deployment configuring a low
/// `request_timeout_seconds` can reach a leg with only a few seconds remaining; narrowing by the
/// full margin there would leave too little for the adapter to do anything useful with, or refuse
/// the read before the data system is ever asked. Below that floor the leg keeps the unnarrowed
/// remaining budget instead - the behaviour before this margin existed, and the same open race
/// `docs/adr/0029` names.
const POLICY_LEG_TEARDOWN_MARGIN: Duration = Duration::from_secs(2);

/// The least a policy-column search leg's narrowed budget may be and still have the margin above
/// applied. Below this, narrowing would leave the adapter so little room that keeping the full,
/// unnarrowed remaining budget serves the read better than a margin meant to help it answer by
/// name - see [`POLICY_LEG_TEARDOWN_MARGIN`].
const POLICY_LEG_MIN_BUDGET: Duration = Duration::from_secs(1);

use crate::warehouses::Warehouses;
use crate::{Validated, exceeds_row_cap, now_in_unix_seconds, scoped_for};

/// Why running a raw statement did not produce an outcome.
///
/// **Deliberately not [`ServiceError`](crate::ServiceError).** That type's `Compile` and
/// `Federated` arms describe the compiler and the splitter, neither of which this path touches - a
/// raw statement is the caller's text, end to end. What is left is the credential half
/// [`answer`](crate::answer) also has, plus two wiring defects of its own.
#[derive(Debug, thiserror::Error)]
pub enum RunSqlError<M> {
    /// The credential broker did not answer.
    #[error("the credential broker did not answer")]
    Broker {
        #[source]
        cause: M,
    },
    /// The broker's grant does not fit this request.
    #[error("the credentials that came back do not fit this request")]
    Credentials {
        #[source]
        cause: sutura_domain::identity::CredentialsDoNotFitTheRequest,
    },
    /// The presented leg disagrees with how this source was declared.
    #[error("the credentials that came back do not fit this request")]
    Posture {
        #[source]
        cause: PresentedDisagreesWithPosture,
    },
    /// A source's adapter took no raw statement: it declares it accepts none, or it declared
    /// [`Warehouse::accepts_raw_statements`] and then answered none.
    ///
    /// **A wiring defect, not a caller-facing refusal.** The composition root refuses at startup a
    /// `tools.run_sql.sources` alias whose adapter accepts no raw statement, so reaching this arm
    /// means a library caller skipped that, or an adapter contradicts its own declaration.
    #[error("a data system the raw tool runs over answered no raw statement")]
    NoAcceptingSource,
    /// The tool's sources are not exactly one, and the combiner planned the statement over none.
    ///
    /// **A wiring defect.** A build without the `sql` feature refuses more than one listed source at
    /// startup, and the combiner of a build with it plans every statement.
    #[error("the raw tool runs over more than one source and nothing planned the statement across them")]
    Unplanned,
    /// The combiner planned a leg at a source `tools.run_sql.sources` does not list. Refused before
    /// anything is minted for it.
    ///
    /// **A wiring defect.** The combiner is handed only the tables of listed sources.
    #[error("the raw tool planned a leg at a source it does not run over")]
    Unlisted,
}

/// What running a raw statement produced, or why it could not.
pub type RunningRaw<B> = Result<AnsweredRaw, RunSqlError<<B as CredentialBroker>::Error>>;

/// One raw call's result: what the caller is told, and what it ran under - the
/// [`Answered`](crate::Answered) of the raw path, over [`sutura_domain::raw::RawOutcome`] rather
/// than [`ToolOutcome`](sutura_domain::query::ToolOutcome).
#[derive(Debug)]
pub struct AnsweredRaw {
    outcome: sutura_domain::raw::RawOutcome,
    executed_until: Option<Expiry>,
    executed_as: Option<ExecutedAs>,
}

impl AnsweredRaw {
    #[inline]
    #[must_use]
    pub const fn outcome(&self) -> &sutura_domain::raw::RawOutcome {
        &self.outcome
    }

    #[inline]
    #[must_use]
    pub fn into_outcome(self) -> sutura_domain::raw::RawOutcome {
        self.outcome
    }

    #[inline]
    #[must_use]
    pub const fn executed_until(&self) -> Option<Expiry> {
        self.executed_until
    }

    /// Sources whose raw ports returned rows, retained even when the wire omits attribution.
    #[inline]
    #[must_use]
    pub const fn executed_as(&self) -> Option<&ExecutedAs> {
        self.executed_as.as_ref()
    }
}

/// Which sources the raw tool runs over, and whether one statement may read more than one of them:
/// `tools.run_sql.sources` and `tools.run_sql.federation_allowed`.
#[derive(Debug, Clone)]
pub struct RunSqlScope {
    /// `None` is every open source, the scope a surface runs until a composition root lists one.
    sources: Option<RunSqlSources>,
    refusal_only: bool,
    allow_passthrough: bool,
    federation_allowed: bool,
}

impl RunSqlScope {
    /// Every open source, federating none.
    pub(crate) const EVERY_OPEN_SOURCE: Self = Self {
        sources: None,
        refusal_only: false,
        allow_passthrough: true,
        federation_allowed: false,
    };

    /// Raw SQL is mounted only to return catalog-derived refusals in a no-source discovery mode.
    pub const REFUSAL_ONLY: Self = Self {
        sources: None,
        refusal_only: true,
        allow_passthrough: false,
        federation_allowed: false,
    };

    /// The tool over `sources`, planning a statement across them only where `federation_allowed`.
    #[must_use]
    pub const fn new(sources: RunSqlSources, federation_allowed: bool) -> Self {
        Self {
            sources: Some(sources),
            refusal_only: false,
            allow_passthrough: true,
            federation_allowed,
        }
    }

    /// Requires catalog admission even when only one source is listed.
    #[must_use]
    pub const fn planned_only(mut self) -> Self {
        self.allow_passthrough = false;
        self
    }
}

/// Passes one literal statement through to the deployment's one open source, or says why it will not.
///
/// More than one open source is [`RunSqlError::Unplanned`], never narrowed: which of several sources
/// the tool runs over is `tools.run_sql.sources`, which a surface reads, and a statement planned
/// across them is the combiner's.
///
/// # This mirrors [`answer`](crate::answer)'s credential handling exactly
///
/// Mint once, check the grant agrees with the request, check the presented leg agrees with the
/// adapter's declared posture - the same three findings behind the same one guard, for the same
/// reason: a broker is an adapter outside the hexagon, and its answer is input.
///
/// # What is different from [`answer`](crate::answer) on the way out, and why
///
/// **Every failure to execute becomes a refusal, never a [`RunSqlError`].** The statement is the
/// caller's own text, so a syntax error, a statement timeout, or the server refusing a write inside
/// the read-only transaction `docs/adr/0013`'s amendment wraps every call in are all answers *about
/// that statement* - not an infrastructure outage this deployment must page for. What remains an
/// `Err` is only what happens before the statement ever reaches the data system: the broker not
/// answering, or credentials that do not fit.
///
/// # The deadline is opened by the transport, before this call - `crate::answer`'s own shape
///
/// `deadline` is checked before each leg reaches the port (`telekom/sutura#1144`): a budget already
/// spent refuses the statement before it reaches the data system at all, the same pre-call check
/// `crate::answer` makes before `Warehouse::execute`. What an adapter does with the deadline once it
/// is handed to [`Warehouse::execute_raw`] is the adapter's own business.
pub fn run_sql<W, B>(
    context: &RequestContext,
    statement: &RawStatement,
    broker: &B,
    warehouses: &Warehouses<W>,
    deadline: Deadline,
) -> RunningRaw<B>
where
    W: Warehouse,
    B: CredentialBroker,
{
    let Some(source) = only(None, warehouses) else {
        return Err(RunSqlError::Unplanned);
    };
    let mut legs = RawLegs::new(context, broker, warehouses, None, deadline);
    let outcome = pass_through(&mut legs, statement, source)?;
    Ok(legs.answered(outcome))
}

/// The raw tool a surface serves: `statement` planned by `combiner` over the tables of the sources
/// `scope` lists that this caller's view holds, or passed through to the one source `scope` lists
/// where the combiner plans none.
///
/// `executed_as` names each source a planned answer read only where `scope.federation_allowed`;
/// with it off a planned answer read one source, and the outcome carries none, as a passed-through
/// one does.
pub(crate) fn answer_sql<W, B, C>(
    pinned: &Validated<PinnedDefinitions>,
    context: &RequestContext,
    statement: &RawStatement,
    broker: &B,
    warehouses: &Warehouses<W>,
    combiner: &C,
    scope: &RunSqlScope,
    working_set_bytes: u64,
    deadline: Deadline,
) -> RunningRaw<B>
where
    W: Warehouse,
    B: CredentialBroker,
    C: FederationCombiner,
{
    let listed = if scope.refusal_only {
        Some(&[][..])
    } else {
        scope.sources.as_ref().map(RunSqlSources::as_slice)
    };
    let view = scoped_for(pinned.get(), context);
    let tables = tables(pinned, &view, warehouses, listed);
    let metadata_only: Vec<_> = view
        .models()
        .filter(|model| model.source().is_none())
        .filter_map(|model| {
            let name = model
                .metadata_name()
                .map(|name| name.as_str().to_owned())
                .or_else(|| model.table().as_qualified().map(ToString::to_string))?;
            Some(MetadataOnlyTable::new(model.name().clone(), name))
        })
        .collect();
    let question = StatementQuestion::new(statement, &tables, scope.federation_allowed, working_set_bytes, deadline)
        .with_metadata_only(&metadata_only);
    let mut legs = RawLegs::new(context, broker, warehouses, listed, deadline);
    let protected = !scope.allow_passthrough
        || pinned
            .get()
            .definitions()
            .models()
            .values()
            .any(|model| model.columns().any(|column| !column.text_policy().is_empty()));
    let outcome = match combiner.answer_statement(question, &mut legs) {
        Some(Err(StatementStopped::NotPlanned)) | None if protected => Ok(refusal(RawRefusalReason::StatementFailed)),
        Some(Ok(rows)) => Ok(answer(
            rows,
            scope.federation_allowed.then(|| executed_as(warehouses, &legs.ran)).flatten(),
        )),
        Some(Err(StatementStopped::Leg(LegStop::Refused(RawRefusalReason::StatementFailed)))) => {
            Ok(refusal(RawRefusalReason::SourceFailed))
        }
        Some(Err(StatementStopped::Leg(stop))) => settled(Err(stop)),
        Some(Err(StatementStopped::MetadataOnlyModel { model })) => Ok(refusal(RawRefusalReason::MetadataOnlyModel { model })),
        Some(Err(StatementStopped::UnknownTable)) => Ok(refusal(RawRefusalReason::UnknownTable)),
        Some(Err(StatementStopped::UnknownColumn)) => Ok(refusal(RawRefusalReason::UnknownColumn)),
        Some(Err(StatementStopped::UnsupportedSyntax(construct))) => {
            Ok(refusal(RawRefusalReason::UnsupportedSyntax { construct }))
        }
        Some(Err(StatementStopped::SpansMoreThanOneSource)) => Ok(refusal(RawRefusalReason::PlanSpansMoreThanOneSource)),
        Some(Err(StatementStopped::NotPlanned)) if legs.ran.is_empty() => only(listed, warehouses).map_or_else(
            || Ok(refusal(RawRefusalReason::StatementFailed)),
            |source| pass_through(&mut legs, statement, source),
        ),
        // A reference resolved only by naming its source explicitly: `statement` is not
        // admission-checked text at a single source, so it never reaches `pass_through` even
        // where an unprefixed `NotPlanned` with nothing yet run would (unlike that case, this
        // never falls through) - and an unprefixed `NotPlanned` that already ran a leg has no
        // single-source retry left to take either.
        Some(Err(StatementStopped::SourcePrefixRefused | StatementStopped::NotPlanned)) => {
            Ok(refusal(RawRefusalReason::StatementFailed))
        }
        Some(Err(StatementStopped::AnswerTooLarge)) => Ok(refusal(RawRefusalReason::ResultTooLarge)),
        Some(Err(StatementStopped::DeadlineExceeded)) => Ok(refusal(RawRefusalReason::DeadlineExceeded {
            budget_seconds: deadline.budget().seconds(),
        })),
        None => only(listed, warehouses).map_or_else(
            || Err(RunSqlError::Unplanned),
            |source| pass_through(&mut legs, statement, source),
        ),
    }?;
    Ok(legs.answered(outcome))
}

/// The one source `listed` names, or with no list the one open source.
fn only<'a, W>(listed: Option<&'a [SourceName]>, warehouses: &'a Warehouses<W>) -> Option<&'a SourceName>
where
    W: Warehouse,
{
    match listed {
        Some([source]) => Some(source),
        Some(_) => None,
        None => {
            let mut open = warehouses.each();
            match (open.next(), open.next()) {
                (Some((source, _)), None) => Some(source),
                _ => None,
            }
        }
    }
}

/// One model's table at the source it is read from, typed by the pinned schema.
struct Eligible<'a> {
    model: &'a Model,
    source: &'a SourceName,
    table: QualifiedTable,
    dialect: TypeDialect,
}

/// Every table this caller may read: each model `view` lists on a listed source - with no list, on
/// an open one - with the columns the pinned schema set holds for it. A model with a column of no
/// mapped type is no table, and neither is one at a source with no dialect.
fn eligible<'a, W>(
    pinned: &'a Validated<PinnedDefinitions>,
    view: &'a ScopedView<'a>,
    warehouses: &'a Warehouses<W>,
    listed: Option<&'a [SourceName]>,
) -> impl Iterator<Item = Eligible<'a>>
where
    W: Warehouse,
{
    let schemas = pinned.schemas();
    view.models().filter_map(move |model| {
        let source = model.source()?;
        if listed.is_some_and(|listed| !listed.contains(source)) || schemas.fell_back(model.name()).next().is_some() {
            return None;
        }
        schemas.of(model.name())?;
        Some(Eligible {
            model,
            source,
            table: model.table().plan_table().ok()?,
            dialect: warehouses.get(source)?.type_dialect()?,
        })
    })
}

fn tables<W>(
    pinned: &Validated<PinnedDefinitions>,
    view: &ScopedView<'_>,
    warehouses: &Warehouses<W>,
    listed: Option<&[SourceName]>,
) -> Vec<StatementTable>
where
    W: Warehouse,
{
    let schemas = pinned.schemas();
    eligible(pinned, view, warehouses, listed)
        .filter_map(|entry| {
            let schema = schemas.of(entry.model.name())?;
            Some(StatementTable::new(
                entry.source.clone(),
                entry.table,
                entry.dialect,
                Arc::clone(schema),
            ))
        })
        .collect()
}

/// Models admitted to the raw SQL planner for this caller and deployment.
///
/// A model is admitted when some eligible model reads the same table at the same source, so two
/// models over one table are both queryable.
pub(crate) fn searchable_raw_models<W>(
    pinned: &Validated<PinnedDefinitions>,
    view: &ScopedView<'_>,
    warehouses: &Warehouses<W>,
    scope: &RunSqlScope,
) -> BTreeSet<ModelName>
where
    W: Warehouse,
{
    let listed = if scope.refusal_only {
        Some(&[][..])
    } else {
        scope.sources.as_ref().map(RunSqlSources::as_slice)
    };
    let readable: BTreeSet<_> = eligible(pinned, view, warehouses, listed)
        .map(|entry| (entry.source, entry.table))
        .collect();
    view.models()
        .filter(|model| {
            model
                .source()
                .zip(model.table().plan_table().ok())
                .is_some_and(|key| readable.contains(&key))
        })
        .map(|model| model.name().clone())
        .collect()
}

/// `statement` through to `source` as written, as one leg.
fn pass_through<W, B>(legs: &mut RawLegs<'_, W, B>, statement: &RawStatement, source: &SourceName) -> Settled<B::Error>
where
    W: Warehouse,
    B: CredentialBroker,
{
    // Before the broker is asked: an adapter that takes no raw text has no credential to be minted.
    if !legs.warehouses.get(source).is_some_and(W::accepts_raw_statements) {
        return Err(RunSqlError::NoAcceptingSource);
    }
    let ran = legs
        .open(&BTreeSet::from([source.clone()]))
        .and_then(|()| legs.run(source, statement));
    settled(ran.map(|rows| answer(rows, None)))
}

/// An outcome the caller reads, or a failure that is not the statement's.
type Settled<M> = Result<RawOutcome, RunSqlError<M>>;
type LegResult<M> = Result<RawRows, LegStop<M>>;

/// Why a leg ended the call: a refusal the caller reads, or a failure that is not the statement's.
#[derive(Debug)]
pub(crate) enum LegStop<M> {
    Refused(RawRefusalReason),
    Failed(RunSqlError<M>),
}

/// A leg's refusal is the caller's answer; any other stop is this call's failure.
fn settled<M>(ran: Result<RawOutcome, LegStop<M>>) -> Settled<M> {
    match ran {
        Ok(outcome) => Ok(outcome),
        Err(LegStop::Refused(reason)) => Ok(refusal(reason)),
        Err(LegStop::Failed(failure)) => Err(failure),
    }
}

const fn refusal(reason: RawRefusalReason) -> RawOutcome {
    RawOutcome::Refusal { reason }
}

/// Rows as the caller reads them, or `TooManyRows` over the cap.
fn answer(rows: RawRows, executed_as: Option<ExecutedAs>) -> RawOutcome {
    if exceeds_row_cap(rows.rows().len(), MAX_ROWS) {
        return refusal(RawRefusalReason::TooManyRows { limit: MAX_ROWS });
    }
    let (columns, values) = rows.into_parts();
    let rows = values.iter().map(|row| row.iter().map(Value::render).collect()).collect();
    RawOutcome::Rows {
        columns,
        rows,
        executed_as,
    }
}

/// The legs of one statement, run through the raw port under one mint.
pub(crate) struct RawLegs<'a, W, B> {
    context: &'a RequestContext,
    broker: &'a B,
    warehouses: &'a Warehouses<W>,
    /// `None` lists every open source.
    listed: Option<&'a [SourceName]>,
    deadline: Deadline,
    credentials: Option<BoundToTheRequest>,
    ran: BTreeSet<SourceName>,
}

impl<'a, W, B> RawLegs<'a, W, B> {
    const fn new(
        context: &'a RequestContext,
        broker: &'a B,
        warehouses: &'a Warehouses<W>,
        listed: Option<&'a [SourceName]>,
        deadline: Deadline,
    ) -> Self {
        Self {
            context,
            broker,
            warehouses,
            listed,
            deadline,
            credentials: None,
            ran: BTreeSet::new(),
        }
    }

    /// `outcome`, with the expiry of the credentials it ran under: `None` where nothing was minted.
    fn answered(&self, outcome: RawOutcome) -> AnsweredRaw
    where
        W: Warehouse,
    {
        let executed_as = match outcome {
            RawOutcome::Rows { .. } => executed_as(self.warehouses, &self.ran),
            RawOutcome::Refusal { .. } => None,
        };
        AnsweredRaw {
            outcome,
            executed_until: self.credentials.as_ref().map(BoundToTheRequest::not_after),
            executed_as,
        }
    }

    /// Whether the tool runs over `source`.
    fn lists(&self, source: &SourceName) -> bool
    where
        W: Warehouse,
    {
        self.listed
            .map_or_else(|| self.warehouses.get(source).is_some(), |listed| listed.contains(source))
    }
    fn run_at(
        &mut self,
        source: &SourceName,
        statement: &RawStatement,
        tables: Option<&BTreeSet<QualifiedTable>>,
        policy: PolicyRead,
        ineligible: Option<PrefilterIneligible>,
    ) -> LegResult<B::Error>
    where
        W: Warehouse,
        B: CredentialBroker,
    {
        if !self.lists(source) {
            return Err(LegStop::Failed(RunSqlError::Unlisted));
        }
        let (Some(warehouse), Some(credentials)) = (self.warehouses.get(source), self.credentials.as_ref()) else {
            return Err(LegStop::Failed(RunSqlError::Unplanned));
        };
        let presented = credentials
            .presented_for(source)
            .map_err(|cause| LegStop::Failed(RunSqlError::Credentials { cause }))?;
        presented
            .agrees_with(warehouse.posture(), source)
            .map_err(|cause| LegStop::Failed(RunSqlError::Posture { cause }))?;
        let budget_seconds = self.deadline.budget().seconds();
        let now = Instant::now();
        let is_policy_read = policy.is_read();
        // Checked before each leg is run and never re-derived - the same shape `crate::answer`'s own
        // pre-`execute` check takes (`docs/adr/0029`): a budget already spent here means the leg
        // is refused before the data system is asked at all. A policy-column search that spent the
        // whole budget getting here is still that search running out of room, not a bare timeout -
        // the same split the port-level `deadline_exceeded` branch below draws.
        let leg_budget = self
            .deadline
            .remaining_at(now)
            .and_then(|remaining| Budget::parse(remaining).ok());
        let Some(leg_budget) = leg_budget else {
            return Err(LegStop::Refused(if is_policy_read {
                RawRefusalReason::PolicySearchNeedsNarrowing { ineligible }
            } else {
                RawRefusalReason::DeadlineExceeded { budget_seconds }
            }));
        };
        // A policy-column search leg is handed a deadline narrowed by `POLICY_LEG_TEARDOWN_MARGIN`
        // on top of the remaining budget - see that constant's own doc for why: this leg still has
        // local masking and the carry back to the transport ahead of it once the port notices its own
        // deadline passed, and a wider margin here is what keeps the named refusal ahead of
        // `enforce_timeout`'s backstop `408`.
        //
        // **Only when the narrowed budget is itself still usable**, checked against
        // `POLICY_LEG_MIN_BUDGET` - a lower floor than the margin itself, not the margin again. A
        // deployment configuring a low `request_timeout_seconds` can have only a few seconds left
        // by the time a leg runs at all; subtracting the full margin then would leave too little
        // for the adapter to do anything useful with, or refuse every policy-column read before the
        // data system is ever asked - worse than the race this margin exists to narrow. Below that
        // floor this leg keeps the UNNARROWED remaining budget instead (the behaviour before this
        // margin existed), which still runs the risk of losing the race to `enforce_timeout`'s `408`
        // that `docs/adr/0029` already names as open.
        let leg_deadline = if is_policy_read {
            let narrowed = leg_budget.duration().saturating_sub(POLICY_LEG_TEARDOWN_MARGIN);
            if narrowed >= POLICY_LEG_MIN_BUDGET {
                Budget::parse(narrowed).map_or(self.deadline, |budget| Deadline::opened_at(now, budget))
            } else {
                self.deadline
            }
        } else {
            self.deadline
        };
        let execution = tables.map_or_else(
            || warehouse.execute_raw(statement, presented, leg_deadline),
            |tables| warehouse.execute_planned_statement(statement, tables, presented, leg_deadline),
        );
        let Some(executed) = execution else {
            return Err(LegStop::Failed(RunSqlError::NoAcceptingSource));
        };
        let rows = executed.map_err(|cause| {
            let reason = if warehouse.result_did_not_fit(&cause) {
                if policy == PolicyRead::Locally {
                    RawRefusalReason::PolicySearchNeedsNarrowing { ineligible }
                } else {
                    RawRefusalReason::ResultTooLarge
                }
            } else if warehouse.deadline_exceeded(&cause) {
                if policy.is_read() {
                    RawRefusalReason::PolicySearchNeedsNarrowing { ineligible }
                } else {
                    RawRefusalReason::DeadlineExceeded { budget_seconds }
                }
            } else if warehouse.source_refused(&cause) {
                RawRefusalReason::SourceRefused
            } else {
                RawRefusalReason::StatementFailed
            };
            // `cause` carries the adapter's own words - an Oracle ORA code, a transport
            // refusal, a driver timeout - and none of that reaches the caller, who is told
            // only the closed `reason` above. Logged here, once, so an operator reading the
            // leg's own log line can tell which it was, rather than only "a source part did
            // not run" with no cause attached. `cause`'s own `Display` is frequently a fixed
            // adapter-level sentence (e.g. Oracle's `Execute` variant always reads "the
            // statement failed while running") with the driver's actual words - the ORA code -
            // only reachable through `core::error::Error::source()`, so the chain is walked and
            // joined here rather than logging `cause` alone.
            let cause_chain = error_chain(&cause);
            tracing::debug!(%source, cause = %cause_chain, ?reason, "run_sql: a leg did not run");
            LegStop::Refused(reason)
        })?;
        if exceeds_row_cap(rows.rows().len(), MAX_ROWS) {
            return Err(LegStop::Refused(if policy == PolicyRead::Locally {
                RawRefusalReason::PolicySearchNeedsNarrowing { ineligible }
            } else {
                RawRefusalReason::TooManyRows { limit: MAX_ROWS }
            }));
        }
        self.ran.insert(source.clone());
        Ok(rows)
    }
}

impl<W, B> StatementLegs for RawLegs<'_, W, B>
where
    W: Warehouse,
    B: CredentialBroker,
{
    type Stop = LegStop<B::Error>;

    fn open(&mut self, sources: &BTreeSet<SourceName>) -> Result<(), Self::Stop> {
        if !sources.iter().all(|source| self.lists(source)) {
            return Err(LegStop::Failed(RunSqlError::Unlisted));
        }
        let mut each = sources.iter().cloned();
        let Some(first) = each.next() else {
            return Ok(());
        };
        let requested = each.fold(SourceSet::of(first), SourceSet::and);
        let minted = self
            .broker
            .mint(self.context, &requested)
            .map_err(|cause| LegStop::Failed(RunSqlError::Broker { cause }))?;
        let credentials = match minted
            .agreeing_with(self.context.chain().subject(), &requested, now_in_unix_seconds())
            .map_err(|cause| LegStop::Failed(RunSqlError::Credentials { cause }))?
        {
            // No credential for this subject at a source, or an address outside its
            // `address_domains`: the raw vocabulary has one variant for both.
            Agreed::Refused { .. } | Agreed::AddressOutsideDomains { .. } => {
                return Err(LegStop::Refused(RawRefusalReason::SourceRefused));
            }
            Agreed::Granted { credentials } => credentials,
        };
        self.credentials = Some(credentials);
        Ok(())
    }

    fn run(&mut self, source: &SourceName, statement: &RawStatement) -> Result<RawRows, Self::Stop> {
        self.run_at(source, statement, None, PolicyRead::Unread, None)
    }

    fn run_planned(
        &mut self,
        source: &SourceName,
        statement: &RawStatement,
        tables: &BTreeSet<QualifiedTable>,
        policy: PolicyRead,
        ineligible: Option<PrefilterIneligible>,
    ) -> Result<RawRows, Self::Stop> {
        self.run_at(source, statement, Some(tables), policy, ineligible)
    }
}

/// One entry for each of `sources`, with the posture its adapter holds. A set holds no source twice,
/// so [`ExecutedAs::and`] refuses none.
fn executed_as<W>(warehouses: &Warehouses<W>, sources: &BTreeSet<SourceName>) -> Option<ExecutedAs>
where
    W: Warehouse,
{
    let mut each = sources
        .iter()
        .filter_map(|source| warehouses.get(source).map(|warehouse| (source, warehouse.posture())));
    let (first, posture) = each.next()?;
    each.try_fold(ExecutedAs::of(first.clone(), posture.clone()), |record, (source, posture)| {
        record.and(source.clone(), posture.clone())
    })
    .ok()
}

/// Joins an error's `Display` with every `core::error::Error::source()` beneath it, `": "`
/// separated. An adapter's top-level variant is frequently a fixed sentence (`sutura-exec-oracle`'s
/// `Execute` always reads "the statement failed while running"); the driver's own words - an ORA
/// code, a transport refusal - live only in `#[source]`. Logging the top level alone would hide
/// exactly the text an operator needs to tell an Oracle error from a transport refusal.
fn error_chain(cause: &(dyn core::error::Error + 'static)) -> String {
    let mut parts = vec![cause.to_string()];
    let mut next = cause.source();
    while let Some(source) = next {
        parts.push(source.to_string());
        next = source.source();
    }
    parts.join(": ")
}

#[cfg(test)]
mod error_chain_tests {
    use super::error_chain;

    /// Mirrors the real shape `#2084` pins: a fixed top-level sentence (like
    /// `sutura-exec-oracle`'s `Execute`) wrapping the driver's own words (the ORA code) one level
    /// further down, with nothing synthetic in between.
    #[derive(Debug, thiserror::Error)]
    #[error("the statement failed while running")]
    struct AdapterLevel {
        #[source]
        driver: DriverLevel,
    }

    #[derive(Debug, thiserror::Error)]
    #[error("ORA-01722: invalid number")]
    struct DriverLevel;

    #[test]
    fn a_fixed_adapter_sentence_still_carries_the_driver_code_in_the_chain() {
        let cause = AdapterLevel { driver: DriverLevel };
        let chain = error_chain(&cause);
        assert_eq!(chain, "the statement failed while running: ORA-01722: invalid number");
        assert!(
            chain.contains("ORA-01722"),
            "the logged chain must carry the driver's own ORA code, not only the adapter's fixed sentence: {chain}"
        );
    }
}

#[cfg(test)]
mod tests {
    use sutura_domain::raw::{RawOutcome, RawRefusalReason, RawStatement};

    use super::run_sql;
    use crate::Warehouses;
    use crate::tests::{asked_by_a_person, shared, source, test_deadline};
    use crate::tests_support::{FixedBroker, RawCapableWarehouse};

    fn statement(sql: &str) -> RawStatement {
        RawStatement::parse(sql).expect("a test statement is a statement")
    }

    /// `#666`'s review, finding 4: a wire-serialisation test can construct
    /// `RawRefusalReason::TooManyRows` directly and prove nothing about whether `run_sql` itself
    /// ever produces one. This fake warehouse returns `MAX_ROWS + 1` rows over the real port, so
    /// this is the first test that reaches `crate::exceeds_row_cap` through `run_sql` rather than
    /// through a typed literal - the mutation `crates/sutura-app/src/raw.rs:182`'s own cap ->
    /// `u32::MAX` reddens this test and no other.
    #[test]
    fn a_result_over_the_row_cap_is_refused_rather_than_returned() {
        let over_cap = usize::try_from(sutura_domain::plan::MAX_ROWS).expect("the cap fits a usize") + 1;
        let warehouse = RawCapableWarehouse::answering_rows(source(), shared(), over_cap);
        let warehouses = Warehouses::of(warehouse);
        let answered = run_sql(
            &asked_by_a_person(),
            &statement("select * from a_wide_table"),
            &FixedBroker::GrantsShared,
            &warehouses,
            test_deadline(),
        )
        .expect("crediting succeeds; only the row count refuses this call");
        assert!(
            matches!(
                answered.outcome(),
                RawOutcome::Refusal {
                    reason: RawRefusalReason::TooManyRows { .. }
                }
            ),
            "{:?}",
            answered.outcome()
        );
    }

    /// The row directly under the cap is not refused - the boundary the test above would not catch
    /// on its own.
    #[test]
    fn a_result_at_the_row_cap_is_returned() {
        let at_cap = usize::try_from(sutura_domain::plan::MAX_ROWS).expect("the cap fits a usize");
        let warehouse = RawCapableWarehouse::answering_rows(source(), shared(), at_cap);
        let warehouses = Warehouses::of(warehouse);
        let answered = run_sql(
            &asked_by_a_person(),
            &statement("select * from a_table"),
            &FixedBroker::GrantsShared,
            &warehouses,
            test_deadline(),
        )
        .expect("crediting succeeds and the row count is exactly the cap");
        let RawOutcome::Rows { ref rows, .. } = *answered.outcome() else {
            panic!("a result at the cap must be an answer: {:?}", answered.outcome());
        };
        assert_eq!(rows.len(), at_cap);
    }

    /// `telekom/sutura#1144`: a budget already spent refuses `run_sql` before the port is ever
    /// called - the raw path's own version of `crate::tests::deadline`'s
    /// `a_budget_spent_before_the_leg_starts_is_refused_and_the_data_system_is_never_asked`. The
    /// fake would answer with rows if reached, so a check that quietly disappeared would flip this
    /// outcome to `RawOutcome::Rows` rather than merely fail to assert.
    #[test]
    fn a_budget_already_spent_refuses_run_sql_before_the_port_is_ever_called() {
        use sutura_domain::warehouse::deadline::{Budget, Deadline};

        let warehouse = RawCapableWarehouse::answering_rows(source(), shared(), 1);
        let warehouses = Warehouses::of(warehouse);
        let spent = Deadline::opened_at(
            std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(10))
                .expect("ten seconds before now does not underflow the monotonic clock"),
            Budget::parse(std::time::Duration::from_secs(1)).expect("one second is a budget"),
        );
        let answered = run_sql(
            &asked_by_a_person(),
            &statement("select 1"),
            &FixedBroker::GrantsShared,
            &warehouses,
            spent,
        )
        .expect("a refusal is an Ok, so a client cannot retry it into an answer");
        let RawOutcome::Refusal {
            reason: RawRefusalReason::DeadlineExceeded { budget_seconds },
        } = *answered.outcome()
        else {
            panic!("a budget spent before the call must refuse, not {:?}", answered.outcome());
        };
        assert_eq!(budget_seconds, spent.budget().seconds());
    }

    /// `telekom/sutura#1144`: an adapter reporting `Warehouse::deadline_exceeded` for its own
    /// `execute_raw` failure maps to `RawRefusalReason::DeadlineExceeded`, never to
    /// `StatementFailed` - the raw path's own version of
    /// `crate::tests::deadline::running_out_of_time_is_a_refusal_and_not_a_503`.
    #[test]
    fn an_adapters_own_deadline_exceeded_maps_to_a_deadline_refusal_not_a_statement_failure() {
        let warehouse = RawCapableWarehouse::answering_rows(source(), shared(), 1);
        let warehouses = Warehouses::of(warehouse);
        let answered = run_sql(
            &asked_by_a_person(),
            &statement("time me out"),
            &FixedBroker::GrantsShared,
            &warehouses,
            test_deadline(),
        )
        .expect("crediting succeeds; only the statement's own execution refuses this call");
        let RawOutcome::Refusal {
            reason: RawRefusalReason::DeadlineExceeded { budget_seconds },
        } = *answered.outcome()
        else {
            panic!(
                "an adapter's own deadline_exceeded must map to DeadlineExceeded, not {:?}",
                answered.outcome()
            );
        };
        assert_eq!(budget_seconds, test_deadline().budget().seconds());
    }
}

/// `answer_sql` over a combiner that runs the statement at every listed source. Declared here rather
/// than in `tests.rs`, so the base run, which restores this file, does not compile it.
#[cfg(test)]
mod legs;

#[cfg(test)]
#[cfg(feature = "sql")]
mod cube_pushdown;

#[cfg(test)]
mod planned;

#[cfg(test)]
mod policy_search;

#[cfg(test)]
#[cfg(feature = "sql")]
mod cube_policy_search;

#[cfg(test)]
#[cfg(feature = "sql")]
mod planned_refusals;

/// A reference resolved only by naming its source explicitly must refuse rather than fall through
/// to the single-source pass-through. Declared here rather than in `tests.rs`, so the base run,
/// which restores this file, does not compile it - it names `StatementStopped::SourcePrefixRefused`,
/// the variant this fix adds.
#[cfg(test)]
mod prefix_refusal;

/// A source this caller's scope does not list stays unreachable even named explicitly, proved
/// through the real resolver rather than a fixture. Declared here rather than in `tests.rs`, so
/// the base run, which restores this file, does not compile it.
#[cfg(test)]
#[cfg(feature = "sql")]
mod unlisted_source;
