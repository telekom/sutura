---
title: Where a deadline lives
description: One absolute deadline per answer, opened by the transport and carried on the execution port, so every adapter can stop the data system rather than the caller's wait; running out of time as a typed refusal and not a retryable failure; and a federated answer sharing one instant across its legs with no division. Per adapter, what the data system enforces and what sutura only observes.
---

# Where a deadline lives

Status: **accepted; the record, port signature and refusal have landed. The engine returns at a
cooperative yield after its deadline and drops the rows future; Postgres stops its certified path
with `statement_timeout` and the raw path's `SET LOCAL statement_timeout` inside the `BEGIN READ ONLY`
transaction; BigQuery sends what is left of the port deadline as the ADBC driver's
`bigquery.query.job_timeout` (`jobTimeoutMs`) - the third amendment below; the second retracted the
deleted HTTP wire's version of that claim.
The
table states each mechanism and its limits.** Four accepted
records lean on this being decided - [0007](0007-federating-across-different-data-systems.md),
[0008](0008-a-credential-per-leg-for-the-calling-subject.md) part 4,
[0009](0009-the-plan-from-one-source-to-many.md)'s third decision and
[0013](0013-a-raw-sql-tool-off-by-default.md)'s second prerequisite - and 0009 already says the
deadline travels on the port. What none of them decided is the shape, the outcome and the split of
one budget across legs. This record decides those three and nothing else.

## What is true today, measured

- `Warehouse::execute` and `dry_run` take a plan and a `&Presented` and no time budget. Nothing below
  a transport knows when to stop.
- `server.request_timeout_seconds` bounds what the **caller waits for**. On HTTP an outer layer
  answers `408`; on the agent surface one deadline wraps the admission wait and the answer. On both,
  the blocking task that holds the port call cannot be aborted, so a question keeps running and keeps
  its execution slot until the data system answers - the `invariants` rows for the bound say so.
- `RefusalReason` has no variant for *this question ran out of time*. The only way time surfaces is
  the transport's own `timeout` failure, written as *the question may still be running*.
- One adapter bounds its work, alone. `sutura-exec-bigquery` opens a `CallDeadline` per port call,
  spends it across the token exchange and the job, sends what is left as `timeoutMs` and
  `jobTimeoutMs` - the second is what cancels at the service, and stops billing - and refuses with
  `DeadlineSpent` when nothing is left. It cannot share one budget across the two port calls one
  answer makes, so `QueryDeadline::within_request_timeout` divides the request timeout by a
  `CALLS_PER_ANSWER` constant that describes `sutura_app::answer`'s call pattern from another crate,
  and its own note says nothing checks that number.
- The engine adapter runs each question under `block_on` on a runtime built **without a timer**, and
  nothing in it reads a clock. The Postgres adapter sets one `statement_timeout` at connect, from a
  development tuning value, not from any request.

So: a long question is bounded on BigQuery by that adapter's own arithmetic, unbounded on the
engine a release ships, and unaccounted for across the legs of a federated answer.

## Decision 1: the port carries one absolute deadline, and each adapter stops the data system with it

```rust
// sutura_domain::warehouse - the port's own vocabulary, beside `Executable` and `Presented`.

/// The instant one answer's execution has to be finished by. Opened ONCE per request, by the
/// transport, at the instant the request arrived; shared by the pre-flight, every leg and the
/// re-check between them. What is left is a comparison against an instant the caller supplies -
/// the domain reads no clock, exactly as `Expiry::passed_by` reads none.
#[derive(Debug, Clone, Copy)]
pub struct Deadline { opened: Instant, budget: Budget }

impl Deadline {
    pub fn opened_at(opened: Instant, budget: Budget) -> Self;
    /// What is left at `now`, or `None` when it is spent. Never a zero duration: zero means
    /// *no timeout* to every client underneath, and handing it on would turn a spent budget into
    /// an unbounded wait.
    pub fn remaining_at(self, now: Instant) -> Option<Duration>;
    pub const fn budget(self) -> Budget;
}

/// How long one answer may execute. Parses: non-zero. The only production constructor is
/// `sutura_config::RequestTimeout::budget`, which is what bounds it by the request timeout.
pub struct Budget(Duration);
impl Budget { pub const fn parse(budget: Duration) -> Result<Self, NoBudget>; }

pub trait Warehouse {
    fn dry_run(&self, executable: Executable<'_>, presented: &Presented, deadline: Deadline)
        -> Result<PreFlight, Self::Error> { Ok(PreFlight::NotAsked) }
    fn execute(&self, executable: Executable<'_>, presented: &Presented, deadline: Deadline)
        -> Result<RowSet, Self::Error>;
    /// Was this failure the deadline, fired at the data system or found spent before the
    /// statement was sent? The fourth predicate beside `working_set_exhausted`,
    /// `result_did_not_fit` and `source_refused`, for their reason: `Self::Error` is the
    /// adapter's own type, and a predicate cannot mint a refusal.
    fn deadline_exceeded(&self, _error: &Self::Error) -> bool { false }
}
```

**A parameter, by value, on both request-time methods.** By value because it is two `Copy` words and
carries no secret; on `dry_run` as well as `execute` because against a networked data system the
pre-flight is a round trip that spends the budget, and a pre-flight with a budget of its own is how
one answer came to make two calls with two budgets. `verify_anchor`, `preflight` and `declared_key`
are the boot path - no request, no request timeout - and are unchanged: BigQuery bounds them with its
configured job bounds, the engine does not bound them, and this record does not claim otherwise.

**An instant, not a duration.** A duration has to be re-derived at every call site from a start
nobody carries, and the result is arithmetic - `CALLS_PER_ANSWER` is what that arithmetic looks like
when it has to live in another crate. An instant makes *what is left* a read. Monotonic
(`std::time::Instant`) and not a wall clock, for the reason `CallDeadline` already gives: a stepped
clock is a job abandoned early or one that outlives its caller. It is not recorded in the audit
record; the refusal carries the configured budget, which is the number an operator can act on.

**Opened by the transport at arrival, before admission.** The admission wait is inside the caller's
bound on both transports, so a deadline opened after `admit` would exceed what the caller was
promised by however long the wait took - the same defect the agent surface had for one release with
the reply deadline, found by reading both paths. On HTTP the layer that already holds the bound
opens it and hands it down as a request extension; on the agent surface the function that already
wraps both waits opens it; the command-line tool opens one from the same settings key. `Surface::answer`
takes it, so a transport cannot forget it - the same shape as the working-set ceiling, which reaches
`answer` as a parameter and not as a global.

**The budget is the request timeout minus a fixed reply margin, in one constructor.**
`RequestTimeout::budget()` is `request_timeout - REPLY_MARGIN` with the margin one second, and
`RequestTimeout::parse` refuses a timeout that does not exceed the margin - so the smallest accepted
request timeout becomes two seconds, and a one-second value is a startup refusal naming the margin.
The margin exists because the transport's own give-up stays where it is, as the backstop for an
adapter that does not honour the deadline, and two bounds at the same instant are a race the backstop
wins: the caller would see `408` for a question that was in fact stopped. Fixed rather than
proportional because what it covers - the cancellation reaching back through the driver, the audit
write, the response - does not scale with the timeout. Held by a test that adds the two back together
and by the parse refusal; the shipped default of thirty seconds becomes a budget of twenty-nine.

**Each adapter stops the data system with what is left, its own way.** The port makes the budget
unignorable - an adapter that does not read it has a parameter it does not read, visible in review -
and does not make the stop uniform, because it cannot: the interrupts are the data systems' own.

| Adapter                                 | Mechanism                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | Enforced BY the data system                                                                                                                                                                                                                                       | Only observed by sutura                                                                                                                                                                                                                                                                                                                                                                                            |
| --------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `sutura-exec-datafusion` (shipped)      | `tokio::time::timeout(remaining, rows)` inside `block_on`, on a runtime that now enables its timer; dropping the future drops the stream, and the engine's own spawned partition tasks request abort on drop (`datafusion-common-runtime`'s `SpawnedTask`). The physical optimizer's default `EnsureCooperative` rule wraps a non-cooperative leaf or eager boundary that has no cooperative ancestor, so the plan has yield points where a dropped future can land                                                                                                                                                                                                 | The engine is this process, so *the data system* is the engine's operators: work stops at the next yield point, memory reservations are released with the operators                                                                                               | Planning (analyzer, optimizer) is synchronous inside the future and is not interrupted; one started blocking file read (one range of one file, `object_store`'s `maybe_spawn_blocking`) runs to its end; nothing after it is polled                                                                                                                                                                                |
| `sutura-exec-bigquery` (not shipped)    | `CallDeadline` opened FROM the port's deadline rather than from the configured job bounds; `timeoutMs` and `jobTimeoutMs` are what is left; `DeadlineSpent` before the send when nothing is                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | `jobTimeoutMs`: the service is asked to stop the job and stop billing. No `jobs.cancel` is sent - this is the same request field that bounds the job, not a second call - and the reply for a job actually stopped this way is unmeasured against a real endpoint | The socket allowance (`CONNECT_MARGIN`) above what is left; the cancelled job's reply crossing the network inside the reply margin - when it does not, the caller sees the transport's `408` and the audit record carries the refusal                                                                                                                                                                              |
| `sutura-exec-postgres` (dev-dependency) | Certified `dry_run`/`execute`: the connection's own execution lock is acquired FIRST, then `SET LOCAL statement_timeout = <remaining ms>` (`NonZeroU32` - the compiler holds it non-zero), scoped to a transaction each call opens and always rolls back (even when `SET LOCAL` itself was refused), clamped to the connect-time ceiling (never widened past it); `SQLSTATE 57014 query_canceled` or a local `DeadlineSpent` (a budget found spent once the lock is held) is the predicate. The raw SQL tool's own path (`execute_raw`) also carries the per-request deadline, with the same lock-first-then-check ordering and the same connect-time ceiling clamp | The server aborts the statement itself for both paths; a lock-blocked `PREPARE` too, since `statement_timeout` bounds the whole statement including a lock wait inside it                                                                                         | The wait for the execution lock is itself outside the deadline - unbounded, and not what the app's own pre-call check sees, since that check runs before the wait starts. Two extra round trips per call (`BEGIN`+`SET LOCAL`, then `ROLLBACK`), themselves bounded by nothing but the socket; `57014` is also what an operator's manual `pg_cancel_backend` produces, and the predicate cannot tell the two apart |
| `sutura-exec-duckdb` (dev-dependency)   | Nothing in the first slices. The driver exposes an interrupt handle; honouring the deadline needs a watchdog thread per call                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | -                                                                                                                                                                                                                                                                 | Everything. It is a test venue, and its column stays empty until somebody pays for the thread                                                                                                                                                                                                                                                                                                                      |

**What is refused BEFORE the data system is asked**, in `sutura_app`, against the one instant: a
budget already spent when `dry_run` would be called, when `execute` would be called, or when the next
leg would start. This is 0008 part 4's *a leg that would start after `not_after` is not attempted*,
applied to the deadline, and it is where a slow admission wait or a slow first leg is caught. The
adapters check again on their own side - BigQuery does today - because an adapter may not assume who
called it.

**Not taken: per-adapter deadlines with no port change.** It is what exists and it is defensible: a
deadline the data system enforces is the only kind that actually cancels, and BigQuery's is one.
What it cannot do is share a budget across the calls one answer makes, so every adapter would carry
its own copy of `CALLS_PER_ANSWER` - a constant about `sutura_app` living in N crates, checked by
nothing in any of them - and an adapter that carried no deadline at all would be indistinguishable
from one that did. The port carrying it is what makes the omission visible.

**Not taken: an asynchronous port.** It would let the transport's own timeout drop the future and
cancel for free where the adapter's work is a future. It is a rewrite of every adapter and of the
composition roots that `block_on` a synchronous interior, for one property this record gets with a
parameter, and it would make the engine's `block_on` on its own runtime a nested-runtime problem.
0008 part 3 decided the interior names no framework; nothing here needs it to.

**Not taken: a cancellation token instead of a deadline.** A token would also carry a peer's
`notifications/cancelled`, which the agent surface delivers and nothing reads. It is the more
general shape and the more expensive one: every adapter needs a thread or a future watching it, where
a deadline is a number each data system already takes. The peer-cancellation half is a later change
that can arrive as a second reason the same predicate answers `true`; nothing here forecloses it.

## Decision 2: running out of time is a refusal, and not a `503`

`RefusalReason::DeadlineExceeded { budget_seconds: u64 }`, code `deadline_exceeded`, `422` on HTTP,
the refusal channel on the agent surface. Mapped in `sutura_app::answer` and in `execute_leg` from
the predicate, after `working_set_exhausted` and `result_did_not_fit` and before `source_refused`,
and produced directly there for a budget found spent before a call.

**Both ways, once.** For a failure: time is load-dependent in a way memory is not - the same
question under less load may finish, so *repeating this without modification will fail the same
way*, which is what `422` promises, is likely here rather than certain; a deadline is also what a
data system in trouble looks like from outside, and a refusal invites a caller to narrow a question
that was fine. For a refusal: the deployment decided the bound and the data system enforced it, so
something WAS judged - which is the line the agent surface draws for its own `timeout` failure, and
it falls on the other side here; a `503` invites an automatic retry that spends the whole budget at
the data system again, and on the one adapter where the budget is money it bills again; a `408`
already means *the transport gave up* and reusing it would make the two indistinguishable; and an
`Err` writes no audit record, so a question the deployment stopped at a configured bound would leave
no outcome anywhere. The retry loop and the missing record decide it, and they are the same two
reasons `ResourcesExhausted` and `ResultTooLarge` won this argument. The load-dependence is stated in
the sentence rather than denied: the guide tells an agent to narrow, and says a narrower question is
what changes the outcome.

**What the variant carries: the configured budget, in seconds.** A configured number, the same for
every caller, safe in a log, and the number an operator tunes - `ResourcesExhausted` carries its
ceiling for the same reason. Not how long the question would have taken, which nobody knows, and not
which leg spent it, which would tell a caller how the deployment's sources compare.

**The transport's own `timeout` stays, and now means one thing.** Before this record it was the only
statement about time. After it, `408`/the failure channel means *the caller's bound passed and this
deployment cannot say whether the question stopped* - which is true exactly when an adapter did not
honour the deadline inside the reply margin. The refusal means *it stopped, here is the budget*.

**Not taken: a failure with a new status.** A `504` would be honest about the class and is a 5xx,
so every client that branches on the class retries it. A `408` is taken.

## Decision 3: a federated answer shares one instant, and there is no division

Legs run one after another (0008 part 4), so the wall clock bounds their sum. The whole of the
answer's arithmetic is therefore: the same `Deadline` is handed to every leg, and before each leg
`sutura_app::federated::execute_leg` asks what is left. Leg 2 sees what leg 1 left, without anybody
computing a share. The refusal for a budget leg 1 spent names the same variant; which leg spent it is
in the audit record's leg entries and not in the caller's sentence.

**The combine is outside it, and `docs/adr/0039` step 3 did not change that.** The combine is a
`DataFusion` plan over batches already in memory now - `sutura_domain::plan::FederationCombiner`,
implemented in `sutura-exec-datafusion` - bounded by the working-set ceiling and not by time. The
last thing the deadline bounds is the last leg; a combine that outruns the reply margin surfaces as
the transport's `408`. Stated rather than closed: the port's signature carried no `Deadline`, so
there was nowhere for a caller to hand one over (the eighth amendment gives it one). **Closing it is the same change the adapters' own deadlines were** - a
`tokio::time::timeout` around the combine, which the engine's `Warehouse::execute` already does for a
leg - and it is not made here.

**Not taken: dividing the budget per leg.** A share per leg is a number with an assumption in it -
that the legs are alike - and the wrong one refuses a question whose fast leg would have left its
slow leg plenty. It is `CALLS_PER_ANSWER` again, one level up.

**Not taken: the minimum over per-source overrides.** 0009 planned a global deadline with per-source
overrides, minimum over the sources a plan touches. No override exists in the settings tree today and
nothing needs one; adding the key ahead of a source that needs it is a bound nobody measured. When one
arrives it shortens the budget the transport opens and changes nothing on the port.

## What holds it, and what does not

| Claim                                                        | Held by                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | Does not reach                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| No request-time execution runs without a deadline            | The two port methods take one and neither has a default body that could omit it; a `compile_fail` doctest for the call without one, with the compiling twin beside it                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | The boot path: `verify_anchor`, `preflight`, `declared_key`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| Opened once per request, by the transport, before admission  | For the raw tool, by one cell per transport that queues a call behind the only slot and reads what is left of its deadline at the port: `sutura-http`'s `a_raw_statements_deadline_opens_before_it_waits_for_a_slot` and `sutura-mcp`'s `a_raw_calls_deadline_opens_before_it_waits_for_a_slot`. For the certified question, by READING `router.rs`'s layer order (HTTP: `enforce_timeout` is layered outside the versioned subtree's rate-limit and token layers) and `server::answer` (MCP: `Deadline::opened_at` precedes `admitted(..)` inside the same `timeout`) - not by a test on either surface                                                                                                                                                                                                                                                                                                                                                                                  | The certified question: a transport that opened its deadline AFTER admission would not be caught. On either path, a deadline re-derived inside the app would not be caught either                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| The budget fits inside the caller's bound                    | `RequestTimeout::parse` refuses a timeout at or below the margin; one test that `budget + REPLY_MARGIN == timeout`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | `Budget::parse` is `pub`, so a test or a third transport can open a larger one; what holds production is that one constructor and review                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| The engine returns after the deadline at a cooperative yield | `sutura-exec-datafusion` wraps `rows` in `tokio::time::timeout` on a runtime built with `enable_time()`. Two runtime tests register a `StreamingTable` that does not finish on its own, open a 200ms budget, and assert the call returns inside the budget plus a 300ms tolerance and before the source's own 2s end; the predicate answers `true` and the source's `Drop` fires. A third test proves a spent deadline never lets the plan touch the source by counting executions                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | A non-yielding operator, planning (the analyzer and optimizer), and one started blocking file read stay unreached. **The stop is at the next cooperative yield, not at the instant**: each runnable partition task spends a 128-batch budget before the timer is heard, so overrun scales with `target_partitions` and batch cost; measured 825ms against a 200ms budget with 12 partitions on the current-thread runtime and 290ms with 2 workers. Dropping the rows future requests cancellation of spawned asynchronous tasks; already-running blocking work is not synchronously killed and may outlive the refusal                                     |
| Postgres stops the certified path at the deadline            | `SET LOCAL statement_timeout` sent before `dry_run`'s prepare and `execute`'s statement, inside a transaction this adapter opens (after its execution lock) and always rolls back; `57014 query_canceled` or a local `DeadlineSpent` is `deadline_exceeded`'s predicate. Three gate-reachable tests on the Postgres tier (`crates/sutura-exec-postgres/tests/deadline.rs`): a statement cross-joined with `pg_sleep` under a small budget returns `DeadlineExceeded` well inside it; a `PREPARE` blocked on a table another connection holds `ACCESS EXCLUSIVE` is stopped the same way, covering the `Prepare` arm; and a third cell reads `pg_settings.setting` for `statement_timeout` back through the certified path, proving the per-statement value rather than the connect-time ceiling. A hermetic cell (`src/tests.rs`) proves the clamp is structurally never zero (`NonZeroU32`) for a deadline grazing its own budget, whichever of the two internal branches actually fires | `57014` is also what a manual `pg_cancel_backend` produces, indistinguishable to the predicate. The wait for the execution lock is itself outside the deadline - unbounded - which is what `DeadlineSpent` catches after the fact rather than the port's own pre-call check, which runs before that wait. The round trip that opens the transaction and sets the timeout is itself bounded by nothing but the socket                                                                                                                                                                                                                                        |
| BigQuery asks the service to stop the job at the deadline    | `timeoutMs`/`jobTimeoutMs` derive from what the port's `Deadline` says is left, read once per call rather than from this adapter's own configured job bounds; a spent deadline refuses (`DeadlineSpent`) before the credential exchange is asked. Pinned at `call_body`, a pure function unit cells hold directly: the request body carries what is LEFT of the call after the exchange, not the configured ceiling, and a spent deadline refuses before either is built. `submit` handing `call_body` the SAME `call` the exchange was handed - rather than a fresh window - is read at the one call site, not measured: `HOST` is unreachable from a hermetic test by design, so nothing here sends a request to observe what actually reached the service. One acceptance cell runs the real composition (real wire, real credential) against a deliberately already-spent deadline and needs no network timing to be deterministic                                                    | **The service's own reply for a job it stopped at `jobTimeoutMs` is documented, not measured against a real endpoint** - `WireError::NotComplete`'s doc names the argument and the acceptance cell that could not close it without racing a real deadline against this crate's own corpus fixture size. **The credential broker's own per-subject token exchange (`sutura-serve`'s `StsOverHttp`) does not read the port's `Deadline` at all** - it has no such parameter on its own trait, and still opens its bound from this transport's configured job bounds, derived from the request timeout's budget rather than the port's own per-request instant |
| Running out of time is a refusal                             | Three exhaustive matches, `check-refusal-coverage`'s provocation, one app-level test through a fake whose error satisfies the predicate                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | The transport race for an adapter slower than the margin                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| A spent budget is not executed                               | An app-level test with a fake that records calls and a deadline opened in the past                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | Nothing - but it is the weaker half; the data system stopping is the claim that matters                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |

## Limits, stated once more where a reader will look for them

- **Leg 2 is untouched.** A deadline is a bound on how long a source works for the deployment's
  identity or the asker's; it says nothing about which identity executed. Nothing published executes
  as the asker.
- **Cancellation is at the data system's granularity, not instantaneous.** The table above says what
  each one is. None of the three is *a thread is killed*.
- **The reply margin is a fixed second.** It is measured against the engine and not against a
  network. On BigQuery the reply of a cancelled job may take longer, and the caller then sees `408`
  while the audit record says the job was stopped.
- **On the engine's current-thread runtime, a stopped question's task tree is reaped on the NEXT
  `block_on`, not when `execute` returns.** Aborting a partition task is a request the runtime
  services at that task's own next poll (see the port's own limit above), and a current-thread
  runtime has no turn to give it without a caller entering `block_on` again - measured with a
  spinning source: 312 batches produced by the time `execute` returned, 325 after one further
  `block_on` on the same adapter, then flat. Until that next call, the stopped question's memory
  reservations and any not-yet-aborted leaf survive. The multi-thread runtime has no such gap - its
  workers keep running independently and reap on their own.
- **The DuckDB adapter observes nothing.** Its row is empty on purpose. *(Superseded by the Sixth amendment.)*
- **The raw SQL tool is stopped by the smaller of its own budget and a ceiling.** On Postgres,
  `run_raw` sends what is left of the deadline as `SET LOCAL statement_timeout`, clamped to the
  `SUTURA_DEV_STATEMENT_TIMEOUT_MS` this deployment configured at connect. When the ceiling fires
  first, the stop still reads as `DeadlineExceeded` carrying the configured budget - a number larger
  than the time the statement was actually given.
- **A cost budget is a different bound.** Time and money are not interchangeable and the BigQuery
  bytes-billed ceiling stays where it is.
- **BigQuery's `jobTimeoutMs` reply shape is documented, not yet measured against a real endpoint.**
  `crate::wire::WireError::NotComplete`'s own doc names the argument for treating it as
  `deadline_exceeded` and the acceptance cell that could not close it: a statement racing a real
  deadline needs to reliably outrun the budget, and this crate's corpus fixture is too small to lose
  that race without flaking against a project that bills for every attempt. What ships instead is
  the narrower, deterministic claim - a spent port deadline refuses through the real wire and
  credential before anything is sent - and this gap stays open until a fixture exists that is slow
  on purpose.

## Amendment, 2026-09-16: `StsOverHttp` is wired by `sutura-cli` now

*What holds it, and what does not*'s BigQuery row named `StsOverHttp` as "`sutura-serve`'s". It is
`sutura_exec_bigquery::wire::StsOverHttp`, wired by the composition root - `sutura-serve` folded into
`sutura-cli`'s `serve` module (`github.com/telekom/sutura#685` step 2) - and the claim that it does
not read the port's `Deadline` at all is otherwise unaffected.

## Second amendment, 2026-09-21: `StsOverHttp` is deleted, so the row above is about nothing

The amendment above corrects *whose* `StsOverHttp` it is. There is no `StsOverHttp`: it went with the
BigQuery HTTP transport and then with the exchanging broker itself (`docs/adr/0018`, fifth and eighth
amendments), and `sutura_exec_bigquery` has no `wire` module at all now. **So the gap that row
recorded - an exchange that ignores the port's `Deadline` - is closed by deletion rather than by a
deadline reaching it**, which is worth separating from the rest of this record: nothing was fixed.

**And the BigQuery row's other half is now false in the other direction.** *What holds it, and what
does not* has the port's `Deadline` reaching the wire as `timeoutMs`/`jobTimeoutMs`; those were
`jobs.query` request parameters, and the ADBC transport sends nothing of the sort. `JobDeadline::Port`
still reaches `JobRequest`, `JobRequest::deadline` still reads it, and the only implementor never
looks - measured by grepping the one `JobTransport` implementor for the field, whose sole reader is a
test fake. So for BigQuery this decision's in-process half holds (a question whose deadline is spent
is refused before the call) and its at-the-source half reaches nothing: **a running BigQuery job is
not cancelled, and nothing bounds how long it takes.** `docs/serving.md`'s
`server.request_timeout_seconds` row says the same thing where an operator reads it.

**Third amendment: the ADBC transport sends the deadline again.** `adbc::prepared` sets the pinned
driver's `bigquery.query.job_timeout` (read off `go/statement.go`'s `SetOptionInt`, milliseconds) to
what is left of a `JobDeadline::Port`, rounded up because the driver reads `0` as unbounded, and
refuses a spent one as `DeadlineSpent` before anything is sent; the boot path sends no time bound.
Held by fake-statement cells in `adbc/tests.rs`. **The limit:** `jobTimeoutMs` is the service's
best-effort stop, this process cancels nothing itself (the driver's `Statement::cancel` is not
wired), a job stopped that way reads as a job failure rather than `deadline_exceeded`, and none of it
has been run against the service yet.

## Third amendment, 2026-09-26: the adapter cancels the job, and the MCP server reads a peer's cancellation

The paragraph opened **Third amendment** above sits inside the second amendment's section, so this
is the third `##` amendment. It corrects two sentences:

1. That paragraph's limit says "this process cancels nothing itself (the driver's
   `Statement::cancel` is not wired)". `adbc::run_to_deadline` now races the call against the
   port's deadline; when the deadline fires it answers `AdbcError::DeadlineElapsed`, which
   `deadline_exceeded` reads, and asks a clone of the statement to `Statement::cancel` on its own
   thread. That cancel queues behind the driver's statement lock rather than pre-empting a blocking
   call, and `run_to_deadline`'s own doc states the limit. A job the service stops at
   `jobTimeoutMs` still reads as a job failure, as that paragraph says.
2. *Not taken: a cancellation token* says the agent surface delivers `notifications/cancelled` "and
   nothing reads" it. `sutura_mcp`'s `ask_metric` and `run_sql` arms select on the request's
   cancellation token and stop waiting when a peer cancels. Stopping the wait cancels no port call.

None of this has been run against the BigQuery service.

## Fourth amendment, 2026-09-29: the raw SQL path carries a per-request deadline

`Warehouse::execute_raw` takes a `Deadline`, and `PostgresWarehouse::run_raw` sends what is left of
it as `SET LOCAL statement_timeout` inside the same `BEGIN READ ONLY`, clamped to the connect-time
ceiling (`SUTURA_DEV_STATEMENT_TIMEOUT_MS`) the way `run_with_deadline` clamps the certified path.
Once the execution lock is held, `refuse_if_spent` refuses a budget spent while queued for it, so
that call never reaches the server. Corrected where they stand: the header's *"Postgres's raw SQL
path has no per-request deadline"*, the Postgres row of the adapter table, the raw-tool limit of
*What holds it*'s Postgres row, and the raw-tool bullet under *Limits*. *What holds it*'s
before-admission row now names a cell per transport for the raw tool; the certified question's
opening is still held by reading.

## Fifth amendment, 2026-10-02: Postgres connects per call, outside the deadline, and holds no lock

`github.com/telekom/sutura#913` answers every Postgres source over the ADBC driver, and the
connection's own execution lock is gone, so the lock-first ordering in Decision 1's adapter table,
*What holds it*'s certified-path row and the Fourth amendment's "once the execution lock is held"
no longer describe the code. What runs now, on the certified and the raw path alike
(`crates/sutura-exec-postgres/src/adbc.rs`, `adbc/session.rs`): `refuse_if_spent` refuses a spent
budget before the driver is loaded; the driver is loaded and one connection opened per call; a
budget spent by then is refused locally as `DeadlineSpent`; and what is left is sent as
`SET LOCAL statement_timeout`, clamped to the connect-time ceiling, inside a transaction the driver
opens and this adapter always rolls back. `57014`, `DeadlineSpent`, or a stream that fails once
that timeout has run out is `deadline_exceeded`.

**The limit moves rather than closes.** Loading the driver and connecting are outside the deadline
and unbounded: `Conninfo` writes no `connect_timeout`, so with `PGCONNECT_TIMEOUT` unset a server
that never answers holds the call, and its admission permit, until the OS gives up on the connect -
libpq's documented default, not measured here. The six tier cells in
`crates/sutura-exec-postgres/tests/deadline.rs` run against the new transport.

## Sixth amendment, 2026-10-06: the DuckDB adapter stops a statement at the deadline

The limit "carried, not enforced" on `sutura-exec-duckdb` is closed (`telekom/sutura#1236`). Measured
on the pinned driver: `ConnectionCancel` from another thread ends a running `execute` in about the
cancel's own latency, with `INTERRUPT Error: Interrupted!` and the error detail
`duckdb:error_type = Interrupt`; `StatementCancel` does not, because the driver manager holds the
statement's lock for the whole `execute`, so the cancel waits for the call it should stop.

What runs now, in `Warehouse::execute` and, on a database `DuckDbWarehouse::open` opened,
`Warehouse::execute_raw`: a spent budget is refused before the statement starts; a scoped watchdog
thread waits for what is left of the deadline and cancels the connection; a failure that carries
`Interrupt` after the watchdog fired is `deadline_exceeded`, so a refusal by name and not a
retryable error. An interrupt the watchdog did not cause stays the engine's own error. The watchdog
is armed before the driver prepares, because the driver runs every statement of a raw string but
the last while preparing it; an interrupt there carries the message and no detail, so the message is
read too. `dry_run` only prepares and still carries the deadline.

**What this supersedes.** Decision 1's table row for `sutura-exec-duckdb` - "(dev-dependency)",
"Nothing in the first slices" and "It is a test venue" - and the limit "The DuckDB adapter observes
nothing". The mechanism is the watchdog above, the stop is the engine's own interrupt, and the crate
is now also the optional dependency behind `sutura-cli`'s default-off `duckdb` feature, which a
`kind: duckdb` source opens.

**Limit.** The stop lands at the engine's next interrupt check, not at the instant, and a failed
cancel leaves the statement to finish. Binding a statement is not interrupted, and the optimizer
checks for an interrupt only at the start of each of its passes (read in the pinned DuckDB source,
not measured); on the raw path the screen's nesting bound is what keeps their cost small on the
shapes measured. The cells are
`a_statement_still_running_at_its_deadline_is_stopped_and_refused_by_name` and, for the raw path
and a long statement placed before a raw string's last,
`a_raw_statement_still_running_at_its_deadline_is_stopped_and_refused_by_name`. A spent budget is
`a_raw_statement_whose_budget_is_already_spent_is_refused_by_name`. The pinned driver's `execute`
returns only once a statement has finished, even one whose first rows are ready at once, so the
stop is always an `execute` or prepare failure and never one of the stream it hands back.

## Seventh amendment, 2026-11-25: a raw policy-search leg gets a second, narrower margin

`docs/raw-text-search.md`'s named refusal (`policy_search_needs_narrowing`) races the same `408`
backstop this record's Decision 2 already names, and loses it worse than an ordinary leg: a
policy-column read also pays for local masking and this leg's own classification of the adapter's
failure AFTER the port call returns, both inside the one-second `REPLY_MARGIN` that margin was
sized for an adapter's teardown alone. `sutura_app::raw::POLICY_LEG_TEARDOWN_MARGIN` (two seconds,
`crates/sutura-app/src/raw.rs`) is carved out of such a leg's own `Deadline` on top of the
`REPLY_MARGIN` already subtracted from the request timeout - narrower than the leg's
`remaining_at`, never wider, and only for a leg this request classifies as a policy-column read.
An unread or non-policy leg keeps the budget Decision 1 already describes, unnarrowed.

**Only when the narrowed budget is itself still usable.** Subtracting a fixed margin from a small
remaining budget can leave a near-zero or negative one; a deployment configuring a low
`server.request_timeout_seconds` reaches a policy leg with little more than the margin left on
every such read. Refusing there before the data system is ever asked is worse than the race this
margin exists to narrow, so the leg narrows only when
`remaining.saturating_sub(POLICY_LEG_TEARDOWN_MARGIN) >= POLICY_LEG_MIN_BUDGET` - a second,
SMALLER floor (one second, `crates/sutura-app/src/raw.rs`), not the margin again. The first version
of this amendment checked the floor against the margin itself; an HTTP-level regression cell at a
`request_timeout_seconds` of 5s caught that it narrowed too rarely to matter at a realistic low
timeout, never reaching the `422` ahead of the transport's own `408`. Below `POLICY_LEG_MIN_BUDGET`
the leg keeps the full, unnarrowed remaining budget instead - the behaviour before this margin
existed, which still risks losing the race this amendment opens.

**What this does not close.** There is no tokio-level abort tied to this margin, the same limit
Decision 1's table already states per adapter: an adapter that ignores the deadline it is handed
can still run past it and lose the race to the transport's generic `408`, exactly as before this
margin existed, only later. The margin narrows the window; it does not add an interrupt. Held by
`crates/sutura-app/src/raw/policy_search.rs`'s
`a_policy_leg_is_narrowed_by_the_full_margin_when_the_remaining_budget_affords_it`,
`a_policy_leg_keeps_the_full_budget_when_narrowing_would_leave_too_little`,
`a_policy_leg_in_the_low_timeout_band_narrows_once_the_floor_still_allows_it` and
`a_policy_leg_below_the_floor_keeps_the_full_budget_rather_than_a_too_thin_one`, which read the
`Deadline` the port was handed rather than timing anything, plus
`crates/sutura-http/src/harness/run_sql.rs`'s
`a_policy_search_leg_past_its_deadline_reaches_the_caller_by_name_ahead_of_the_408`, proving the
named refusal is what a caller sees ahead of the transport's `408` under a slow adapter over the
real transport.

## Eighth amendment, 2026-12-16: the combiner port carries the deadline

`FederationCombiner::{combine, execute}` and `DrillAcrossCombiner::{merge, execute_across}` take the
request's `Deadline` by value, and `sutura_app::federated` hands them the same one every leg ran
under. The only implementor, `sutura-exec-datafusion`, uses it where the combine waits: physical
planning and the completion barrier of a combine across nodes run to what is left of it, in place of
a fixed cap of the operation's own that could refuse a correct answer the caller still had time for
or outlive the request.

Running out is `RefusalReason::DeadlineExceeded` naming the request budget, through the port
predicate `FederationCombiner::deadline_exceeded`: a deadline already spent when the combine
starts (with `distributed` built), one that runs out during planning, and an engine or stream failure seen once it is spent,
because the barrier's own timeout reaches the stream as an engine error.

**What this does not close.** A combine on one node is still bounded by memory and not by time, and
a native worker read already running can outlive the deadline. An engine failure is read against the
clock after it arrives, so one that arrives first for another reason keeps that reason. The barrier
keeps one cap of its own, `STALLED` (30 s of silence while it waits for a native read that outlived
its stream), which can refuse a correct answer the caller had time for. The predicate defaults to
`false`: an implementor that waits and keeps the default answers a spent deadline as an internal
failure. Held by `receipts/tests.rs`, `combine/tests/refusals.rs`,
`combine/tests/across/served_split/stalled.rs` and `federated/tests/combine_deadline_test.rs`.
