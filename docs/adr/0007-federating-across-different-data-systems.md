---
title: Federating across different data systems
description: The two tracks for BigQuery, Postgres and Oracle - one source is a whole-query pushdown in that system's dialect and involves no federation, several sources are per-source legs rendered by sutura-sql and combined above the port - the three leg shapes and the two-variant plan type that expresses them, why the combiner is DataFusion while the statement generator never is, why a compiled dialect is a golden and not a feature flag, where the RowSet-to-Arrow boundary lived before ADR 0039 moved the port to Arrow and what the leg size bound does and does not reach, which of the six single-source assumptions each branch forces in what order, and why attaching several databases was declined outright rather than sequenced.
---

# Federating across different data systems

Status: accepted, and **partly built** - amended in place by the blocks below. *Nothing
here is built* was the status when this was written and is corrected rather than left: the splitter,
the leg types, the per-dialect rendering, the combine and the orchestrating call all exist,
`sutura-exec-datafusion` executes a leg, and a deployment can hold two KINDS of data system at
once (*Second amendment, 2026-09-16*; *Third amendment, 2026-09-19* widens a dimension's `via` to a
chain; *Fourth amendment, 2026-09-21* retires the working-set and deadline figures against the
records that now carry them; *Fifth amendment, 2026-09-22* is the one that closes the largest absence
this record carried - **the second driven port designed below is BUILT**). Oracle now has a linked
adapter; the seventh amendment records its evidence limit. The code this decision led to is cited
beside each amendment. __Read
*Amendment, 2026-09-16* before citing the `feat/source-registry` bullet under *The order, by
branch*__ - it names an absence that has since become false.
[Several databases behind one data system](0006-several-databases-behind-one-data-system.md) declined
both a federation crate and attaching several databases below the port. This record decides
what is built instead, for the systems that are three separate logins: BigQuery, Postgres and Oracle.

**Amended, and the amendment is finished rather than announced.** This record decided that a measure
which cannot be re-aggregated across legs is REFUSED.
[The plan](0009-the-plan-from-one-source-to-many.md) decides the opposite and supersedes it: push what
descends, and otherwise retrieve finer-grained rows and compute above. Decision 3 of the same record
retires the per-leg **row** cap in favour of a working set bounded in bytes.

**Corrected, and this is the one worth reading before citing either record: the two disagreed until
[the plan's seventh amendment](0009-the-plan-from-one-source-to-many.md).** The plan changed the DEFAULT -
push what descends, retrieve and compute above - and for a while the tree kept this record's refusal
for the measures that cannot be recombined at all: `RefusalReason::MeasureDoesNotFederate`, raised by
the splitter for a distinct count. **That refusal is deleted and the plan's decision is what the tree
does:** a distinct count across two sources is answered, the fact leg carrying the distinct column as
a key and the combine counting it above, and `docs/adr/0005`'s status table no longer carries the row.
So the paragraph above agrees with the tree again, and the earlier correction that said otherwise is
what this one replaces.

A previous revision of this page put those two facts in this paragraph and left four later parts
arguing the withdrawn design: an ordered step whose evidence was a refusal that no longer exists
(**it existed when this was written and is deleted since - see the correction above**), a
guarantee table asserting both that a non-combinable measure refuses and that a per-leg cap is
asserted, and two open questions that were closed. **Each is rewritten below rather than struck.** A
banner over a live design is the shape this repository has already paid for once, and a reader who
opens this record in the middle has no way to know a banner exists at the top.

**Amended a second time, and again in place - and that amendment was REVERSED by owner
instruction and has now been BUILT, so read this block as one paragraph rather than three.** This
record originally decided *the combiner is DataFusion*. The second amendment said it was NOT, on the
evidence of what had been built: the combine as built was `sutura_domain::plan::FederatedPlan::combine`,
a pure domain function that no adapter was on the path of, so the second driven port this record
designed did not exist.
**[Arrow and DataFusion override the hand-written combiner](0039-arrow-and-datafusion-override-the-hand-written-combiner.md)
restores the original decision**: the combiner is DataFusion, so that a later multi-node move adopts
a mechanism instead of redeveloping one. *Fifth amendment, 2026-09-22* is that decision built -
`sutura_domain::plan::FederationCombiner`, implemented by `sutura_exec_datafusion::DataFusionCombiner`
and wired at the composition root - and the hand-written function is deleted.
`datafusion-federation` is **still not** the mechanism: 0039's step 4 is blocked ahead of an upstream
manifest change (*corrected by the twelfth amendment: that change is released, and step 4 waits for
its caller; corrected by the fourth amendment of `docs/adr/0039`: that caller exists as
`SourceProvider`, and what is missing is a cut that runs it*), so what is built is our own `DataFusion` plan behind that port, and the crate plugs
in where the port already is. What that record adds is where the implementation lives - an ADAPTER
crate, because `ALLOWED_IN_DOMAIN`'s line is *no runtime, no client, no engine* and DataFusion is an
engine - and what it costs, per step, with the measurement that bounds each. **What survives every
revision is the part that decided the shape:** per-source legs, each a whole mono-source plan, each
rendered or built in its own adapter, joined and re-aggregated above the port. Only the identity of
the thing above the port has moved, and it has moved back.

That amendment is what permits `sutura-exec-datafusion` to declare
`Warehouse::EXECUTES_LEGS`, and it is this record's own sentence that permits it rather than a new
one: *`sutura-exec-datafusion` keeps its `Warehouse` impl for local files, **because the engine is
also a data source**, and the combiner is a separate implementor of a separate port.* With the
combine in the domain, the engine's only role is the data source's, and whether that data source can
run one source's share of an answer is an ordinary capability question. The adapter's own comment
said a leg arriving there *would mean the composition is wrong* and gave *there is no splitter* as
its reason; the splitter has existed since `sutura_semantic::federated_plan`, and that comment is
retired with the arm it guarded.

**What the reversal costs, said where the withdrawal is.** The refusal was cheap and the pull-up is
not. A measure that does not descend is answered by transporting finer-grained rows, so the resource a
refusal used to protect is now protected by a bound - and it also forces a shape decision the refusal
let this record avoid, because a leg carrying distinct keys is not an aggregate and cannot be
represented by the type an aggregate leg uses. *Three leg shapes, and what each costs* below is the
section the reversal wrote, and it is the part of this record the plan has to be reconciled against.

## The decision

**There are two tracks, and only the second one is federation.**

**Track 1 - one data source: query it directly.** Compile the semantic plan to that system's dialect
and push the whole query down. One `QueryPlan`, one statement, one `Warehouse`, one result. This is
what `sutura-sql` and the two existing adapters already do; adding BigQuery, Oracle or Postgres to it
adds a `Dialect` variant, a golden family and an adapter, and relaxes **none** of the six
single-source assumptions. No federation is involved and none should be implied.

**Track 2 - several data sources: our renderer per source, a combiner above the port.** The
semantic plan splits into per-source legs, **each of which is itself a whole mono-source plan** -
never a fragment, and *not* a `QueryPlan`, for the reason *Three leg shapes* gives below: two of the
three leg shapes are things `QueryPlan` cannot say. Each leg is rendered by `sutura-sql` in its own
dialect with its bind parameters and forced quoting intact, or built as a logical plan where the
adapter is the engine itself; each executes through its own `Warehouse` adapter under its own
credential; and the results are joined and re-aggregated above the port. This is the architecture.

**Amended twice and now CORRECT as originally written: DataFusion joins and re-aggregates the
results above the port.** An intermediate revision said the combiner was the DOMAIN's, on the
evidence of `sutura_domain::plan::FederatedPlan::combine` - a pure domain function with no adapter on
its path, which meant `LocalService` was generic in one adapter type and the second driven port
designed below did not exist. *Fifth amendment, 2026-09-22* built the port: the domain declares
`FederationCombiner` and names no engine, `sutura-exec-datafusion` implements it over a real
`DataFusion` plan, `LocalService` is generic in both, and the pure function is deleted. **The reason
the combiner had to be OURS rather than a framework's is the paragraph that follows and it is
unchanged** - what moved is the layer, and it moved to the one that can hold an engine.

**The consequence worth naming, because it is the whole of `telekom/sutura#112`'s second blocker.**
With the combine in the domain, *the engine belongs above the port* stops being a reason the engine
may not be a leg-executing data source - and this record already says it is a data source, in the
sentence quoted in the amendment at the top. So `sutura-exec-datafusion` declaring
`Warehouse::EXECUTES_LEGS` is permitted by this record, and the constant's own documentation is what
keeps that narrow: it is *a missed-optimisation default rather than a missed-security one*, so one
adapter opting in is a capability statement while defaulting every adapter in would be a change of
that argument. **The limit that travels with it:** two data systems are not two identities. The
engine's `IMPERSONATION` is `NoPlaceForASubject`, so every leg it runs runs under one
operating-system identity - *Identity* below is unchanged, and leg 2 is not what this buys.

**The generator is never DataFusion, and that survives the combiner becoming DataFusion - the two
sentences are about different things and mixing them is how the invariant would be lost.**
`datafusion-federation`'s route - DataFusion's unparser rendering the pushed statement - stays
declined for the statement that reaches a data system, and this is the sentence that keeps the
invariants: a value from a question never reaches a statement as text, because every leg is a
`GeneratedQuery` with statement and parameters in separate fields; and no SECOND parser enters the
closure. `polyglot-sql` remains the generator for every dialect, Oracle included.
[ADR 0039](0039-arrow-and-datafusion-override-the-hand-written-combiner.md) step 4 carries what
adopting that crate for PUSHDOWN would cost against this paragraph - the `sql` feature back on, a
second parser and an unparser in the closure - and puts an upstream manifest change ahead of it
rather than trading the sentence away. Stating that precisely, because an overstated control is itself the defect here:
`polyglot-sql` IS a parser and is already in the closure, the golden suite parses every statement it
pins, and `sutura_sql::expression` parses at load. What holds is narrower and still worth having -
nothing parses on the QUERY PATH, and `datafusion`'s `sql` feature stays off, so no second parser and
no unparser arrive. `polyglot-sql` occupies the position `sqlglot` occupies in comparable systems:
**generation per dialect, never transpilation.**

**Attaching several databases is declined, DuckDB included.** Every source reaches the semantic
compiler and standard credentialed access; there is no shape in which one connection stands in for
several sources. It builds none of the track-2 machinery, and the cheapest continuation of it -
attaching a Postgres instead of a file - is the composing-adapter-with-a-synthetic-source-name that
ADR 0006 refused in advance. **Two DuckDB files as two `SourceName`s are the first instance of
track 2**, and that is where the machinery gets built. The argument is in its own section below.

**And the first thing built is neither track.** It is a decision about which aggregates survive being
computed at a finer grouping and added back up, because two of the six in the vocabulary do not, and
**six of the eleven metrics in the shipped corpus use one of those two.** That is track 2's version of
the change that compiles, passes and answers wrongly. The answer is a pull-up rather than a refusal -
finer-grained rows, computed above - and it is the pull-up that makes a leg a shape today's plan type
cannot express, which is the next-to-last section of the decision below.

### The connectors this is built for

Recorded because the shape above is chosen to fit it, not to be exhaustive or scheduled.

| Side     | Now                                                     | Intended                                                                                                                     |
| -------- | ------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| Metadata | a directory of markdown documents with YAML frontmatter | a second markdown/YAML convention, Datahub, OpenMetadata, a catalog held in an RDBMS carrying prompt instructions, BPMN, RDF |
| Data     | DuckDB files and local CSV/Parquet through the engine   | DuckDB, Postgres, BigQuery, Oracle                                                                                           |

Both sides are ports that already exist, and neither list changes the tool surface. A metadata
provider is a `SemanticCatalog`; a data system is a `Warehouse`. Track 2 changes how many
`Warehouse`s a service holds and nothing about how many `SemanticCatalog`s.

## Which claims were run, and which were reasoned

The distinction is kept per claim rather than declared once, because it is the whole credibility of a
record that recommends work nobody has done.

**Run here:** every dialect-rendering fact, from a throwaway crate with its own `[workspace]` table
that renders this repository's own statement shape through the same three calls
`crates/sutura-sql/src/generate.rs:503-508` makes. Every DuckDB fact, against the pinned
`v1.5.5 (Variegata) d8cdaa33fd` from `nix/duckdb.nix`. Every count over the corpus, the aggregate
vocabulary and the dialect features, from the files.

**Reasoned, not run:** what BigQuery and Oracle do with a statement, because neither is reachable
from here. Whether Arrow Flight SQL's prepared-statement binding carries our parameters. Each is
labelled where it is used.

**Taken from elsewhere and not re-derived:** the six single-source assumptions and their citations,
from the survey behind ADR 0006, and that record's measurements of the declined federation crate.

## Track 1: one data source, queried directly

The cheap, high-value track, and the one to build first because it is where the dialect work lives
and track 2 needs the same dialects.

### It is a dialect-coverage question before it is an adapter question

`Cargo.toml:102-110` compiles **three** dialect features: `dialect-duckdb`,
`dialect-postgresql`, `dialect-clickhouse`. `sutura_sql::Dialect` is the matching three-variant closed
enum, and its own doc comment states the rule this record leans on:

> A closed set rather than a passthrough of the dialect layer's thirty-three, because each entry here
> is a claim that we generate correct SQL for it and have a golden that says so.

**Corrected:** the root `Cargo.toml` now compiles **five** dialect features - `dialect-bigquery` and
`dialect-oracle` beside those three.

**BigQuery and Oracle are not compiled.** So track 1 for either is not "write an adapter"; it is
"make the claim, with the golden behind it", and the adapter comes after.

### What enabling a dialect costs, verified

`polyglot-sql` 0.9.2 declares 33 dialect features, `dialect-oracle` and `dialect-bigquery` among
them, and both have real implementation modules. Checked in the registry source and again in the
upstream checkout, which is the same version.

**Corrected:** `polyglot-sql` is now pinned at `0.12.0`.

**Each feature is `[]` - an empty feature list.** It gates a module and pulls no dependency, so
enabling one adds no crate, no licence, no `deny.toml` entry and nothing for `check-boundaries` to
see. The cost is compile time, binary size, and the goldens.

That last one is the whole cost, and it is not small. Rendered through the same call this repository
makes - `Dialect::get(t).generator_config()`, `always_quote_identifiers = true` - the statement shape
from `recurring-revenue-by-region__sql@postgres.snap` came back like this:

| Target       | Quoting           | Time bucket                                                           | Row cap                      | Placeholder              |
| ------------ | ----------------- | --------------------------------------------------------------------- | ---------------------------- | ------------------------ |
| DuckDB       | `"x"` correct     | `DATE_TRUNC('month', c)` correct                                      | `LIMIT` correct              | `?` correct              |
| Postgres     | `"x"` correct     | correct                                                               | correct                      | `$1` correct, ours       |
| ClickHouse   | `"x"` correct     | `dateTrunc(...)` correct                                              | correct                      | `?` correct              |
| **BigQuery** | `` `x` `` correct | `DATE_TRUNC('month', c)` - **wrong argument order and a quoted part** | `LIMIT` correct              | `?` correct              |
| **Oracle**   | `"x"` correct     | `DATE_TRUNC(...)` - **no such function**                              | `LIMIT` - **no such clause** | `?` / `$1` - **neither** |

The BigQuery row is a defect **this repository already predicted, in code, from the other side.**
`crates/sutura-sql/src/expression/refusal.rs:115-118` gives the reason `DATE_TRUNC` is a refused
construct in the authored-SQL hatch:

> every dialect spells the rest differently: `generate_date_trunc` special-cases exactly two dialect
> families, which means **a third compiled dialect would silently get its argument order wrong**

That was written about the hatch and it is a statement about the generator. The probe confirms it from
the generate path: the generic-function branch special-cases ClickHouse and nothing else, and the
semantic-node branch special-cases two dialect families. BigQuery is the third compiled dialect, and
it silently gets its argument order wrong. Reasoned, not run, for the consequence at BigQuery itself:
its signature takes the part as an unquoted keyword in second position, so that call is an error
there rather than a wrong number - a better failure, and still a defect the first golden catches.

### Why a dialect is a golden and not a flag: three dead config fields

The reason none of this can be delegated to the dialect layer's configuration is that its per-dialect
fields are not reliably read. Three are now known, and this repository found two of them
independently before this record:

| Field                                                                  | Set by                    | Read by                                                                                                                         |
| ---------------------------------------------------------------------- | ------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| `parameter_token`                                                      | per dialect               | **nothing.** Recorded at `crates/sutura-sql/src/dialect.rs:8-11`, which is why `PlaceholderStyle` exists                        |
| `aggregate_filter_supported`                                           | six dialects set it false | **nothing.** Recorded at `crates/sutura-sql/src/expression/refusal.rs:122-125`                                                  |
| `limit_fetch_style`, with a `FetchFirst` variant documented for Oracle | four dialects             | **nothing.** Zero read sites in the generator - verified by grep, and verified by setting it and watching the output not change |

And the semantic rewrites that *would* fix Oracle exist and are unreachable. `dialects/oracle.rs:298`
maps `DATE_TRUNC` to Oracle's `TRUNC`. That mapping lives in `transform_function`, reached from
`transform_expr`, which is `#[cfg(feature = "transpile")]` - and `transpile` is deliberately not
compiled here. **The invariant that keeps a transpiler out also keeps the per-dialect rewrite layer
out**, which is a cost of that invariant worth stating plainly rather than a reason to revisit it:
the layer's default `unsupported_level` discards its own diagnostic, which is why it is off.

Two of Oracle's three defects are repairable on our side, and the repair was run. Rendering
`TRUNC(col, 'MM')`, `ParameterStyle::Colon`, and taking the row limit into our own hands:

```sql
SELECT "dim_customer"."region" AS "region",
       CAST(TRUNC("fct_subscription_monthly"."month", 'MM') AS DATE) AS "period",
       SUM("fct_subscription_monthly"."mrr_cents") AS "recurring_revenue"
FROM "fct_subscription_monthly" LEFT JOIN "dim_customer" ON ...
WHERE ... >= :1 AND ... < :2 AND ... = :3
GROUP BY ... ORDER BY ... LIMIT 10001
```

Everything correct except the clause the dead knob was supposed to write. So **the row-limit clause
joins placeholder style and forced quoting as a third thing `dialect.rs` owns per dialect**, and the
counted `LIMIT 10001` claim that `check-guidance` holds becomes dialect-aware on the day Oracle lands.

One more thing forced quoting does, reasoned and not run: Oracle folds an unquoted identifier to
upper case when the table is created, and we quote every identifier always. A model declaring
`table: dim_customer` therefore names `"dim_customer"`, which an Oracle schema built the ordinary way
does not have. Forced quoting is an invariant, so the catalog carries the stored case - which is a
documentation and validation matter, not a generator one, and it is the sort of thing an anchor
catches on the first day rather than a golden.

### Oracle: the driver is the blocker, not the dialect

**Corrected:** this used to say every Rust option wraps Oracle's own client library, which nixpkgs
cannot supply freely. That premise is refuted - `oracledb` is a pure-Rust crate implementing Oracle's
wire protocol directly, with no `build.rs` and no `*-sys` dependency, dual-licensed `UPL-1.0 OR
Apache-2.0`. There is no longer an analogue-of-`nix/duckdb.nix` reason to say no driver builds here.

What is still reasoned and not attempted: whether `oracledb` actually builds under `just validate`'s
nix sandbox, and whether it covers what a `Warehouse` adapter needs - bind parameters, the row-cap
clause, the token-authentication path ADR 0008 defers. The driver question is open again, not closed
either way.

Which is why [Connectors: Arrow Flight, not a driver per data system](../architecture.md) already has the answer and this record adopts it:
**Arrow Flight SQL, uniformly, rather than a linked native driver each.** Under that transport a
leg's adapter is one crate parameterised by an endpoint and a `Dialect` rather than one crate per data
system; the proprietary client lives in a gateway process outside our artifact; and the type mapping
is decided once instead of per adapter. Whether Flight SQL's prepared-statement parameter binding
carries our parameters is **reasoned and not run**, and it is the first thing to verify.

### The order for track 1

Postgres first, and it is nearly free: the dialect is compiled, 21 statement goldens and 21 parameter
goldens exist, and every statement is already parse-checked. What is missing is an adapter and a real
Postgres to point it at - which is where docker compose arrives, below.

Then BigQuery: one dialect feature, one corrected bucket function, one golden family, and a transport
that is HTTP rather than a wire protocol. Then Oracle, which is the transport decision plus the
row-limit clause plus the case question.

## Track 2: several data sources, combined by DataFusion

### The shape

A plan in this system is always one fact table, at most `MAX_DIMENSIONS` = 4 group-by keys, and one
measure. Every join is exactly one hop from the metric's own model, because `check_dimension` refuses
a relationship that does not start there, and no join may duplicate rows, because it refuses a
declared `OneToMany`. That shape is what makes the split expressible: the measure and the bucket
always live on the fact model, and a dimension is always a one-hop lookup beside it.

- **One fact leg**, on the metric's own model's source. Grouped by the time bucket, the answer's local
  keys, **the join key of every remote dimension**, and - for a term that cannot descend - **the
  distinct key that term needs**; projecting one column per term that CAN descend; carrying every
  filter whose column lives in that source. One leg per source and not one per term, and *Three leg
  shapes* below is why fusing them is free.
- **One lookup leg per remote dimension model.** The join key and the needed columns, distinct, with
  any filter that belongs there.
- **The combine, above the port.** Join each lookup onto the fact leg - INNER where that dimension
  carries a filter, LEFT where it does not, and *A second finding* below is why that distinction is not
  cosmetic - re-aggregate the descended columns, count distinct over the key columns that were carried
  instead, then apply a ratio's division and its zero handling, then project into the labels
  `QueryPlan::result_labels` already fixes.

Four dimensions and one hop mean **at most five legs** - one fact leg plus one lookup per remote
dimension model - and that bound is a consequence of checks that already exist rather than a new
budget. **The leg COUNT is the easy bound and it is not the one that matters;** the leg SIZE bound is
below, with the number it has and the number it does not.

**What the first slice builds is the low end of that bound: exactly two legs.** Every remote dimension
the splitter reaches must join through **one** relationship to **one** remote model, so the lookup leg
is one - a fact leg plus a single lookup leg, linked on one column. The bound of two is therefore a
number somebody chose, and the reason is written where the choice is made: `sutura_semantic::plan`
refuses two remote dimensions joined through two relationships on one source as
`FederationLinkAmbiguous`, because the two legs link on a single column. The path from two to five is
the path that lets the lookup leg carry a second link - one lookup per remote dimension model on its
own data system - which is the shape the count above describes. Adding that is a change to the
`FederatedPlan` shape (the combiner's single link column) and to the splitter's relationship check,
not a change to the leg vocabulary. *The thirteenth amendment changes the leg vocabulary once, for
a different reason: a `Lookup` leg may join.*

### Three leg shapes, and what each costs

**This is the decision this record was missing, and it is why the plan could not be executed.** Naming
*an aggregate leg* and *a lookup leg* was sufficient while a non-decomposable measure was refused. It
is not sufficient now: pulling `CountDistinct` up means the fact leg has to transport the distinct
**keys** rather than a count, and neither an aggregate leg nor a dimension lookup represents that. So
the shapes are enumerated here against the types that exist, and each is priced. **The plan executes;
this record decides.**

**Read the existing type first, because it cannot express any of the three.** `QueryPlan` at
`crates/sutura-domain/src/plan.rs:411-424` holds twelve fields and four of them decide this section:
`bucket: PlanBucket` and `measure: PlanMeasure` are required and not `Option`; `measure_label` is one
label; and `max_rows` is set to `MAX_ROWS` by the constructor, which takes no parameter for it.
`generate` at `crates/sutura-sql/src/generate.rs:513` projects the keys, then one bucket expression,
then **exactly one** measure expression; groups by the keys and the bucket; and always emits
`LIMIT plan.row_limit()`.

| Shape                     | What it is                                                                                             | Can today's `QueryPlan` say it?                                                                                                                                                                                                                                                                                                  |
| ------------------------- | ------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Aggregate fact leg**    | grouped by the bucket, the local keys and every remote join key, projecting one column per PUSHED term | **No.** A ratio must not be divided per leg and a decomposed `Avg` is a sum beside a count, so a leg projects a LIST of terms. `measure` is one `PlanMeasure` and `measure_label` is one label. `measure_expression` renders `Ratio` as a division with a `NULLIF`, which is exactly the thing 0009's Decision 2 forbids per leg |
| **Distinct-key fact leg** | the same grouping plus the distinct key itself, with **no aggregate over that column**                 | **No.** There is no `PlanMeasure` that means "nothing", and adding one would put an absent case on the closed measure vocabulary - the shape AGENTS.md's row about `Option<String>` on `Measure` exists to keep out                                                                                                              |
| **Dimension lookup leg**  | the join key and the needed columns, distinct, off the dimension table                                 | **No.** A dimension table has no time column and no measure, and `bucket` and `measure` are both required                                                                                                                                                                                                                        |

And one row that is not a shape but fails the same way for all three: **no leg carries an answer-shaped
row cap.** 0009's Decision 3 retires it, and `QueryPlan::new` has no parameter that could omit it.

**So the decision, in one sentence: `QueryPlan` is not touched, and a leg is a new domain type with two
variants.**

#### The type

`LegPlan`, in `sutura_domain::plan`, and the reason it is an enum rather than a struct with four
`Option`s is the habit this repository states as *prefer unrepresentable to checked*: there are exactly
two legal shapes and the illegal combinations - a measure with no bucket, a range on a table with no
time column - should not be constructible at all.

| Variant  | Fields                                                                                                                | Reads                      |
| -------- | --------------------------------------------------------------------------------------------------------------------- | -------------------------- |
| `Fact`   | `source`, `metric`, `table`, `joins` (same-source hops only), `bucket`, `keys`, `terms`, `filters`, `params`, `range` | the metric's own model     |
| `Lookup` | `source`, `table`, `keys`, `filters`, `params` - no bucket, no terms, no range                                        | one remote dimension model |

**Two variants and not three, and the factoring is the decision rather than a preference.** There are
three SHAPES and two axes to split them along, and only one of the two splits is worth a variant:

- **Split by which model is read** and four fields move together: a dimension model has no time
  column, so no bucket and no range; it is not the metric's own model, so no metric name; and a
  one-hop dimension join does not start from it, so no joins. Four absences that always co-occur are
  what a variant is for.
- **Split by whether an aggregate is applied** and exactly one field moves: `terms` is empty or it is
  not. A variant for that would duplicate the other nine fields to express one bit, and both halves
  would render identically - project the key list, group by the key list.

So the aggregate and distinct-key shapes are one variant differing in one field, and the lookup shape
is the other. **The alternative collapse was considered and rejected:** putting the two DISTINCT shapes
together as one variant and the aggregate on its own needs `Option<PlanBucket>` and
`Option<TimeRange>` on the shared variant, which makes *a dimension leg with a time range* and *a fact
leg with no bucket* both constructible - the checked shape, where this one is the unrepresentable one.

Three things about `Fact` carry the whole decision:

- **`keys` holds three kinds of column and the type does not distinguish them:** the answer's local
  dimension keys, every remote dimension's join key, and every distinct key a non-descending term
  needs. It does not distinguish them because the RENDERING does not care - all three are grouped by
  and projected - and the combine reads which is which from the `FederatedPlan` beside the legs rather
  than from the leg. Bounded by arithmetic that already exists: `MAX_DIMENSIONS` is 4, so at most four
  dimension keys, plus one bucket, plus at most two distinct keys, because a `Measure` is one term or a
  ratio of two. **Seven grouping columns, worst case, derived rather than budgeted.**
- **`terms` is a `Vec<LegTerm>` and it may be EMPTY, and the empty case is the whole of the
  distinct-key leg.** A `Fact` leg with no terms groups by its key list and projects it, which is
  a distinct set of keys - so the third shape in the table above needs no third variant, only an empty
  vector. At most four entries, because a `Measure` is one term or a ratio of two and `Avg` expands one
  term into two.
- **`LegTerm` holds a `PlanTerm` and a label, and NOT a `PlanMeasure`. That is the mechanism, and it is
  a type rather than a convention.** `PlanMeasure` has exactly two variants and the only one that
  carries two terms is the one that DIVIDES them: `measure_expression` at
  `crates/sutura-sql/src/generate.rs:345` emits `CAST(numerator AS DOUBLE) / NULLIF(denominator, 0)`
  for a `Ratio`. So **a decomposed `Avg` travelling as a sum and a count, and a ratio travelling as an
  undivided numerator and denominator, are not expressible by `PlanMeasure` at all** - which makes
  Decision 2 a domain change rather than a generator one, and is the single sharpest reason a leg
  needs its own type. With `LegTerm` there is no `Ratio` shape a leg can carry, so `ZeroDenominator`
  cannot reach a leg's statement and a division per leg is not something a reviewer has to notice.
  `PlanTerm` is reused unchanged, and that is free because `plan.rs:267-277` already mirrors `Term`
  at the plan level for exactly this reason - *"so an adapter that renders one half of a ratio and
  one that renders a whole measure reach for the same function"*.

**One fact leg per source, fused across terms, and the fusion is what keeps the leg count at five.** A
ratio of a `Sum` and a `CountDistinct` could be two fact legs against the same table - one grouped
coarsely with the sum, one grouped finely with the key - and it is one leg instead, grouped at the
finest grouping any term needs, because `Sum`, `Count`, `Min`, `Max` and `CountIf` all survive being
computed at a finer grouping and added back up. That is the same property Decision 2 turns on, applied
one level down. It costs the sum's column extra rows and saves a second scan of the same table, and
which of those is cheaper depends on the data. **The shape would permit either and this record fixes
one**, so that the leg count is a property of the shape rather than of an optimiser's mood - and so
that a reviewer counting legs in a log has a number to compare against.

#### What each shape does to `sutura-sql`

**One new entry point, and "nothing new" is wrong.** `generate_leg(&LegPlan, Dialect) ->
Result<GeneratedQuery, GenerateError>` beside `generate`, sharing `column`, `aliased`, `aggregate`,
`term_expression` and `predicate`, and differing from `generate` in exactly four ways: it projects a
list of term columns rather than one measure expression; it omits the bucket for a `Lookup`; it emits
**no `LIMIT`**; and it never calls `measure_expression`, because there is no `PlanMeasure` in a
`LegPlan` to hand it. One golden family, statement and parameters, per leg per dialect.

**No existing golden moves, and that is checkable rather than asserted.** `QueryPlan` is untouched, so
the 63 statement snapshots, the 63 parameter snapshots and the 21 `plan@markdown` snapshots are all
renderings of a type this change does not edit. AGENTS.md's counted claim about 63 goldens reading
`LIMIT 10001` therefore stands as written, and `check-guidance`'s counter - the `Counted` row named
"SQL goldens carrying the row cap" at `xtask/src/guidance/claims/counts.rs:137`, which holds the
literal `LIMIT 10001` at `:144` - does not need to move either. **The limit of that claim:** it
holds because the new legs are new snapshots, so the first person to add a leg golden must not put
a `LIMIT` in it, and nothing mechanical stops them. The generator emitting none is what makes it
hard to get wrong.

**A limit on this citation itself, per `github.com/telekom/sutura#771`.** No gate reads a line
number, so a later refactor that moves this counter again would falsify this pointer exactly as
silently as it falsified the one it replaces - `just hygiene` runs the check the line points at,
but not whether the line still points at it; grep for the row's NAME, `"SQL goldens carrying the
row cap"`, rather than trusting either line number.

**And a correction this record owes, because it claimed a mechanism it does not have.** An earlier
version of the ordered plan said the lookup-leg plan type would be *"the first step that moves the
definition digest, because a new domain type changes a serialized form"*. **That is false.**
`DefinitionDigest::of` at `crates/sutura-domain/src/definitions.rs:91` takes the `Definitions`, the
`Knowledge` and a `ContributionManifest`, and nothing else. `QueryPlan` is not under the digest,
`LegPlan` will not be either, and no
plan-shape change moves a digest. What a new plan type moves is its own new snapshots, and what moves a
digest is a catalog edit - including moving a model to a second source, which is the fact that actually
matters here and is stated correctly in *What does not change* below.

#### What each shape does to the port

**`Warehouse::execute` does NOT keep its signature, and an earlier version of this record said it
would.** That claim was true only while a leg was a `QueryPlan`, and the section above is why it is
not. Corrected in the direction that costs us:

> `execute` takes an `Executable` - a two-variant enum over a whole `QueryPlan` and a `LegPlan` - so
> every adapter's top-level match is exhaustive and a third leg shape cannot be added without every
> adapter stating what it does with it.

The alternative considered and rejected was a second port method for legs. It is a smaller diff and it
is worse in the way that matters: a second method invites a default, a default that returns an error
lets an adapter be silently non-federating, and "adding a data system is a registration" then stops
being true in the one direction nobody would notice. An exhaustive match is the mechanism this
repository reaches for elsewhere - *a new shape is a domain variant plus a plan variant plus a
generator arm plus a golden* - and this is the same case.

What that costs, named rather than implied: **the signature of the one method every adapter and every
fake implements changes**, across `sutura-exec-datafusion`, `sutura-exec-duckdb`,
`crates/sutura-app/tests/support/oracle.rs` and `crates/sutura-http/src/testing.rs`, and `dry_run`
changes with it. It is a wide mechanical diff and it lands in the same commit as the type, which is
what keeps it a diff rather than a drift. And it is the same signature 0008's credential and 0009's
deadline arrive on, which is an argument for one method rather than two.

**What does NOT change, and it is the property that was worth protecting all along: the port still
carries a WHOLE plan and returns a WHOLE result. It never carries a fragment.** A fragment protocol is
what gives up the guarantee that push-down is complete, and no shape here needs one. The number of
plan shapes the port carries went from one to two; the protocol did not move.

**A second driven port was designed here and is now BUILT, exactly as designed.** The design: the
combine needs DataFusion, `sutura-app` may not name a framework, so the domain declares a port beside
`Warehouse` and `SemanticCatalog` and a crate above it implements the combine over DataFusion, with
`LocalService` generic in both. That is `sutura_domain::plan::FederationCombiner`,
`sutura_exec_datafusion::DataFusionCombiner`, and `LocalService<W, S, B, C>` - see *Fifth amendment,
2026-09-22*.

**What landed FIRST, and for a while, was a pure domain function** -
`sutura_domain::plan::FederatedPlan::combine`, taking the legs' `RowSet`s and the `FederatedPlan` and
returning the answer's `RowSet`, close to the signature this port now carries. The paragraph that
recorded it argued that a function needing no framework needs no port, and that the refusals a fake
combiner would have been for - the working-set ceiling, the answer's row cap - are provokable
without a data system because the function is in the domain. **Both halves were true and the
conclusion still went the wrong way**, which is the part worth keeping: the ceiling that a pure
function can bound is the one it counts ITSELF, and a combine that walks rows one cell at a time is
the hand row handling the owner instruction forbids. The port's ceiling is an operator reservation
in a real engine, and it is provokable without a data system too - `sutura-exec-datafusion`'s own
suite provokes it with a one-byte pool.

**One sentence of this paragraph was always load-bearing and is now literally true:**
`sutura-exec-datafusion` keeps its `Warehouse` impl for local files, because the engine is also a data
source, and the combiner is a separate implementor of a separate port - in the same crate, sharing no
state with it. That is what makes the engine's leg capability an ordinary question about a data source
rather than a contradiction of *the engine belongs above the port*. An adapter never calls another
adapter, and that is unchanged: the combine is driven by `sutura-app`, above every adapter, through a
port `sutura-app` is generic in - so the application still names no engine, which
`xtask check-boundaries`'s application rule holds.

#### Where the `RowSet`-to-Arrow boundary lives

**Every leg crosses it, so the record has to say where it is rather than leaving it to whoever writes
the combine.** The decision was: **the port's currency stays `RowSet` for the first federated
milestone, and the conversion to Arrow lives in exactly one function inside the combiner crate.**

**That decision is superseded in place by
[ADR 0039](0039-arrow-and-datafusion-override-the-hand-written-combiner.md) step 2: the port's
currency becomes Arrow record batches and the domain names the Arrow array types.** So there is no
boundary left for this section to place - the conversion moves to the presentation edge, and an
adapter whose driver already speaks Arrow stops converting at all. Two of the three walls this
section put up have been re-measured and only one still stands, which is why the paragraphs below are
kept rather than deleted: they are the reason the port change is safe to make now and were not when
this was written.

Why not move the port to Arrow first, which is the direction [Connectors: Arrow Flight, not a driver per data system](../architecture.md) records:
`arrow` is a framework the domain may not name, `sutura-arrow` does not exist, and the pinned `duckdb`
and `datafusion` disagree on the Arrow major - `arrow 58.4.0` under the driver and `59.2.0` under the
engine, both in `Cargo.lock` today - so an Arrow-typed boundary between them is either IPC bytes,
which copies every buffer, or the C data interface, which `forbid(unsafe_code)` at every crate root
puts out of reach.
ADR 0006 built both of those walls.

**This has since been attempted, and the split is a TIMING constraint with an expiry, not an
architectural one.** `duckdb` is the only consumer holding `arrow` back at 58; the rest of the
`datafusion` family already sits on `59.2.0`. Upstream merged "Update Arrow to 59" into `duckdb-rs` on
2026-09-02 - still **unreleased** as of 2026-09-21, when `index.crates.io` was read: the newest
release, `1.10505.0`, is the pin and declares `arrow ^58`. So this closes on `duckdb-rs`'s own
schedule and needs no decision here.

**What that expiry does and does not gate, corrected against the measurement.** It does NOT gate the
port: `devco/arrow-majors-allow`'s own test is *whether any first-party crate names the type*, and
`sutura-exec-duckdb` converts through the domain's row vocabulary and names none - so an Arrow-typed
port leaves the 58 major a duplicate rather than making it a type boundary. What it gates is one
adapter being Arrow-NATIVE: until that release, `sutura-exec-duckdb` is the one adapter that must
keep building rows by hand. And the first wall in the paragraph above - *`arrow` is a framework the
domain may not name* - is the one ADR 0039 removes by decision, on the argument that Arrow is a data
format rather than a runtime, a client or an engine.

**What that costs, and it is a real number rather than a shrug.** The engine's own leg pays Arrow into
`RowSet` in `sutura-exec-datafusion`'s `collect.rs` and then `RowSet` back into Arrow in the combiner -
two conversions for data that never left the process. Every SQL leg pays one. **One function, named,
in one crate, is what makes that measurable and what makes it a single place to delete** when the Arrow
record lands.

**And that one function is where a leg's bytes get counted, which is the second decision this section
owes.** 0009's Decision 3 says the working-set bound is the engine's memory pool and that the pool
counts what its operators reserve - not a row set a driver handed back, and not a leg's buffers before
conversion. So a leg held as a finished `RowSet` is **invisible to the bound that is supposed to
protect the process from it**, and a bound that bites only when the combine reserves bites after the
rows are already in memory. The decision:

> **The byte budget is applied AS rows are converted, inside that one function, rather than to a
> finished `RowSet`.** A leg is refused while it is arriving, which is the only place a bound can
> refuse before the memory has already been spent.

That is what makes *one function, in one crate* load-bearing rather than tidy: it is the single place
that sees every leg's rows before anything holds all of them, so it is the only place the bound can be
enforced at all. **The limit, stated with it:** this bounds the CONVERSION and the pool bounds the
COMBINE, which are two bounds over two quantities, and neither covers what a driver buffered inside
itself before handing rows back. `feat/query-bounds` owes a measurement of the third.

#### The leg SIZE bound, which is the one that matters

The count bound is five. **The size bound has one number and it is not per leg, and saying so is
better than implying there is one.**

| Leg                             | Rows it returns                                                           | Bounded by                                                                                                                                                                                                                                                                                 |
| ------------------------------- | ------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `Fact`, with terms only         | the distinct (bucket x local keys x remote join keys) tuples in the range | the **remote join key's** cardinality, which is the cardinality driver: `revenue by region` over 50,000 customers and 12 months is up to 600,000 rows of a key, a month and a sum                                                                                                          |
| `Fact`, carrying a distinct key | the above, times the distinct key                                         | the FACT table's own grain. `active subscriptions by region` carries (month, customer key, subscription key) - one row per subscription per month in the range. Over five million subscription-months that is five million rows of three narrow columns, roughly 120 MB before any framing |
| `Lookup`                        | the distinct keys and columns surviving its own filters                   | the dimension table's cardinality                                                                                                                                                                                                                                                          |

**There is no per-leg number, deliberately, and 0009's Decision 3 is why:** a count of rows per leg
protects nothing that is scarce, because it cannot tell 50,000 rows of two integers from 50,000 rows of
wide text. The number that exists is the **per-query working set**, provisionally 1 GB, and it is
provisional in the strict sense - nobody measured it, `feat/query-bounds` does, and it is written down
so it cannot harden into a decision by having appeared in a record.

Two consequences of that bound being per QUERY rather than per leg, and both are decisions rather than
notes. **A question with a distinct-key leg and four lookups shares one budget**, so the legs compete
rather than each having room. And **the distinct-key leg is the shape that reaches the ceiling first**,
by roughly the ratio of the fact grain to the answer's grain - which is the price of the pull-up,
stated as a quantity rather than as "we pay the processing cost".

### The finding that decides the cost: two of six aggregates do not descend

Grouping the fact leg by a remote join key is a strictly finer grouping than the answer, so the
combine has to aggregate again. Whether that is correct depends entirely on the aggregate.
`Aggregate` is the six-variant closed enum at `crates/sutura-domain/src/model.rs:350-357`, and the
third column is what each one costs a leg:

| `Aggregate`                     | How it travels                                                                                                                                                                                                                        | What the leg carries                              |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------- |
| `Sum`                           | descends as written, `SUM` above                                                                                                                                                                                                      | one term column                                   |
| `Count`                         | descends as written, `SUM` above - note the function is not the same one                                                                                                                                                              | one term column                                   |
| `Min`                           | descends as written, `MIN` above                                                                                                                                                                                                      | one term column                                   |
| `Max`                           | descends as written, `MAX` above                                                                                                                                                                                                      | one term column                                   |
| `Avg`                           | **descends decomposed:** a `SUM` and a `COUNT` per leg, divided once above. `AVG` of `AVG`s is wrong                                                                                                                                  | **two** term columns                              |
| `CountDistinct`                 | **does not descend at all.** Two join keys can share a subscription, so adding two exact distinct counts over-counts, and no re-aggregating function repairs it. The exact answer is the distinct KEYS in the leg and the count above | **zero** term columns and **one** grouping column |
| `CountIf`, the other `PlanTerm` | descends as written, `SUM` above                                                                                                                                                                                                      | one term column                                   |

**That third column is why `Aggregate::combine_with() -> Option<Aggregate>` is the wrong signature, and
an earlier version of this record's ordered plan named it.** `Option<Aggregate>` has two outcomes and
there are three: descends as itself, descends as two columns, does not descend and travels as a
grouping key. So the exhaustive `const fn` returns a three-variant enum naming those three, and the
compile error a new aggregate produces is *you have not said which of the three you are* rather than
*you have not said whether you can*. That is the whole content of `feat/federation-decomposability`.

Counted over `examples/single-player/catalog/metrics/`, which is both the quickstart and the test
corpus:

| Descends whole                                             | Must be pulled up                                             |
| ---------------------------------------------------------- | ------------------------------------------------------------- |
| `recurring_revenue` (sum)                                  | `active_subscriptions` (count_distinct)                       |
| `voice_minutes` (sum)                                      | `subscription_base` (count_distinct)                          |
| `subscriptions_churned` (count_if)                         | `mean_subscription_mrr` (avg - decomposed, so the cheap kind) |
| `subscription_months_billed` (count)                       | `churn_rate` (ratio, denominator count_distinct)              |
| `revenue_per_churned_subscription` (ratio: sum / count_if) | `data_per_subscription` (ratio, denominator count_distinct)   |
|                                                            | `revenue_per_customer` (ratio, denominator count_distinct)    |

**Six of eleven, and five of the six turn on `count_distinct` alone** - which is, after `sum`, the
most-used aggregate in the corpus. Three of those six declare `region` and `segment`, which are exactly
the dimensions a federated deployment would move to a second system. So the headline demonstration -
*revenue by region, across two systems* - works, and **so does *active subscriptions by region, across
two systems*, at the cost of a leg carrying one row per subscription per month rather than one row per
customer per month.** That is the pull-up, and the corpus is the demonstration of its price rather than
of a refusal.

Worth stating precisely, because the two are easy to run together: `mean_subscription_mrr` and the five
`count_distinct` metrics are both "does not descend" and they are not the same cost. `Avg` decomposed
returns exactly as many rows as a `Sum` would, in two columns instead of one. `CountDistinct` gives as
many rows as the fact grain. **The expensive half of the pull-up is one aggregate, and it is the one
five of the six metrics use.**

A `Ratio` adds a second trap in the same place. `ZeroDenominator::Null` renders as `NULLIF(d, 0)`.
Applied inside a leg, a subgroup whose denominator is zero becomes null, `SUM` skips nulls, and that
subgroup's numerator is silently dropped from the answer instead of nulling it. **The division and
the zero handling belong in the combine, on the re-aggregated totals, and only there** - and `fails`
must fail on the final denominator, not on a leg's.

### A second finding, and this one is a wrong number rather than a refusal

*Left-join each lookup onto the fact leg*, with *any filter that belongs there* pushed into the
lookup leg, is **incorrect together**. Either half alone is fine. The pair silently drops a filter.

Walk it. A question filters on a remote dimension - `region = 'south'` - and that column lives in the
lookup source, so the filter goes to the lookup leg, which returns only southern customer keys. The
fact leg is grouped by customer key and carries no such filter, because the column is not in its
source. Left-join the lookup onto the aggregate and **every non-southern key survives**, matched to
nothing, its dimension column null. Re-aggregate and those rows land in a null `region` bucket - or,
worse, get projected into the answer's `region` column as a null label beside the real ones. The
filter the caller asked for did not reduce the answer; it added a bucket.

**What single-source rendering does, which is the specification.** The rendered statement is
`FROM fct LEFT JOIN dim ON ... WHERE dim.region = ?`. A `WHERE` on the null-producing side of a left
join is applied **after** the join and eliminates exactly those unmatched rows, so the statement's real
semantics are an inner join. That is not a quirk to work around; it is the answer the federated path
has to reproduce, because *rows identical, any source* is the conformance property.

So the rule, and it is derived rather than chosen:

> **A remote dimension whose column carries a filter is joined as an INNER join. A remote dimension
> with no filter on it is joined as a LEFT join.** The join kind is a function of where the filters
> went, computed by the splitter, and never a default that a leg's contents can contradict.

The left case has to stay left, for the same reason: a fact row whose join key is missing from the
dimension table survives single-source rendering with a null dimension, and an inner join everywhere
would silently drop it. Both kinds are needed and each is wrong in the other's place.

**Two consequences worth writing down.** The fact leg does work that the inner join then throws
away - it groups keys that no surviving lookup row matches - and that is acceptable rather than
regrettable: pushing the dimension filter into the fact leg is not available, since the column is not
in that source. And this is the case the conformance packs must contain by name: **a filter on a remote
dimension, plus an orphan key in the fact table**, asserted against the single-source rows. Neither
half alone catches it - an unfiltered question passes with either join kind, and a filtered question
with no orphans passes with an inner join everywhere.

### What it does to the rest of the tree

*Three leg shapes* above priced the plan type, the generator entry point, the port and the Arrow
boundary. What is left is everything else the shape touches, and the first bullet is the one that keeps
the invariant table intact.

- **A leg is a whole mono-source plan, not a fragment**, and *a plan cannot silently span two sources*
  is therefore not relaxed, re-worded or re-keyed. It applies to `QueryPlan` unchanged and to each
  `LegPlan` variant by construction, since neither carries more than one `SourceName`. What the combine
  adds is a new thing to refuse rather than an old thing to weaken.
- **`GeneratedQuery` stays one statement, one source, one parameter list.** Both generator entry points
  return one, so the no-value-as-text row keeps its mechanism per leg with nothing added to it.
- **`sutura-semantic` returns two shapes.** `compile` produces a `QueryPlan` for a mono-source question
  and a `FederatedPlan` - the legs, plus which key is which, plus the join kinds, plus the metric's own
  `PlanMeasure` for the combine to apply above - for a question that spans sources. **`PlanMeasure`
  stops being a thing a leg renders and becomes a thing the combine reads**, which is how a ratio's
  `ZeroDenominator` survives the split without being duplicated: the metric's measure travels whole and
  is applied once, on the re-aggregated totals.
- **The splitter is analysis over the join graph, not a `BTreeMap` keyed by `SourceName`.** Two lookup
  models on one remote source with no declared relationship between them would fuse into a cross
  product, so the rule is *same source AND connected by a declared relationship in this plan*. 0009
  states it and this record is where the shape it constrains lives; the test that pins it is named for
  the relationship rather than for the source.
- **The answer's row cap moves location and not value.** `MAX_ROWS + 1` is applied by the combine on
  the combined result, and `answer` still refuses `ResultTooLarge` above it. A leg carries no cap and
  the answer carries the same one it always did.
- **The join key's type is constrained.** `Value` has four variants and one is `Real`. Joining on a
  float is a wrong answer waiting for a rounding difference, so a cross-source join key is `Integer`
  or `Text`, refused otherwise.
- **`differential.rs` changes shape**, and its own module doc says so: when the engine moves above the
  port, DataFusion stops being a peer of a data source. That test is the cheap net for a statement
  that is valid SQL with different semantics, and it needs a replacement in the new arrangement rather
  than a deletion.
- **A leg's failure is not the question's failure.** Five legs mean five ways to be slow and five ways
  to be unavailable, and a partial result that must never become an answer. A failing leg has to refuse
  the whole question, and saying *which* leg failed is a diagnostic the refusal enum does not carry
  today.
- **The startup refusal's replacement is a per-source posture, not a count.** A federated deployment
  holds several sources, each declaring how it establishes the identity a query runs as, so what
  refuses at boot is a source whose declared posture the deployment cannot deliver rather than a
  catalog that named more than one source. That is ADR 0008's and ADR 0011's mechanism and this record
  only says which assumption it displaces - assumptions 1 and 2 in the table below.

## The attach route, declined

The direct answer, because it is the question this record was asked to settle.

**Build track 2 directly, with two DuckDB files as its first instance.** Two files as two
`SourceName`s, two `DuckDbWarehouse`s, two legs rendered in the already-golden `duckdb` dialect, one
combine. That is the smallest possible instance of the real machinery: **no new dependency, no new
dialect, no network, no credential, no licence review** - and every track-2 mechanism gets built and
tested against it, from the decomposability match to `LegPlan`'s two variants to the keyed warehouse
set to the working-set ceiling.

Being precise so this is not over-claimed: by ADR 0006's own definition two files under one process
and one set of file permissions are **one** data system storing its tables in two places. Declaring
them two sources is a *test-bed* choice that exercises the plumbing. It does not deliver the identity
property and must never be described as doing so.

What attaching would buy instead: the same user-facing capability, delivered below the port, buffering
less. **65 MiB against 123 MiB for the per-source shape on five million rows** - a factor of two on
peak resident set, which is not decisive at these sizes.

**And a correction, because this record used to quote a ratio ADR 0006's table cannot support.** The
sentence here said *a tenth of the runtime cost*. That came from 0.01s against 0.10s in the same table,
and those two cells are not comparable: the attach leg is DuckDB's own release C++ inside the library
and the per-source leg is first-party Rust built without optimisation. **Withdrawn rather than
qualified.** ADR 0006 now says so at the table, the three Rust legs remain comparable to each other
where the useful finding lives - a rendered pushdown and the federation layer are within noise, and
pulling whole tables is six times the memory - and **no time ratio involving the attach row is quoted
anywhere, here included.** Rerunning the three in release is the cheap way to make that column mean
something and nobody has.

What it does not buy: any of the machinery above. And the hazard, which is the argument: the cheapest
next step from *attach two files* is *attach a Postgres* - one extension, no new Rust, the same code
path - and that step is the composing adapter with a synthetic source name that ADR 0006 refused in
advance. Under it a catalog declares one source, the plan names one source, the plan-stage set has one
member and passes, and *a plan cannot silently span two sources* reads green over a two-identity
question. **Attaching two files is fine. Attaching a Postgres is the refused shape, and the distance
between them is one line of configuration.**

There is no longer a condition that reverses this. Attaching was held open against one case - several
DuckDB files as a committed near-term deliverable - and that case is now declined explicitly: every
source uses the semantic compiler and standard access, DuckDB no differently from the rest. The
attach affordance and its one-view-per-model registration are therefore work nobody should start.
ADR 0006 records the same decline from the other side, including why it is not a good test fixture
either: two connections need no new adapter code, while attaching needs `attach_database`, a view
registration and a collision refusal - production code for a shape nothing ships.

Three things survive the attach milestone either way, and they are the expensive ones, needed
identically by track 2 because every network adapter is a connection-holding warehouse with the same
two problems: **which artifact ships a native driver** (undecided in ADR 0006, with the missing musl
`libduckdb` as the blocker); **how a serving surface holds a connection** (`duckdb::Connection` is
`Send` and not `Sync` while the service needs `Send + Sync + 'static`); and **the multi-source fixture
plus the two startup-refusal tests.**

## Which of the six single-source assumptions each track forces, in what order

The survey found six, in the order a question meets them: the startup refusal in both composition
roots; the compile-time `ENGINE_SOURCE` constant; `LocalService<W>` holding one warehouse; the
plan-stage `PlanSpansTwoSources`; the plan's one `source` field beside joins that carry only a table
name; and `answer` refusing when the plan's source is not the warehouse's.

**The fourth column names the branch that moves each one, and no longer a step number.** An earlier
version of this table indexed into an ordered list further down this page, which made this record a
second owner of a step number while the implementation plan, since deleted, was the first

- the exact shape the *one owner per artefact* rule exists to prevent. The plan owns the numbering;
  this record names branches.

| # | Assumption                       | Track 1                                                                             | Attach    | Track 2                                                                                                                                                                         |
| - | -------------------------------- | ----------------------------------------------------------------------------------- | --------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1 | startup refusal, >1 source       | untouched                                                                           | untouched | **retired in `feat/source-registry`**, where more than one source becomes configurable and each declares its posture. The test is owed first, in `test/startup-source-refusals` |
| 2 | `ENGINE_SOURCE` constant         | **its wrong-name branch is what a second dialect meets**; the constant itself stays | untouched | **retired in `feat/source-registry`**, with the same test owed first                                                                                                            |
| 3 | one warehouse per service        | untouched                                                                           | untouched | **replaced by a keyed set, in `feat/source-registry`**                                                                                                                          |
| 4 | plan-stage `PlanSpansTwoSources` | untouched                                                                           | untouched | **re-keyed to identity, and it is the LAST thing to move** - after `feat/credential-port`, because a principal type has to exist for it to key on                               |
| 5 | plan has one `source`            | untouched                                                                           | untouched | **stays. Permanently**                                                                                                                                                          |
| 6 | `answer`'s source comparison     | untouched                                                                           | untouched | **becomes per-leg, in `feat/two-source-execution`**                                                                                                                             |

The attach column is why that route is tactical: moving zero assumptions is what makes it cheap and
what makes its networked continuation the refused shape. The checks an honest federation has to relax
are the checks attaching leaves reading green.

Assumption 5 never moves, and that is deliberate - **but for one reason rather than the two this record
used to give.** Making a two-source `QueryPlan` representable would change a domain type whose
serialized form is pinned by 21 `plan@markdown` snapshots, and keeping every leg mono-source is what
keeps that type and the 126 statement and parameter goldens still.

**The second reason was false and is withdrawn:** this paragraph also said such a change would move the
definition digest. It would not. `DefinitionDigest::of` at
`crates/sutura-domain/src/definitions.rs:91` hashes the `Definitions` and the `Knowledge`, and
`QueryPlan` is in neither. The plan and the digest are pinned by different snapshots on purpose, and
saying otherwise made a plan-shape change sound like a provenance change - which spends exactly the
trust this record needs for the shape decisions above. What is true about the digest and federation is
one sentence, and it is about the catalog rather than the compiler: **the digest covers every model's
`source`, so moving a model to a second system already moves it.**

## The order, by branch

Dependent work, so it stacks: `stax` is in the dev shell and
`.agents/skills/git-ops/stacked-branches/SKILL.md` is the guidance. Each entry names the evidence it
owes, because work whose test passes against the base behaviour proves nothing.

**Named by branch and NOT numbered, deliberately.** An earlier version of this section numbered eight
steps while the implementation plan, since deleted, numbered its own branches differently,
and the table above indexed into this list - two owners for one artefact, and a third reader having to
reconcile them. The plan owns the numbering and the dependency graph. What is below is this record's
*ordering argument*: which work must precede which, and why, in the vocabulary the plan already uses.

- **`feat/federation-decomposability` - the decomposability decision, and no refusal in it.** An
  exhaustive `const fn` over `Aggregate` returning the three-outcome enum *The finding that decides the
  cost* derives: descends as itself, descends as two columns, does not descend and travels as a
  grouping key. **There is no `RefusalReason` variant here and there must not be one** - 0009's
  Decision 2 pulls a non-decomposable measure up rather than refusing it, and a variant no question
  can provoke is what that enum refuses to carry. First, because it is the change that answers wrongly
  if it comes last. Pure domain addition; evidence is the per-outcome test and the total matches that
  will not compile until every aggregate has stated which of the three it is.
- **`test/startup-source-refusals` - the two missing startup-refusal tests, plus the multi-source
  corpus in `examples/multi-player` they and everything after them are asserted against.** The tests
  cover the **more-than-one** branch, which is the untested one, and are owed *before* the arm they
  guard is dismantled: red against a build with that arm removed. The corpus exists here rather than
  later because every subsequent entry needs a real on-disk two-source catalog, and because in this
  entry it demonstrates the refusal that holds TODAY - which is what makes the later flip from refusal
  to answer a visible behaviour change in a diff rather than a new test appearing. *The home this
  entry names was later repurposed:* `examples/multi-player` is the served-deployment DataHub example
  (`docs/adr/0016`'s amendment, issue #202), so the two-source corpus it asserts against remains
  unbuilt and is a prerequisite this entry still owns.
  **Not the single-player corpus:** moving a model there was costed and flips 7 questions from planned
  to refused, deletes 21 SQL goldens, and moves a sentence a gate counts.
- **`feat/source-registry` - per-source configuration, a keyed set of warehouses, and the two startup
  refusals retired.** Assumptions 1, 2 and 3 together, because they are one change seen from three
  places: the single `catalog.data_dir` becomes per source, the source-to-adapter selection
  `docs/architecture.md:595-600` records as deliberately absent arrives, and `SourceName` stops being
  compared for equality and starts selecting. Each retirement lands with the test written in the entry
  before it. This is also where each source declares its identity posture, which is what replaces the
  count-based refusal rather than merely removing it.
- **`feat/query-bounds` - the working-set ceiling and the deadline, before there is a combine to
  overrun them.** It comes before the combine rather than inside it, because a bound built after the
  thing it bounds is a bound nobody has watched bite. Evidence is each bound provoking its own typed
  refusal, and the working-set one shown biting rather than described.
- **`feat/leg-plan-types` - the leg types, their rendering and their goldens, and nothing that executes
  them.** `LegPlan`, `FederatedPlan` and `generate_leg` with its golden family have evidence of their
  own that needs no executor: a statement rendered, snapshotted and parse-checked in its target dialect
  is exactly the evidence the mono-source corpus runs on. So this is its own branch, and the reason is
  the evidence rather than the digest - **the definition digest does NOT move here**, per the
  correction above. What may NOT happen is that the stack stops at this branch: a `LegPlan` nothing
  renders and a `generate_leg` nothing calls is the *Built And Not Wired* shape, and AGENTS.md has a
  section named after that mistake. The branch after it is not optional.

  **Corrected: the section moved out of `AGENTS.md`.** The register is now
  `.agents/skills/sutura/query-surface/SKILL.md`'s *Built and not wired*, cited by ADR 0016 at the
  new location. The shape this bullet warns against is unchanged.
- **`feat/two-source-execution` - the execution half, with two DuckDB files as its first instance.**
  The splitter in `sutura-semantic`, keyed on the relationship graph rather than on `SourceName`; the
  `Executable` enum on the port and the mechanical diff at every implementor and fake; the combiner
  port and its DataFusion implementor above the `Warehouse` port; assumption 6 becoming per-leg. Where
  the `RowSet`-to-Arrow conversion gets its one function and its byte budget, and where
  `differential.rs` gets its new shape. Evidence: rows equal to the single-source corpus, each leg's
  statement snapshotted, the filtered-remote-dimension-over-an-orphan-key case correct, and an exact
  `CountDistinct` across sources correct - **not "correct or refused"**, because Decision 2 chose the
  keys.
- **`feat/credential-port`, and only then the plan-stage refusal.** Assumption 4, re-keyed from *a plan
  spanning two sources* to *a plan spanning two identities*, which is the property that was always
  meant. It cannot be written before a principal type exists, and moving it first is the diff that
  produces a wrong number. **The plan's table has no row for this re-key** and needs one.

Track 1 - `feat/postgres-adapter` and, after it, BigQuery and Oracle - runs beside all of this and
blocks none of it: a dialect feature, a corrected bucket function, a row-limit clause, a golden family,
and a transport decision. Where it sits in the plan's dependency graph is the plan's decision, and this
record's only constraint on it is that nothing in track 2 waits for it.

## Identity

Not designed here, deliberately: the credential port is another record's subject and duplicating it
would give two shapes to reconcile. What this record owes it is one sentence and one commitment.

**The per-source-adapter shape is what keeps per-subject execution reachable**, and it is the only one
of the shapes considered that does. An adapter per source holds a credential per source today and can
hold a credential per request when the port carries one. One connection with several attachments
cannot hold two credentials at all, which is the foreclosure ADR 0006 recorded. A federation layer
whose executing method receives a string, a schema and physical filters and no session cannot either.

And the honest statement of where this stands, written the way the `SourceUnavailable` doc comment is
written: **no security property currently held is at stake, because none is held.** There is no
per-caller identity, `describes_identity()` is a `const fn` returning `false` printed on every boot,
and the bearer token authenticates the deployment. What changes with this milestone is that the gap
acquires a victim: against three systems with grants, reading under a service identity is exactly the silent downgrade the multi-player deployment shape
exists against (`examples/multi-player/README.md`). **This
is the milestone that cannot honestly ship without the credential port**, and single-player DuckDB
federation is not.

One disclosure this record found rather than inherited, and it is why a semi-join is declined below:
pushing one source's key values into another source's statement puts source B's data into source A's
query log and plan cache. Every value is still a bind parameter, so no invariant is broken, and a
governance boundary is crossed that nothing in this system models.

## What does not change

| Guarantee                                                            | Still held by                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| -------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| No SQL, table, predicate or row-id on the tool surface               | Unchanged, and there is nothing to widen: a federated question is the same question. Every source is derived from the pinned bundle, and `Query`'s five `deny_unknown_fields` fields carry no source                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| Refusal is a result, not an error                                    | Unchanged, and **narrower than this row used to claim.** It said a measure that cannot be combined refuses; 0009's Decision 2 pulls it up instead, so that is not a refusal and no variant may be added for it. What DOES refuse, each as a `RefusalReason` inside `ToolOutcome`: a cross-source join key that is a float, a query over the working-set ceiling, a query over the deadline, and a leg whose data system failed. **Ownership splits, and this row used to get it wrong:** the float join key is the SPLITTER's refusal and belongs to `feat/two-source-execution`; `feat/query-bounds` owes provoking tests for the working-set ceiling and the deadline, which is two rather than three, and its own section lists no join-key test because it should not |
| No value from a question reaches the statement as text               | Unchanged, per leg. It is the specific thing the declined unparser route could not offer                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| The executed SQL is owned by `sutura-sql`                            | Unchanged, and this is the point of the decision: every statement that runs anywhere is one this repository rendered and pinned                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| We never translate SQL, and the one thing we parse is parsed at load | Unchanged, and it is what Oracle costs: the per-dialect rewrites live behind `transpile`, which stays uncompiled                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| A definitional filter is always applied                              | Unchanged. `required_filters` compile into the leg that owns the fact table, marked `PredicateOrigin::Definition`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| A join cannot silently change a measure                              | Unchanged and **now load-bearing in a new way.** The `OneToMany` refusal is what stands between a cross-source join and a wrong sum, on a declaration nothing compares against the data - and across sources neither side can see the other's key distribution. The reconciliation test needs a fixture whose unmatched key sits on the far side                                                                                                                                                                                                                                                                                                                                                                                                                          |
| A catalog edit cannot change what executes                           | Unchanged. The digest covers every model's `source`, so moving a model to a second system already moves it                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| A plan cannot silently span two sources                              | Unchanged, per leg, and this is the row the attach continuation would have left true and meaningless                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| A result that hit the row cap is refused, not truncated              | Held for the ANSWER, unchanged in value and moved in location: the combine applies `MAX_ROWS + 1` to the combined result and `answer` still returns `ResultTooLarge` above it. **This row used to say the cap gains a second number, a per-leg cap, and that both are asserted. Withdrawn:** 0009's Decision 3 retires the per-leg row cap outright, because a row count cannot tell 50,000 narrow rows from 50,000 wide ones, and a leg is bounded in BYTES by the working-set ceiling instead. So there is one row cap and it is the answer's; the leg's bound is a different bound counting a different thing, and *The leg SIZE bound* above states what it does and does not reach                                                                                   |
| No result cache                                                      | Unchanged. The combine buffers legs for one question; nothing is keyed and nothing is reused, and reuse across questions is what would make it a cache - at which point it is keyed on subject first or not at all                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| No panic path reachable from input                                   | Unchanged, and the combine is where to watch it: an arithmetic re-aggregation is where the overflow lints earn their keep                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| The domain acquires no framework dependency                          | Unchanged. Nothing in this decision adds a dependency to the domain, and a dialect feature adds no dependency anywhere                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| Every query runs as the calling principal                            | **Still not held**, and now with a named consequence rather than a placeholder                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |

## Consequences

- **Track 1 is worth shipping on its own and blocks nothing in track 2, and that is a weaker claim
  than this bullet used to make.** It said track 1 should not wait for track 2, which reads as an
  ordering instruction - and the implementation plan, since deleted, put
  `feat/postgres-adapter` after the compose tier, for a reason this record agrees with: an adapter that
  lands before there is a real server to point it at is tested against a fake asserting our own code
  back to us. So the surviving claim is about **independence rather than precedence**: one BigQuery
  deployment and one Oracle deployment are single-source deployments, which is most of the value and
  none of the federation risk, and nothing in track 2 waits on either. Where track 1 sits in the
  dependency graph is the plan's decision.
- **The corpus is the demonstration of the pull-up and of its price, and no longer a counter-example.**
  This bullet used to say six of eleven metrics refuse a cross-source dimension. **They do not** -
  0009's Decision 2 pulls those six up instead. What survives is the count and what it now measures:
  six of eleven use `Avg` or `CountDistinct`, five of those `CountDistinct`, so five of eleven metrics
  demonstrate a fact leg carrying rows at the FACT grain rather than at the answer's. That is what the
  bound is for, and it is why *active subscriptions by region across two systems* is the corpus
  question worth watching rather than *revenue by region*.
- **`count_distinct` is the most expensive thing this shape does, and it is exact.** The exact fix is
  transporting the distinct keys and counting above - correct, reproducing the single-source rows
  exactly, and priced in *The leg SIZE bound* at one leg row per distinct key per bucket. An
  approximate count exists in every dialect and is **not** available here, and the reason is the tool
  surface rather than the arithmetic: an answer certified under a definition digest cannot be
  approximate without saying so on the wire, which is a tool surface change rather than an
  implementation.
- **Adding a dialect moves counted claims.** Oracle's row cap is not a `LIMIT`, so the sentence
  AGENTS.md holds with a counting gate becomes dialect-aware; and a golden family per dialect
  multiplies the snapshot count that gate reads.
- **The `PLAN_SPANS_TWO_SOURCES` prompt guide becomes wrong** when the plan-stage refusal is re-keyed
  to identity, and one AGENTS.md invariant row is deleted rather than demoted, per the rule at the head
  of that table. Two prose statements - in ADR 0003 and `docs/concepts.md` - say the one-source rule is
  currently enforced and move with it.
- **The port's signature change lands in one commit with the type, and every fake moves with it.**
  `Executable` on `execute` and `dry_run` touches `sutura-exec-datafusion`, `sutura-exec-duckdb`,
  `crates/sutura-app/tests/support/oracle.rs` and `crates/sutura-http/src/testing.rs`. It is a wide
  mechanical diff and AGENTS.md's own rule covers it: a mechanical change repeated across files belongs
  in one commit, not one per file.
- **`dry_run` becomes more valuable and more awkward.** It is defaulted because an in-process engine
  cannot check more cheaply than it runs. Across a network it is worth a round trip per leg, and five
  dry runs before five executions is ten round trips for one question.
- **Docker compose becomes part of the test story**, and with it the question of which gates require
  a running service. Precisely, because a looser sentence here would not survive a grep:
  `compose.dev.yaml` exists at the repository root and is the dev-container wrapper - **there is no
  compose file for services**, and standing one up is `feat/compose-tier`'s work. `just validate` runs
  in a sandbox with no network, so a compose-backed test is a tier above it rather than inside it, and
  saying which tier is a CI decision this record does not make.
- **Nothing here needs the tool surface to change**, now or later, and that is worth restating
  because it is the strongest fact in the survey and the easiest to forget under a heading about
  federation.

## What is explicitly not decided

**Two entries that used to be here are decided and are gone from this list rather than struck through**

- whether the per-leg row cap is the answer's cap or a larger one, and whether `Avg` is rewritten or
  refused. 0009's Decisions 2 and 3 answer both: the per-leg row cap is retired in favour of a working
  set in bytes, and `Avg` travels as a sum and a count divided once above. Both answers are argued where
  they now belong, in *The finding that decides the cost* and *The leg SIZE bound*, so this list carries
  what is genuinely open and nothing that is closed.

- **The transport, in the concrete.** Flight SQL is adopted as the direction and not built. Whether
  its prepared-statement binding carries our parameters is unverified and is the first thing to check.
- **The value of the working-set ceiling, and of the deadline.** 0009 carries a provisional 1 GB and a
  provisional three minutes and says plainly that nobody measured either. `feat/query-bounds` measures
  them on this corpus, and the number this record most wants back is the one the section above names:
  how much of a distinct-key leg the engine's memory pool can actually see.
- **Whether the `RowSet`-to-Arrow conversion survives the first federated answer or is replaced before
  it.** The boundary is decided - one function, in the combiner crate - and its lifetime is not. The
  measurement above is what decides it, and an Arrow-typed port is a record 0009 already says is
  wanted. *Retired by the fifth amendment; the twelfth amendment says how.*
- **Which artifact ships which adapter**, inherited unchanged from ADR 0006 and multiplied by the
  number of data systems.
- **How a cross-source join key is declared and compared.** A relationship names two models and their
  columns and nothing says whether the two sides are comparable across systems - an `INTEGER` here and
  a `NUMBER(38)` there is a join that works until it does not. That is the strongest argument for one
  wire format deciding types once.
- **Identifier case for Oracle.** Whether the catalog carries the stored case, or the loader learns to
  ask, or a deployment is required to create quoted lower-case objects.
- **Which tier runs a compose-backed test**, and whether a missing service is a skip or a failure. A
  skipped cell that reads as coverage is the failure mode this repository already names.
- **What a per-leg credential is.** Another record's subject.
- **Anything that stores or forwards rows.** Flagged, not resolved, for the same reason ADR 0006
  flagged it.

## Alternatives considered

**`datafusion-federation`, with DataFusion's unparser rendering the pushed statement.** The route the
goal's framing invites and the one this decision replaces. Declined on ADR 0006's measurements - it
returned a transposed aggregate with no error, does not support the pinned DataFusion, and brings a
second SQL parser and a disallowed licence - and declined again here on the point that survives all of
those being fixed: its executing method takes a string with no parameter list, so every value from the
question is inside that string as text. **Our renderer per source with DataFusion as the combiner
keeps the combiner and loses the unparser**, which is the whole of the decision.

**`datafusion-table-providers`.** Requires `datafusion ^54.0` and `arrow ^58.0`, both the previous
major of what this workspace pins, and ADR 0006 built the consequence: two majors resolve and then
fail to compile. Sharper than the federation crate on one point, from its own manifest: it asks for
`datafusion` with `default-features = false` **and `features = ["sql"]`**, so it avoids `bzip2` and
enables by name the one feature `Cargo.toml` turns off with the strongest sentence in that file - that
not calling a parser is a convention and not having one is a property.

**DuckDB's Postgres and BigQuery extensions, as a federation engine.** Verified against the pinned
DuckDB: `postgres_scanner` is a 31 MB runtime download from the core repository, `bigquery` a 56 MB
one from the **community** repository, `odbc_scanner` 522 KB, and **Oracle does not exist** -
`HTTP 404` at `community-extensions.duckdb.org/v1.5.5/osx_arm64/oracle.duckdb_extension.gz`, with
DuckDB itself suggesting `odbc` as the candidate. Declined on four counts: no Oracle path; 87 MB of
signed native code that no gate here can see, because `cargo deny` reads `Cargo.lock`, `unused-deps`
and `check-boundaries` read manifests, and `VENDOR.md` records what is vendored; a connection-global
credential; and moving none of the six assumptions, which is the synthetic-source-name shape. Two
settings verified and worth recording: `allow_unsigned_extensions` is `false`, so an extension we
built ourselves is refused and only the signed per-version per-platform blob loads; and
`allow_parser_override_extension` exists at all, described as allowing an extension to override the
parser. Also a fifth mirror for `docs/enterprise-mirrors.md`, which covers four today.

**A semi-join: push the far side's keys into the near side's statement as bind parameters.** The shape
a careful reader will ask about, because it pushes the dimension filter into the fact leg and so avoids
the fact leg grouping keys the combine will discard.

**Not, however, "the only shape that makes `count_distinct` exact across a boundary" - this record said
that and it was wrong.** Carrying the distinct keys in the fact leg and counting above is exact too,
reproduces the single-source rows, and is what 0009's Decision 2 chose. The false claim matters because
it made the semi-join look like the price of correctness when it is only a possible optimisation, and a
declined alternative described as the only correct route is an invitation to reopen it for the wrong
reason.

Declined on three counts, none of which is correctness: the parameter count is the far side's key
cardinality, so the statement is no longer one of a fixed set of golden shapes; it needs a `VALUES`
list or a temporary table, and the second is a write on a connection that should be read-only; and it
moves one source's key values into another source's query log and plan cache.

**A hand-written pushdown renderer per source, without `sutura-sql`.** What the provider-per-source
route looks like if the generator is not reused, and ADR 0006 measured it failing silently: an
uncovered literal type turned a filtered scan into a five-million-row one, right answer, no
diagnostic. `sutura-sql` renders a whole plan or returns a `GenerateError`; there is no
partial-pushdown path to degrade along. **That is the difference between this decision and the
direction ADR 0006 could only name.**

**Enable `transpile` and let the dialect layer rewrite per target.** It would fix Oracle's
`DATE_TRUNC` in one line. Declined: its default `unsupported_level` returns the SQL and discards the
diagnostic, and the alternative setting errors on every non-count aggregate targeting ClickHouse while
staying silent on the real breakages. The invariant stands and the rewrite work is ours.

**Relax the plan-stage refusal and let the engine sort it out.** Traced in the survey: with both
guards gone the plan carries only the metric's own model's source, the engine resolves the joined
table in a flat single-level namespace out of one directory, and a question reaching across two nominal
sources is *answered* under the metric's certified name and the bundle's digest. Not a refusal - a
number. That is why re-keying it is the last thing to move and not the first.

**Export every source to Parquet and answer over the exports.** Works today with no code and is the
baseline every option has to beat. It fails on freshness, it doubles the storage, and a copy is read
under whoever made it - the same objection ADR 0003 raised against an acceleration layer, arriving by
hand. Against three systems with grants it is decoration in its most literal form.

**Track 1 only, and no federation ever.** The honest minimum, and it stays correct for as long as a
deployment is one data system. It is what this record recommends *until
`feat/federation-decomposability` exists*, because the one thing worse than no federation is a
federated answer nobody can tell is wrong.

## Amendment, 2026-09-16: the absence *The order, by branch* named has landed

**The `feat/source-registry` bullet cites `docs/architecture.md:595-600` for "the source-to-adapter
selection ... records as deliberately absent."** Read at `origin/main` today, that line range holds
push-down and federation prose - a different topic - and the absence itself is gone: it landed.
This is the alarming direction a false citation can point, so it is settled with evidence rather
than repointed.

**What was true when this was written, and where it went.** `git log -S "deliberately absent" --
docs/architecture.md` finds no commit ever adding or removing that exact phrase - the sentence was
a paraphrase, not a quote, from the start. At `9928a012` (the commit that added this ADR),
`docs/architecture.md:595-600` read: *"And absent in a way worth naming separately ... **no runtime
selection of an adapter.** Which catalogue and which data system are decided at compile time in
`sutura-cli`, not read from anywhere."* That is the absence this bullet meant, and it was accurate
then.

**What replaced it.** `crates/sutura-config/src/sources.rs` (908 lines) is a `sources:` tree parsed
per deployment - kind, placement, transport and identity posture per alias - and its own module
documentation says the change it made: *"It replaced a comparison against a hard-coded source
NAME"*, where the composition root used to refuse any source not called `local`. `docs/architecture.md`
itself was kept current: [What exists today](../architecture.md#what-exists-today) now says *"one
thing that was absent here and is now half present ... a `SourceName` now selects a warehouse out
of a registry rather than being compared for equality against the one adapter that was linked ...
What it still will not do is answer a question spanning two data systems"* - landed for *which
source*, still compile-time for *which kind*. [0009](0009-the-plan-from-one-source-to-many.md)'s own
branch table agrees: its `feat/source-registry` row describes the refusals this registry raises at
parse, past tense.

**So the claim is false and only the citation was ever a paraphrase - both need correcting, and a
line number is the wrong fix for either.** The bullet's factual clause is replaced by: *the
source-to-adapter selection [What exists today](../architecture.md#what-exists-today) once recorded
as absent has landed - a `SourceName` selects a warehouse out of a registry; which* kind *a source
may be remains a compile-time choice.* A heading anchor rather than a line number, because
`docs/architecture.md` has moved this passage at least once already and a line number rots on the
next edit regardless of which way the claim points.

**The ordering argument itself is untouched.** The bullet's job was to say *why*
`feat/source-registry` bundles three assumptions into one branch; that reasoning does not depend on
whether the absence it illustrated still holds, and nothing above is a claim that the branch order
was wrong.

## Second amendment, 2026-09-16: a deployment holding two KINDS has landed

**The status line's remaining "still unbuilt" half - "a deployment holding two KINDS of data
system" - is corrected here, not struck: it is built now, and this section is what changed and
what did not.** `telekom/sutura#112` added `crate::serve::kind::AnyWarehouse` in `sutura-cli`,
beside `OpenedSources`: a closed enum, one variant per adapter that BUILD linked, and
`sutura_app::Warehouses::into_mapped`/`::merge` - two crate-agnostic methods added to the same
registry this record already relies on - are what let a composition root build the concrete,
per-kind registry it always built and erase-then-merge it into one heterogeneous
`Warehouses<AnyWarehouse>`, rather than refusing at the kind mismatch as `one_kind` used to.

**Placement, because the thread that asked for this landed a contradiction first.** The enum is in
`sutura-cli`, not in `sutura-app`: `sutura-app`'s own `[dependencies]` still names no adapter, held
now by a ninth `check-boundaries` half (`sutura-app -> sutura-exec-*` over a normal edge, dev
exempt) that did not exist before this - `FORBIDDEN_EDGES` had no row naming `sutura-app`, and
`sutura-app` joined none of the adapter classes `check-boundaries` already compared against each
other, so the edge this record's own "which adapters a process holds is a property of the BUILD"
argument forbids passed every existing check silently until now.

**What this does NOT retire: [Decision 3](0009-the-plan-from-one-source-to-many.md)'s combiner, and
the leg gate.** `Warehouse::IMPERSONATION` being a required associated constant is still why the
enum cannot be `dyn Warehouse`, and it is ALSO why the enum cannot carry a truthful type-level
`EXECUTES_LEGS` - an enum-wide constant is one value for every variant, and a `BigQuery` variant
declaring the permissive one would be exactly the "silently widen the declaration" failure #113's
scope note warned about for `IMPERSONATION`. So `Warehouse::executes_legs`, a new INSTANCE method
defaulted to that same constant, is what `sutura_app::federated::answer_federated` now reads per
leg - each leg against its own concrete adapter's declaration, not one constant for the whole
registry - which is the change that lets a leg-capable kind sit beside a leg-declining one and
refuse only the leg that cannot run.

**What is still not decided, stated as a limit rather than left implicit:** whether a
heterogeneous or leg-2 build actually SHIPS - as opposed to merely compiling - is a publishing and
cost call this amendment does not make; nothing here promotes `sutura-exec-bigquery`'s
`EXECUTES_LEGS`, and it stays at the port's default. And the four consts this enum's own doc names
as still type-level (`EXECUTES_AUTHORED_SQL`, `ACCEPTS_RAW_STATEMENTS`, `PRICES_DRY_RUN`, plus
`IMPERSONATION` itself) take the conservative default when erased behind it - a mixed build cannot
serve the raw-SQL tool against a `Postgres` source it holds, nor read a real dry-run byte estimate
off a `BigQuery` one, until each gets the same instance-method escape `executes_legs` did.

## Third amendment, 2026-09-19: a dimension may reach its model through a chain

`Dimension.via` held exactly one relationship, and "exactly one hop" in *The shape* above was that
fact restated. It now holds an ordered chain of relationships: hop 1 starts at the metric's model,
and hop N's origin must be hop N-1's target, so a chain is a single path rather than a set.
`Definitions::assemble` refuses every hop that could duplicate rows and every hop from the second on
that crosses a data system boundary (*the thirteenth amendment replaces that refusal: a chain may
cross at any hop, once*) - so the statement above keeps its shape, with one widening: a
chain's joins are planned **in declared chain order** rather than alphabetically, and the plan
carries one join per hop. The single-hop case is unchanged, and a hop 1 that crosses a source
boundary remains the federated case the splitter serves - the cross-source refusal exists for what a
chain would do past its first hop.

Two claims above narrow with this: *every join is exactly one hop* reads as *every join is one hop
of a declared chain*, and the at-most-five-legs bound is unchanged because a remote dimension's
lookup leg is reached through its chain's LAST hop's model, which is the same one remote model the
bound counted.

## Fourth amendment, 2026-09-21: *the value of the working-set ceiling, and of the deadline* is retired

**The *what is explicitly not decided* bullet of that name is spent, and one half of it was stale
rather than merely open.** It says `0009` carries *a provisional 1 GB and a provisional three
minutes*. The shipped deadline has been **30 seconds** for as long as `defaults.yaml` has carried
the key; three minutes was what the plan predicted and never what shipped, so this record has been
asking for a measurement of a number nothing enforced. Left above as written, per the amendment
convention; this is the correction.

**Both halves are now measured, and both are recorded where the bound lives** - in
[0009](0009-the-plan-from-one-source-to-many.md), whose first amendment carries the working-set
envelope (largest operator-reservation peak 1.37% of the 1 GiB default, on a named host) and whose
third carries the deadline (the whole answer path over the single-source example corpus, medians of
755.9 microseconds and 1.453 milliseconds against a 29-second execution budget, by `just bench` on a
host whose load was below its core count). Neither measurement moved its
default, and both say so rather than leaving the reader to infer it.

**What this record still wants back is narrower than the retired bullet, and it is unchanged by
either run.** The measurement it asks for above - *how much of a distinct-key leg the engine's memory
pool can actually see* - is answered only for the shape the small corpus produces: `0009`'s first
amendment records that the distinct-key case is REFUSED before execution in two-source topology and
therefore contributed a zero operator peak (the seventh amendment of `0009` removed that refusal; the
pull-up now runs), so the pull-up's cost at the grain this record reasons
about is still unobserved. And the deadline figure is from an in-process engine over local files: the
federated and networked legs this record exists for are not measured, which is exactly where a
deadline is the bound that binds. Those two remain open under *what is explicitly not decided*; the
VALUES of the two bounds do not.

## Fifth amendment, 2026-09-22: the second driven port is built, and DataFusion combines

**The design this record wrote down and then recorded as unbuilt is built, unchanged in shape.** The
domain declares `plan::FederationCombiner` beside `Warehouse` and `SemanticCatalog`;
`sutura-exec-datafusion` implements it as one logical plan - two in-memory tables, one join, one
aggregate, one projection, one sort; `LocalService<W, S, B, C>` is generic in it and `sutura-app`
names no engine; and a composition root chooses the implementor, exactly as it chooses a data
adapter. `FederatedPlan::combine` and its re-aggregation module are deleted.

**What that costs the port that was already here, because the two changes are one change.**
`Warehouse::execute`'s currency is Arrow record batches - `docs/adr/0039` step 2's second half, which
this amendment is the CONSUMER of: a combiner port taking `RowSet` and rebuilding batches to run a
`DataFusion` plan would be hand row handling in reverse. *Where the `RowSet`-to-Arrow boundary lives*
above is fully retired by that: there is no boundary left to place, because a leg's batches reach the
combine untouched and the one decode happens once, above the port, on the ANSWER.

**Four things the port is shaped by, each a mechanism rather than a convention.**

- **The two legs cannot be swapped.** `LegResult::of` reads the side off the `LegPlan` the leg was
  executed from, and `Legs::of` assigns by that tag rather than by argument position - so the
  mistake that would group the fact leg's measure by the lookup leg's keys does not compile a wrong
  answer, it does not exist. A combiner taking `(&ResultBatches, &ResultBatches)` would.
- **Both classifying predicates are REQUIRED**, with no default body, unlike `Warehouse`'s four. An
  implementor that inherited `None` for `working_set_exhausted` would turn a ceiling an operator
  configured into the `503` a dead data system produces, with nothing in a diff to see.
- **The refusal vocabulary stays the domain's.** `FederatedAnswerRefusal` is what a caller is told,
  and the port asks the implementor a PREDICATE rather than taking a `RefusalReason` from it - so an
  adapter cannot mint any refusal it likes from a failure of its own.
- **The ceiling rides on the error.** A combiner's bound is a per-question argument rather than a
  property of the adapter, so `CombineError::Exhausted` carries the number that fired; nothing else
  in the process knows which call it was.

**What the port did NOT buy, stated beside what it did.** `sutura-exec-datafusion`'s
`IMPERSONATION` is still `NoPlaceForASubject`: one process, one operating-system identity, so a
combine runs as the deployment and not as the asker. *Identity* above is unchanged and leg 2 is not
what this buys. What the combiner carries per subject instead is an opaque
`identity::ComputeContext` - a per-subject digest, because `datafusion-federation`'s provider
equality is `name() == name() && compute_context() == compute_context()` and equal contexts are what
its optimizer fuses into one federated node executed through ONE of them. Nothing in this build
compares two contexts yet: that crate is step 4 of `docs/adr/0039` and is blocked ahead of an
upstream manifest change (*corrected by the twelfth amendment: the change is released, and the
caller is what is missing; corrected by the fourth amendment of `docs/adr/0039`: that caller now
exists as `SourceProvider`, which no served process calls yet*). So the seam is where a provider plugs in, and the value reaching it is a
digest rather than a person's identifier in `EXPLAIN` output.

**Two refusals this record decided are gone, and both because the port made them unrepresentable
rather than because they were traded away.** A leaf column mixing integer and real cells cannot
exist: an Arrow column has one type. A leaf total past `i64::MAX` is **answered exactly** instead of
refused - the combiner sums an exact leaf through a 256-bit accumulator and the interior renders a
total that does not fit an `i64` as its exact text. The limit that replaces the second one is a
WIDTH rather than a guard, and it is stated where the arm was: `DataFusion`'s own accumulator adds
with wrapping arithmetic, measured in the pinned source.

**And two refusals got stronger, which is the part of this amendment that is not a relocation.** A
floating-point link key and two legs whose link columns can never match are decided from the legs'
Arrow SCHEMAS now. The hand-written combine decided a link column's kind from the first non-null
cell it happened to find, so two EMPTY legs whose link types can never agree were answered as *no
rows* - a right-looking answer to a question that cannot have one.

## Sixth amendment, 2026-09-22: a federated answer may span two identity postures

**One sentence in *Identity* above is now wrong in the direction that matters, and this amendment is
where it is corrected rather than struck.** That section commits this record to keeping per-subject
execution reachable, and it is - but the rule that grew out of it, *one answer's legs all decide
identity the same way*, refused the shape that reachability produces.
`0040-a-cross-posture-federated-answer-is-disclosed-per-leg.md` is the ruling and the reasoning; what
it means here is that a federated answer whose fact leg runs as the deployment's acknowledged shared
identity and whose lookup leg runs as the asking subject is **answered**, with one `executed_as` entry
per source naming that leg's own posture.

**Why it had to be, in this record's own terms.** `sutura-exec-bigquery` is the only adapter declaring
`PerSubjectCredential`, so a BigQuery leg paired with a leg-executing shared-posture adapter
is cross-posture. The refusal prevented that pairing, which is
the narrowest possible reading of the per-source-adapter shape this section argues for.

**What does not change, and the last row of that table is the one to read.** *Every query runs as the
calling principal* is **still not held**, and this amendment does not move it: an answer now says
which of its legs did and which did not, which is a disclosure and not a control - `executed_as` and
the rows leave in one body. What carries the weight instead is the boot refusal
`NotFitToServe::SharedSourceNotAcknowledged`, which moves from the earlier of two checks over the same
fact to the only one. And the arithmetic *Identity* warns about is unchanged and unsoftened: rows a
shared identity was permitted to see, added to rows the asking subject was permitted to see, make a
total no identity is entitled to. What answers for it is that an operator declared each source's
posture in writing on its own entry before the process started, and the answer names which leg came
from which - not that anybody opted in.

**One consequence for the budget, since this record owns the federated path's shape.** A mixed
answer's spend charge sums both legs' estimates against **one** subject key (`docs/adr/0030`,
all-or-nothing) regardless of which leg ran as whom. Two authorization domains, one budget.

## Seventh amendment, 2026-09-26: Oracle is linked, with no observed execution

The statements above that Oracle is uncompiled, its driver untried under `just validate`, and
Arrow Flight SQL is the route in use are historical. `sutura-cli` now links
`sutura-exec-oracle` and the pure-Rust `oracledb` client behind a default-off `oracle` feature.
Both composition roots use that adapter. The all-features `just validate` builds it;
`nix/shipped.nix` excludes `oracle` from the release feature list. The repository records no live
Oracle execution: the Oracle goldens declare `Venue::ByHandOnly` and prove rendering only.

The `LIMIT 10001` example and the pending row-limit change above are historical too.
`sutura-sql::generate` moves Oracle's limit to a `Fetch` node, and a golden checks
`FETCH FIRST n ROWS ONLY`. That does not prove a database accepted the statement. The quoted
identifier case concern above still needs a live Oracle cell.

The direct driver does not supply per-subject token authentication. ADR 0008 keeps that decision
deferred; the adapter's own header records the separate transport and redirect limits.

## Eighth amendment, 2026-09-26: the comparison half of *How a cross-source join key is declared and compared* is decided

**The *What is explicitly not decided* bullet of that name is half-spent, and the half that is spent
is the comparison half.** Left above as written, per the amendment convention; the correction is
here. `docs/how-a-join-key-is-compared.md` is the record: the combiner classifies each leg's link
column to one of five kinds from its Arrow schema before either leg's rows are read, and refuses a
mismatch as `FederatedAnswerRefusal::LinkTypeMismatch` - a deterministic caller-facing refusal, not a
silent non-match. A floating-point link key is refused separately as `FloatLinkKey`, which is this
record's float-key rule enforced at the combine.

**What remains open is the declaration half the bullet also names.** No catalog or plan field says
the two sides are comparable before either leg runs; `Column::data_type` is descriptive text and
nothing branches on it, and `Relationship` carries no comparability field. The runtime check fires
after both legs have executed, which is the cost of deciding from the schema rather than from a
declaration. The smallest design that would move the check earlier - a classifier from `ColumnType`
text to a kind, in `federated_plan` - does not exist today. That is the half this amendment does not
close.

## Ninth amendment, 2026-09-26: `describes_identity()` is no longer a constant returning `false`

The Identity section (line 937) said *There is no per-caller identity, `describes_identity()` is a
`const fn` returning `false` printed on every boot, and the bearer token authenticates the
deployment*. `describes_identity()` is now an instance method:
`pub const fn describes_identity(&self) -> bool { self.inbound.is_some() }`
(`crates/sutura-config/src/security.rs:518`), and it returns `true` when a deployment declares an
inbound identity issuer. `sutura-runtime/src/banner.rs:283` records this change. The bearer token
still authenticates the deployment; what changed is that a deployment can now declare it has
per-caller identity, and the startup log prints that declaration.

## Tenth amendment, 2026-10-01: Oracle's row limit is rendered by upstream, and the pin moved

Three statements above are historical. *What enabling a dialect costs, verified* says `polyglot-sql`
is pinned at `0.12.0`; the pin is `0.13.1`. The dead-config table's `limit_fetch_style` row says
nothing reads that field; from `0.13.1` the generator reads it, so Oracle's `FetchFirst` setting
renders a `Limit` node as `FETCH FIRST n ROWS ONLY` (`tobilg/polyglot#480`). The other two rows of
that table are unchanged by this. The seventh amendment says `sutura-sql::generate` moves Oracle's
limit to a `Fetch` node; that rewrite is deleted, and `generate` emits the same `Limit` node for every
dialect.

What holds the rendering: the Oracle goldens, unchanged by the deletion;
`polyglot_renders_an_oracle_limit_as_fetch_first`, which pins upstream's half with no sutura code
in between; and `a_quoted_identifier_names_the_object_the_dictionary_stores`, run by
`just oracle-acceptance`, which executes a whole plan ending in `FETCH FIRST` against a provisioned
Oracle. Limit: that is one plan shape on one server, not every shape the goldens pin.

## Eleventh amendment, 2026-10-02: the missing musl `libduckdb` no longer blocks a native driver

The three things that survive the attach milestone name "the missing musl `libduckdb`" as the
blocker for which artifact ships a native driver. It is not missing: nixpkgs' `duckdb` cross-builds
for both musl triples, and `nix/duckdb-adbc.nix` links a `-static` probe against its merged archive,
which `nix/shipped.nix` hands to every musl link as an ADBC driver. The other two survivors - how a
serving surface holds a connection, and the multi-source fixture with its refusal tests - are
unchanged, and so is the question itself: no shipped code calls that driver yet.

## Twelfth amendment, 2026-10-07: two statements the later amendments made false

**Step 4's blocker is no longer upstream.** The pointer near the top of this record and the Fifth
amendment both say step 4 of `docs/adr/0039` (adopting `datafusion-federation`) is blocked ahead of
an upstream manifest change. That change is released in `datafusion-federation` 0.5.7 (the third
amendment of that record carries the measurement). Step 4 is still not built: it waits for its
caller, a provider implementation, which does not exist. *Corrected by the fourth amendment of
`docs/adr/0039`: the provider exists as `SourceProvider`, and what step 4 waits for now is a cut
that runs it, in PR 5b.*

**The `RowSet`-to-Arrow bullet under *What is explicitly not decided* is spent.** It asks whether the
conversion survives the first federated answer. It does not: `Warehouse::execute` answers
`ResultBatches`, and the combiner port takes the legs as batches and answers `ResultBatches`, so no
conversion sits on the federated path. `of_row_set` survives only for an adapter whose driver speaks
rows, which is ClickHouse and Oracle. Left above as written, per the amendment convention, with an
inline note pointing here; this is the correction.

**What this amendment does not touch.** The transport bullet and the join-key bullet in the same list
wait on owner decisions and stay as they are.

## Thirteenth amendment, 2026-10-09: a chain may cross one data system boundary at any hop

**The refusal narrows from "after the first hop" to "after the crossing".** The third amendment has
`Definitions::assemble` refuse every hop from the second on that lands on another data system. A chain
now crosses one boundary at any hop and stays on the system it crossed to: a later hop that lands
anywhere else, back on the metric's own system or on a third, is refused, by
`HopCrossesSource` at load and `ChainLeavesItsSource` at plan time.

**The crossing hop is the link, and the chain is cut there.** The hops before it join on the fact
leg, as they did. The crossing hop is what the two legs link on. The hops after it join inside the
lookup leg. The fact leg's link column belongs to the table the hop before the crossing landed on,
which is the metric's own table only when the chain crosses at its first hop, and a key or a filter
on a dimension after the crossing is qualified by that dimension's own table.

**The leg vocabulary changes in one place.** A `Lookup` leg takes the checked table set a `Fact`
leg takes instead of one table, so that it can carry those joins: the table-and-joins pair is
serialized flat beside `keys`, and a lookup that joins nothing now serializes an empty `joins`. Two legs, the limit of two data systems, and the combiner port are unchanged, because
every hop after the crossing runs on the one system the lookup leg already reads.

**What stays refused.** A crossing relationship with more than one key is still refused
(`FederationLinkCompound`), so a chain whose crossing hop is a compound join does not federate. A
two-fact ratio whose second fact has no relationship into the model the chain crossed to is still
refused (`CrossModelRatioWithoutSharedDimension`). Two tables of one lookup statement that answer to
one identifier are refused (`PlanTablesShareAnIdentifier`), as they are on the fact leg.

## Fourteenth amendment, 2026-10-17: the transport between two sutura nodes is decided

`docs/adr/20261017032054-leg-transport-between-sutura-nodes.md` decides how one sutura node runs a
leg at another. It makes these statements above false or narrower. They are left as written.

- *Which claims were run, and which were reasoned* and *Track 1* say that Flight SQL's
  prepared-statement binding is reasoned and not run. #137 step 1 ran it once, in one process over
  loopback: `Int64`, `Utf8` and `Date32` values, with nulls, arrived unchanged. It ran no other
  type, no TLS and no authentication.
- The transport bullet under *What is explicitly not decided*, which the twelfth amendment left to
  wait on owner decisions. For a leg between two sutura nodes, the owner decided one Arrow Flight
  `DoExchange` per leg, not Flight SQL. `DoExchange` is not tested.

**What this amendment does not touch.** Arrow Flight SQL as the route to a data system. The new
record keeps generic Flight SQL clients and servers out of its scope.

## Fifteenth amendment, 2026-10-17: the plan-time join-key check is built, and a text key compares exactly

The *Eighth amendment* says the classifier from `ColumnType` text to a kind "does not exist
today". That sentence is false now. It is left as written.

- **The classifier is built** (`telekom/sutura#1349`). `LinkKind::declared`, in
  `crates/sutura-domain/src/plan/federated/link.rs`, reads a column's declared type and answers a
  kind or nothing. `link_types_agree`, in `crates/sutura-semantic/src/plan/federated.rs`, is called
  by `federated_plan`. When both key columns declare a type and the two kinds differ, the question
  is refused before either leg runs, as `RefusalReason::FederationLinkTypeMismatch`. A type it
  cannot classify, or a column with no declared type, is left to the check after the legs run. That
  check is the one the *Eighth amendment* names.
- **A text key compares exactly.** There is no ASCII case folding and no trimming of a trailing
  space. Two cells hold it, each in both directions, in
  `crates/sutura-exec-datafusion/src/combine/tests.rs`:
  `two_text_link_keys_that_differ_only_in_case_do_not_join` and
  `two_text_link_keys_that_differ_only_in_trailing_whitespace_do_not_join`. Limits: no cell holds
  leading whitespace, a tab or a newline. They run the combiner over in-memory legs, so a source's
  own handling of a key is not covered.

**What stays open is the declaration half**: a field on `Relationship` that says the two sides are
comparable. `Relationship` carries none. It is tracked in `telekom/sutura#1482`.
`docs/how-a-join-key-is-compared.md` is the record.

## Sixteenth amendment, 2026-10-18: a crossing key truncated to a grain is refused

A relationship may join its origin truncated to a grain (`month_of(a.x) = b.y`). The two legs of a
federated plan link on raw column values and are not told the grain, so a crossing relationship with
such a key joined on the raw value and gave a wrong answer. The planner now refuses it before any leg
runs, under its own name: `FederationLinkTruncated` (HTTP `409`, code `federation_link_truncated`).

The check sits at both places a link is read, beside the compound-key check: the first fact's
crossing relationship, and the relationship the second fact of a cross-model ratio links through.
Both cases have a cell in `crates/sutura-app/tests/differential/`. An operator removes the refusal by
declaring an equality key against a column that already sits at the grain.

**Limits.** The grain is not carried into a leg, so a truncated crossing key is refused and not
answered; carrying it is a follow-up, `telekom/sutura#1489`. A chain that stays on one data system
still joins at the grain. The refusal reads the declared key, not the data.

## Seventeenth amendment, 2026-10-18: a question may read up to three lookup legs, and a chain that crosses again adds one

**Decision: shape B, fan-in, extended to a chain that crosses a data system boundary twice or more.**
One question may carry one lookup leg for each crossing relationship, and each crossing of a chain
starts a lookup leg in the data system it lands on. Every leg runs in its own data system as the
caller and reads its own table. No leg takes another leg's keys, so the semi-join stays declined
(*Alternatives considered*): no one source's key values reach another source's statement, query log
or plan cache. DataFusion does all the combining: each lookup leg joins onto the leg its crossing
starts from, which is the fact leg or an earlier lookup leg, in the combiner. This is an amendment to
this record and not a new record. This record already says that more lookup legs change the
`FederatedPlan` shape and the splitter's relationship check, and not the leg vocabulary (*Four
dimensions and one hop mean at most five legs*).

**What this supersedes, by quote.** The thirteenth amendment says *a later hop that lands anywhere
else, back on the metric's own system or on a third, is refused* (`HopCrossesSource` at load,
`ChainLeavesItsSource` at plan time), and it ends with *a chain whose crossing hop is a compound join does not
federate*. The first refusal is retired by this amendment, and the compound refusal is not. The
thirteenth amendment's *the chain is cut there* stays: the hops of a chain that stay on one data
system still join inside one lookup leg, and a new leg starts only where the chain lands on another
data system. Issue `github.com/telekom/sutura#1342` names the chain this serves.

**What a chain adds to the plan.**

- A lookup leg names what it joins onto: the fact leg, or a lookup leg that comes before it in the
  plan. A leg can name only an earlier one, so the legs form a tree rooted at the fact leg and no
  cycle can be written. A type holds it, once built.
- The leg a crossing starts from projects that crossing's origin column, under the link label of the
  leg that joins onto it. A leg that is joined onto and joins another carries two link labels.
- `FederatedPlan::new` refuses a plan that names one data system on the fact leg and on the lookup
  leg, because two legs of one system are one statement. That rule is kept for a leg and the leg it
  joins onto. No cell at head holds it. Once built, a cell must refuse two neighbour legs on one data
  system. A chain that crosses to a second system and comes back to the first reads the first
  system in two legs, which are not neighbours, and is served.
- Each crossing is declared `many_to_one`, which load already checks per hop
  (`JoinWouldDuplicateRows`) and the boot check holds against the data
  (`crates/sutura-app/src/declared_keys.rs`). A later hop cannot repeat a row of an earlier leg, and
  two lookup legs cannot multiply each other. That holds only while those checks hold, and the boot
  check has limits (risk 2).
- An INNER join on a later hop drops the fact rows an earlier hop left unmatched, as the same filter
  does when the chain stays on one system. A LEFT join keeps them with NULL in the later leg's keys.
  `docs/adr/0009` decides the direction, and it is decided for each lookup leg and not once for the
  plan.

**The bound.** Two bounds hold the cost of a question, and a refusal that has a type sits above each.

- *The leg cap: a fixed three lookup legs.* The cap is a constant in `sutura-domain`, beside
  `MAX_DIMENSIONS`, and not a setting. Changing it is an amendment. The owner chose three before a
  chain was in scope, and a chain that crosses twice now spends two of them. No measurement in this
  record shows that three is the right size. A question that needs more lookup legs is refused by a
  new `RefusalReason`, `PlanNeedsTooManyLookupLegs { legs, limit }`, with the wire code
  `plan_needs_too_many_lookup_legs` and the 409 status of the refusal it replaces. It replaces
  `PlanSpansTooManySources`: its limit of two sources goes, and with at most three lookup legs a
  count of sources cannot pass a limit of its own, so a refusal that nothing can reach is not kept. Removing that wire code is a breaking
  change, and the build must say so. A caller can narrow the question, so this is a `RefusalReason`
  and not a `PlanError`, for the reason `PlanError::NoRemoteJoin` gives. The `match` in each of
  `crates/sutura-http/src/wire/refusal.rs` and `crates/sutura-mcp/src/refusal.rs` is exhaustive, so a
  new variant does not compile until each names it. Once built, the cap is held by a `LookupLegs`
  newtype that parses one to three legs and takes the place of `FederatedPlan`'s single `lookup` field. A plan with
  none or with four then does not exist. The cap lowers *at most five legs* above to four lookup and fact
  legs; a cross-model ratio has a second fact leg and keeps one lookup leg (below).
- *The byte budget.* The existing working-set ceiling is one budget for the whole question
  (*The leg SIZE bound*), and a question above it is refused as `ResourcesExhausted`. A lookup leg is
  not narrowed by the fact leg's keys, so a leg that starts from a chain's second crossing reads the
  whole of its table that survives the question's own filters, and it competes with every other leg
  for the same bytes. This amendment sets no per-leg size. The chain makes that bound bite sooner and
  no new number is chosen.

A question-wide bound over every leg of every metric belongs to `github.com/telekom/sutura#1471`. It
counts all legs, and the lookup cap here stays in `FederatedPlan::new`.

**A chain is not refused for its shape.** What still refuses it is a question whose answer could be
wrong or whose cost passes a bound: a key truncated to a grain (`FederationLinkTruncated`, until
`github.com/telekom/sutura#1489` carries the grain into the leg), a pair of key types that do not
compare and that no declaration admits as a cast pair (fifteenth amendment;
`github.com/telekom/sutura#1482`), a declared `many_to_one` that the data contradicts (boot check),
legs above the cap, and bytes above the ceiling. A crossing with more than one key stays refused
(`FederationLinkCompound`) because a link carries one column. That is a shape this amendment does not
build, and not a wrong answer. `github.com/telekom/sutura#1490` lifts it.

**What changes when it is built.**

- `FederatedPlan::new` takes `LookupLegs`. `Legs` (`crates/sutura-domain/src/plan/federated/combiner.rs`)
  holds the same count and each leg's parent. `Legs::of`, which takes one pair, is deleted and not
  kept beside a new one. A count of results that differs from the plan's count is
  `ExecuteError::Miswired`, as a pair of the same side is today.
- `InternalLabel::Link` is one reserved label today
  (`crates/sutura-domain/src/plan/federated/label.rs`). It becomes one per lookup leg, and a question
  still cannot spell any of them.
- `include_unmatched` is one flag for the plan today. It becomes one per lookup leg.
- `HopCrossesSource` and `ChainLeavesItsSource` are deleted with their cells, not kept unreachable.
  `chain::is_remote` and the planner's set of remote sources read a chain's last hop only. Once
  built, both read every crossing, and a cell holds that a chain that crosses and comes back is
  planned as federated legs and never as one statement. The two refusals are deleted only together
  with that change.
- A lookup leg is one crossing relationship. Two dimensions that reach one remote model through two
  relationships read it in two lookup legs, and each leg counts against the cap.
  `FederationLinkAmbiguous` is deleted with its cells. Removing its wire code
  `federation_link_ambiguous` is a breaking change too, and the build must say so.
- A cross-model ratio keeps one lookup leg, held by the planner alone: the plan type and the combiner
  take a second fact on the link of every lookup leg that joins onto the fact.
  The build refuses a ratio that would need more as `RefusalReason::CrossModelRatioNeedsOneLookupLeg
  { metric }`, with the wire code `cross_model_ratio_needs_one_lookup_leg` and the 409 status of
  `CrossModelRatioSpansSources`. That is a shape this amendment does not build, and not a wrong answer.
  `github.com/telekom/sutura#1493` lifts it.
- A multi-metric question that does not share one statement is an arm per metric
  (`20261018144926-drill-across-for-several-metrics.md`). Each arm is planned over its own lookup legs
  and is refused above three, and `QuestionNeedsTooManyLegs` bounds the whole answer.
- Two lookup legs may read one source, so the cap counts legs and not sources. That is the case for
  a chain that comes back to a system it left.

**The risks the issue lists, and what holds each.** Each is stated with what holds it today, what must
hold it once built, and what is not held. No mechanism below exists yet for fan-in.

1. **The combiner port takes exactly two legs, so this changes a port.** `FederationCombiner::combine`
   takes `Legs`, and `Legs` is a fact, an optional second fact and one lookup. The implementors are
   `DataFusionCombiner` (`crates/sutura-exec-datafusion/src/combine.rs`), the fixture
   `RefusingCombiner`, and test fakes. `DataFusionCombiner` registers one lookup table and one join.
   Once built, the type holds the leg count and each leg's parent, and the conformance run in
   `crates/sutura-conformance/tests/federated_bound.rs` must run a plan with three lookup legs, and one
   whose second lookup leg joins onto the first, for every combiner. **Not held yet:** all of it. No
   port with N legs exists, and this record picks no layout for the DataFusion join.
2. **The boot uniqueness check of each hop's target key becomes one check per source.** At head it is
   already one check for each declared relationship, for every source the deployment opens. A chain
   adds no check, and its limits stay the same. A relationship whose source has no open data system is
   skipped. An adapter that takes the port's default answers `NotAsked` and passes, and BigQuery is
   one (the module header). The check runs once, at boot. At head the combiner also refuses, on every answer, a
   lookup leg with more than one row for one link value (`AmbiguousLink`). Once built, it must check
   each lookup leg on its own link, and a leg that joins onto an earlier lookup leg too. The window
   after boot stays for the hops that join inside the fact leg's statement. More lookup legs means
   more questions that depend on those limits, and does not move them. **Not held yet:** the BigQuery
   gap and that window.
3. **The dry-run and the spend estimate must cover N legs.** At head `preflight_and_charge` dry-runs
   each leg of the cut and charges the sum once, before any leg executes
   (`crates/sutura-app/src/federated/leg.rs`). A leg that was not charged is refused when it runs
   (`Charged::spend`). But the cut lists its legs by hand: `Cut::legs` names the fact, the lookup and
   the second fact. Three other places list them by hand too: the credential request and the posture
   record (`crates/sutura-app/src/federated.rs`) and the legs `execute` runs. A lookup leg left out of
   the credential request or of the posture record is not caught by the charge token. Once built, all
   four must read the one `LookupLegs`, and a cell with three lookup legs must count one dry-run for
   each leg (the two-leg cell is `a_federated_answer_dry_runs_each_leg_exactly_once`). **Limit:** only
   an adapter that prices a dry-run adds to the charge, and today that is BigQuery. For every other
   adapter the estimate is not counted and is not zero.
4. **A hop must never turn into a NULL-padded row when a later source fails mid-question.** At head
   a leg that fails ends the answer: `execute` returns the leg's error before it combines
   (`ExecuteError::Leg`), so the combine never sees a missing leg. The conformance cells
   `a_fact_leg_that_does_not_answer_faults_on_the_fact_stage` and
   `a_lookup_leg_that_does_not_answer_faults_on_the_lookup_stage` fail a leg in the conformance run's
   own loop, not in `execute`. No cell at head fails a leg through `FederationCombiner::execute`. A NULL key
   from a LEFT join is a different thing: it is a fact row with no match, which `docs/adr/0009`
   decides. The two must never look the same, and in a chain a leg that did not answer must not read
   as a hop with no match. Once built, `Legs` cannot be made without every result, and a new cell must
   fail each lookup leg in turn, the second of a chain among them, while the others answer, and expect
   a refusal with no rows. **Not held yet:** that cell.
5. **A source that is unreachable at boot needs a stated startup decision.** The decision is that this
   adds no new rule. At head, a boot probe that returns an error refuses the bundle
   (`NotValidated::DeclaredKeyNotCounted`). The table pre-flight treats *unreachable* as a warning and
   the deployment serves (`crates/sutura-app/src/preflight.rs`). A source with no open data system
   answers `SourceUnavailable` for a question that needs it. Each lookup source follows the same
   rules. Fan-in adds no boot check: each declared source is already opened and checked at boot. This
   record gives no source a way to be optional at boot. **Not decided here and not built:** an
   optional source. **Not measured:** how each adapter fails when its source is down at boot.

**One more cost the issue does not list: identity.** One question may now read up to four data
systems, and each is its own identity. Each lookup source needs its own posture declaration at boot
(sixth amendment). The answer must still say which leg came from which. One charge still covers every
leg, as the sixth amendment says. Credentials are minted in one request over the whole set of sources
(`crates/sutura-app/src/federated.rs`), so that request must name every lookup source, and a source
that two legs read must be asked for once and presented to each of its legs. Nothing holds that today for
a third lookup leg (risk 3).

**Limits.**

- Nothing is built. This amendment changes no `.rs` file, no test and no setting. The type, the
  constant and the two refusals do not exist at head, and `HopCrossesSource` and
  `ChainLeavesItsSource` still refuse a chain that crosses twice.
- Each leg is read in its own data system and the legs are joined above, so a chain reads a whole
  table where a semi-join would read the rows a key list names. The price is bytes, bounded only by
  the ceiling above.
- The cap of three is the owner's choice and is not measured. Whether a chain of three crossings is
  worth its three legs is not measured either.
- Out of scope: sequential legs that pass one source's keys to another (the semi-join, declined in
  *Alternatives considered*), a crossing with a compound key (`github.com/telekom/sutura#1490`), a
  cross-model ratio with more than one lookup leg (`github.com/telekom/sutura#1493`), an optional
  source at boot, a cap that an operator can set, and a change to the working-set ceiling.

## Eighteenth amendment, 2026-10-19: the plan carries up to three lookup legs, and the planner still makes one

The *Seventeenth amendment*'s Limits say "Nothing is built". That sentence is false now. It is left
as written.

- **Built** (part of `telekom/sutura#1342`). `LookupLegs`, in
  `crates/sutura-domain/src/plan/federated/lookup.rs`, parses one to `MAX_LOOKUP_LEGS` lookup legs.
  Each `LookupLeg` names the leg it joins onto - the fact leg or an earlier lookup leg - and its own
  `include_unmatched`. Each lookup leg has its own link label. `Legs::assign` hands a combiner every
  leg's result, and refuses a count of results that differs from the plan's legs. The DataFusion
  combiner joins each lookup leg onto the leg it names. The conformance corpus holds a plan with
  three lookup legs and a plan whose second lookup leg joins onto its first, and
  `crates/sutura-conformance/tests/federated_bound.rs` runs both.
- **Not built.** The planner still makes one lookup leg. `HopCrossesSource` and
  `ChainLeavesItsSource` still refuse a chain that crosses twice, and `PlanNeedsTooManyLookupLegs`
  and `CrossModelRatioNeedsOneLookupLeg` do not exist. A plan with more than one lookup leg is built
  only by a test.

## Nineteenth amendment, 2026-10-20: the fact leg projects a crossing key truncated to a grain

The *Sixteenth amendment* refused a crossing relationship whose key truncates its origin to a grain
(`month_of(a.x) = b.y`), because the legs link on raw column values. This amendment retires that
refusal: `FederationLinkTruncated` and its code `federation_link_truncated` no longer exist. The
sixteenth amendment stays as written, and so does the *Seventeenth amendment*'s sentence *a key
truncated to a grain (`FederationLinkTruncated`, until `github.com/telekom/sutura#1489` carries the
grain into the leg)*, which this amendment makes past. The *Eighteenth amendment* did not touch
this: the planner still makes one lookup leg, so the key truncated here is the one link that leg
joins on.

**Decision: the fact leg truncates the link at its source.** A `PlanKey` may carry a grain, and the
fact leg's link key then groups by the origin column truncated to it, through the function a time
bucket and a single-source join already use. The lookup leg still projects the target as it is, and
the combine still links on one column. So the answer cannot differ from the single-source answer on
a boundary row: one function, one source and one session truncate both. The alternative, the
combine truncating the raw origin, was declined. It pushes no computation down, it truncates in the
engine's time zone and not the source's, and it needs a link kind the combine does not have for a
timestamp.

**What is checked.** A truncated origin reaches the combine as a date, so the plan-time key check
reads a truncated key as a date whatever its origin is declared as (fifteenth amendment). A date
against text, or against an integer, is `FederationLinkTypeMismatch` before either leg runs. Only
the first fact's crossing relationship is checked. The second fact of a cross-model ratio is held to
the first fact's target column and grain, so it needs no check of its own for a truncated key.

**One grain for both facts.** A cross-model ratio links its second fact through a relationship with
one key on the same target column and at the same grain, or none, as the first fact's crossing key.
A second fact that links on raw values beside a first fact that links on months would meet the lookup on different
values, and both are dates, so no type check sees it. Such a ratio is refused as
`CrossModelRatioWithoutSharedDimension`, the refusal for two facts that share no dimension.

**Limits.**

- A crossing with more than one key stays `FederationLinkCompound`, a truncated part included. A
  link carries one column. `github.com/telekom/sutura#1490` lifts it.
- Oracle returns a timestamp as text, so an Oracle link is text, and the combine refuses it against
  a date lookup once the legs have run, as it does for a plain date link. Reasoned from the adapter's
  batch mapping, not run.
- Offline cells hold dates only. A source with a session zone that is not UTC, and BigQuery
  `DATE_TRUNC` over a `TIMESTAMP`, are held by the rendered statement text alone.
- The type check reads the catalog and not the data. A truncated key over an origin declared as an
  integer reads as a date: it is refused as a mismatch against a text or an integer target and
  planned against a date target, and a refusal names the declared types.

## Twentieth amendment, 2026-10-21: the planner builds the lookup legs the plan carries

The *Eighteenth amendment* left the planner making one lookup leg. This amendment builds the
planner half of the *Seventeenth amendment* (`telekom/sutura#1342`), and it does not change the
decision.

- **Built.** The planner makes one lookup leg for each distinct path of crossing relationships. A
  chain crosses wherever a hop lands on another data system than the hop before it, and each crossing
  opens a leg: a chain's first crossing joins onto the fact leg, and each later crossing onto the leg
  of the crossing before it. Legs are sorted by path, so a leg's parent comes
  before it and its link label does not depend on the order the caller listed dimensions. A leg
  joins as LEFT unless a filter reads one of its dimensions, for each leg and not once for the plan.
  A dimension is read from the leg of its last crossing, so a chain that crosses and comes back is
  planned as federated legs and never as one statement.
- **Refusals changed.** `PlanNeedsTooManyLookupLegs { legs, limit }` is raised for a fourth lookup
  leg. `PlanSpansTooManySources { sources, limit }` stays, against a limit of four distinct data
  systems and not two, and the *Seventeenth amendment*'s deletion of it is not carried out: a
  question over several metrics runs an arm each, every arm brings its own legs, and only the count
  of distinct sources bounds the credentials one answer mints. `CrossModelRatioNeedsOneLookupLeg {
  metric }` is raised by the planner for the first time (it was declared before): a cross-model
  ratio still joins its second fact on one link. `FederationLinkAmbiguous`, `HopCrossesSource` and
  `ChainLeavesItsSource` are deleted with their cells. The wire code `federation_link_ambiguous` no
  longer exists, which is a breaking change.
- **Not built.** A cross-model ratio over more than one lookup leg (`github.com/telekom/sutura#1493`).

**Limits.**

- The cells assert the shape of the plan. No cell here runs a plan the planner made with more than
  one lookup leg through the combiner; the combiner is measured on plans built by hand
  (*Eighteenth amendment*).
- One answer reads at most four distinct data systems (`MAX_SOURCES`), one metric or several, held
  by one check on the plan's sources after the plan is built. A source two legs read counts once. One
  metric reaches four at most by its own cap of three lookup legs, so only several metrics are
  refused by it. It is a constant for now, not a setting.
- A leg is read whole, as before. The cap of three and the working-set ceiling are the only bounds
  on bytes, and neither was measured for a plan with three lookup legs, which read up to four sources.
- Two crossings that start from one model by different relationships are two legs and are not
  merged, even when they land on one remote model.

## Twenty-first amendment, 2026-10-22: a relationship may declare how its keys compare, and the plan and the load check read it

The *Fifteenth amendment* left "a field on `Relationship` that says the two sides are comparable"
open (`telekom/sutura#1482`). It is built. That amendment's rule that a text key compares exactly now
holds for an undeclared pair only, and an undeclared pair is compared exactly, as before.

- **The declaration.** A relationship with one key may declare `comparison`, written `compare_as:` in
  a markdown relationship document: one of `exact_integer`, `exact_decimal`, `text`, `date`,
  `boolean`, the kind both keys compare AS. A compound key refuses it. No declaration is equality of
  kind, and no digest of an existing catalog moves.
- **Two casts, closed.** A key of the declared kind needs no cast. The combiner reads a text key as an
  exact integer, and an exact integer as an exact decimal, and no other pair: text to a decimal
  rounds a longer fraction, text to a date applies an offset and drops a time, and a decimal to an
  integer drops its fraction. A cast leg needs an anchor leg of the declared kind. A value that does
  not cast refuses the answer (`LinkValueNotCast`), and no value becomes `NULL`.
- **Three places read it, one rule.** `LinkKind::joins` decides at all three. At load, a declaration
  the declared column types contradict refuses the catalog
  (`InconsistentDefinitions::RelationshipComparisonContradicted`). At plan time, `link_types_agree`
  joins the two declared kinds under the declaration, so `BIGINT` against `NUMERIC(38,9)` plans
  under `exact_decimal`. At run time, `agreeing_link` joins the two legs' kinds under the
  declaration the plan carries (`FederatedPlan::link_comparison`), and refuses a pair it does not
  join as `LinkKindsNotJoined`.
- **One declaration, one link.** The combiner honours the declaration for the first lookup leg's
  link and for a second fact leg, and compares every later lookup leg exactly. The planner writes
  the first lookup leg's crossing relationship's declaration onto the plan and checks every later
  leg without one. "First" is the leg whose relationship path sorts first. A key truncated to a
  grain is a date to the combiner, so the declared kind must reach a date.
- **Not built.** DataHub carries no such field upstream, so a DataHub relationship declares none. No
  HTTP code changed. The prompt-guide entry of `federation_link_type_mismatch` now says "kinds of
  value that do not join"; the 409 and MCP texts still say the two kinds can never match. The guide
  says what a refused pair means and does not name the declaration (`compare_as`), so a caller is
  not told the declaration exists.

**Limits.**

- The load check reads declared types only. A column with no declared type, or one the classifier
  does not know, passes, and the run decides. No boot check reads the source's real schema.
- A declaration on a later lookup leg's relationship is checked at load and then ignored by the plan.
  That the plan accepts no pair the run refuses as `LinkTypeMismatch` is held only for the lookup
  legs: `link_types_agree` has one call site, and no plan check reads the link of a cross-model
  ratio's second fact leg, which the run compares to the first fact leg by kind equality.
- One text value that does not cast refuses the whole answer, even a row an inner join would have
  dropped. The operator corrects the data or removes the declaration.
- The differential cells read both keys as integers off the example CSVs, so they hold the plan,
  the carried declaration and the run refusal, not a cast. The casts are held by the combiner's own
  cells over in-memory legs.
- The cast reads text the way Arrow does: a sign, leading zeros and surrounding spaces are one key.

## Twenty-second amendment, 2026-10-23: a plan the planner made with several lookup legs is answered as one source answers

The *Twentieth amendment*'s first Limit says no cell runs a plan the planner made with more than one
lookup leg through the combiner. That sentence is false now. It is left as written.

- **Built** (`telekom/sutura#1342`, the last part). Two cells in
  `crates/sutura-app/tests/differential/federated.rs` plan a question and then answer it, over one
  in-process engine for each data system, and hold the rows to the rows of one engine over every
  table (content, then order):
  - two remote dimensions on two different data systems, one lookup leg each, both joined onto the
    fact leg, asked over June and over July 2026 - July holds a product key that matches no product,
    so only a LEFT join of the second leg keeps that row;
  - a chain that crosses to a second data system and comes back, so the second lookup leg joins onto
    the first.

  Each cell asserts the shape of its plan before it compares, so an agreement over a plan with one
  leg cannot pass for either.
- **Not built.** No cell runs a plan the planner made with more than one lookup leg through the
  combiner over three lookup legs, a filter that makes one leg INNER, a drill-across arm over several
  legs, or a second data system of another kind than the engine. The combiner reads three lookup legs
  on a hand-built plan (*Eighteenth amendment*), and existing cells answer planner-made plans with
  one lookup leg that is INNER, or whose fact leg is on another adapter. The comparison
  runs one corpus, with one operating-system identity for every leg. `DrillAcrossPlan::new` does not
  check the four-source bound; only the planner does (*Twentieth amendment*).

**Limits.**

- The cells are claim cells: they pin behaviour `main` already had, so no base run reddens them.
  Each is held by a committed mutation that must fail it by its own assertion; the mutation is
  review-held evidence that the combiner is under the cell, and no more.
- A cell compares a plan's rows to the rows of one engine over the same CSV files. A defect both
  topologies share cancels, and this comparison cannot see it.

## Twenty-third amendment, 2026-10-23: the three plan bounds are settings

**Each fixed bound on a plan becomes its own `governance` key** (`github.com/telekom/sutura#1532`),
parsed at startup into a `sutura_domain::plan` newtype and handed to the planner with the row
ceilings:

| Key                  | Newtype            | Default | Hard maximum          | Refused at plan time as      |
| -------------------- | ------------------ | ------- | --------------------- | ---------------------------- |
| `source_ceiling`     | `SourceCeiling`    | 4       | 16 (`MAX_LEGS`)       | `PlanSpansTooManySources`    |
| `lookup_leg_ceiling` | `LookupLegCeiling` | 3       | 8 (`MAX_LOOKUP_LEGS`) | `PlanNeedsTooManyLookupLegs` |
| `leg_ceiling`        | `LegCeiling`       | 6       | 16 (`MAX_LEGS`)       | `QuestionNeedsTooManyLegs`   |

Absent, each is the bound it replaces, so a deployment that configures nothing is bounded as before.
Zero and a value above the hard maximum do not load, and each refusal names the configured number.
The three are independent: several metrics over the same two data systems run many legs and read few
sources. The leg ceiling now bounds one metric's plan too, not only a drill-across, and the planner
counts legs before `DrillAcrossPlan::new`, so the refusal names the setting and not the type's cap.
`MAX_SOURCES` is deleted. Under a source ceiling below four a single metric can be refused too, so
the twentieth amendment's "only several metrics are refused by it" holds for the default only.

**The hard maximums are round numbers, not measured ones.** `MAX_LOOKUP_LEGS` (8) sizes
`LookupLegs` and the combiner's table names; `MAX_LEGS` is twice it and sizes `DrillAcrossPlan`;
the source ceiling cannot usefully exceed it, because every leg reads one data system. No plan over
more than three lookup legs has been measured, and the working-set ceiling, not these, bounds bytes.

**Limits.** The planner holds the configured bounds, not the plan types: `FederatedPlan::new` and
`DrillAcrossPlan::new` hold only the hard maximums, and the executor does not count sources or legs
again before the broker mints. A plan over the source ceiling is refused inside `compile`, before
any mint; a cell counts the broker's mints for a one-metric plan, and none does for several metrics.
Boot anchors and the offline `compile` command plan under the
defaults; an anchor reads one data system and runs one leg, so no ceiling refuses one.

## Twenty-fourth amendment, 2026-10-23: the planner links a crossing relationship on every one of its keys

The *Nineteenth amendment* left a crossing with more than one key refused as
`FederationLinkCompound`, and the *Eighteenth amendment* named that a shape not built and not a wrong
answer (`telekom/sutura#1490`). The plan already carries a link label per key part and the combiner
joins on all of them; this amendment builds the planner half and deletes the refusal.

- **Built.** A lookup leg's crossing relationship gives one link part per key, in key order, under
  the label of its leg and part. The fact leg projects each key as the plain column, or the column
  truncated to its grain at the source, the same text the single-source join renders. The lookup leg
  projects each target as stored under the same labels, and the combine joins on all of them. A
  lookup leg that a later crossing joins onto also carries that crossing's parts, so the later leg
  joins on every one.
- **Type check per part.** `link_types_agree` reads every key pair, not the first, so a text target
  under any part is `FederationLinkTypeMismatch` before either leg runs. A declared comparison is
  accepted on a relationship with one key only, so it applies to part 0 and every other part compares
  exactly.
- **A second fact** links through a relationship whose keys are the crossing's keys, matched by
  target column and grain and taken in the crossing's order, whatever order the second fact declares
  them in. A key more, fewer or at another grain is `CrossModelRatioWithoutSharedDimension`, as for
  one key.
- **Refusal deleted.** `RefusalReason::FederationLinkCompound` and the wire code
  `federation_link_compound` no longer exist, a breaking change. The 409 codes are one fewer. Every
  case where a compound link could give a wrong answer has a refusal of its own: a type that cannot
  join, a lookup tuple that repeats (`AmbiguousLink`, which groups by all parts, so a value repeated
  on one part alone is not a repeat), a second fact at another grain, and the boot check of a
  declared `many_to_one`.
- **A null part** matches no lookup row, in both topologies, as `NULL = x` does in the single-source
  join: a LEFT leg keeps the row with null remote keys and an INNER leg drops it.

**Limits.**

- The cells run in process, on dates. A source with a session zone that is not UTC, and BigQuery
  `DATE_TRUNC` over a `TIMESTAMP`, are held by the rendered statement text alone, as in the
  *Nineteenth amendment*. Oracle returns a timestamp as text and is refused against a date lookup
  once the legs have run.
- The cross-model ratio still reads one lookup leg, so a second fact's compound link is held for that
  one leg only.
- No dialect golden holds a fact leg with two link parts; the offline evidence for BigQuery,
  ClickHouse and Oracle is the renderer's existing cells for a compound key and for a truncated one.
- The cell for a later crossing with two keys has no hand-worked literal: it compares two engines and
  two `DuckDB` databases to the one-source answer, anchored by a row count, so a defect that every
  topology shares cancels in it.

## Twenty-fifth amendment, 2026-10-23: a cross-model ratio is served over several lookup legs

The *Twentieth amendment* left a cross-model ratio on one lookup leg, because its second fact joined
the lookup on one link (`telekom/sutura#1493`). The plan type and the combiner now take a second fact
on every link part of each lookup leg that joins onto the fact, and this amendment lifts the planner's
refusal. It does not change the decision.

- **Built.** Each lookup leg that joins onto the fact is linked to both facts on its own link. Both
  fact legs group by the links of those legs and by the bucket, and by nothing else. The combine
  joins the two facts on every link and the bucket (a full join, as before), and joins each lookup
  onto its parent. A leg that joins onto another lookup leg needs no link on either fact: it joins
  inside the lookup side that both facts share. The leaves are summed above the join, so a row that
  met no partner on one link still lands in its group, and the ratio is of totals.
- **The second fact's link for a leg** is its relationship into that leg's model, on exactly the keys
  and grains the leg links through (*Twenty-fourth amendment*). Zero such relationships is `CrossModelRatioWithoutSharedDimension`,
  as before. Two that fit one leg, or one that would serve two legs (a bill-to and a ship-to on the
  first fact, one customer relationship on the second), is a new refusal.
- **Refusals changed.** `CrossModelRatioNeedsOneLookupLeg` is deleted: a ratio over several legs is
  served. `CrossModelRatioLinkAmbiguous { metric, model }` is new, with the wire code
  `cross_model_ratio_link_ambiguous` and status 409, because the catalog decides which relationship
  serves which leg. A caller can only leave dimensions out: leaving out one of two that reach the
  same model, or all that do, can plan it. The wire code
  `cross_model_ratio_needs_one_lookup_leg` no longer exists, which is a breaking change.
- **The bound.** A ratio reads at most two fact legs and as many lookup legs as the deployment's
  `lookup_leg_ceiling` allows (*Twenty-third amendment*: three by default, eight at most), under one
  charge and one identity per leg. The configured ceilings and the byte ceiling are the only bounds;
  the question-wide bound is `telekom/sutura#1471`.

**Limits.**

- The second fact's relationship is matched to a leg by model, column and grain. A catalog cannot
  yet name which relationship serves which, so an ambiguity is refused and not resolved.
- A null link value joins nothing on either fact. Both rows land in the group their lookup gives a
  missing key, and their leaves are summed; no refusal covers it, and one cell pins it.
- The combine is measured on plans built by hand and the planner on the plan it builds. No cell runs
  a two-lookup ratio from a question to rows, and no differential cell runs one per data system,
  because that needs a second remote model in each system's corpus.
- The *Twenty-fourth amendment*'s limit that a cross-model ratio reads one lookup leg no longer
  holds: a second fact's compound link is matched for every leg that joins onto the fact.
- The kind of each second-fact link is checked against the first fact's when the legs have run. The
  catalog's declared types for the second fact's relationships are not checked at plan time.

## Twenty-sixth amendment, 2026-11-07: the Oracle goldens are executed in one CI job

The *Seventh amendment*'s sentence "The repository records no live Oracle execution: the Oracle
goldens declare `Venue::ByHandOnly` and prove rendering only" is historical, and so are its echoes
in the *first amendment* of `docs/adr/0003` and the *third amendment* of `docs/adr/0008`, which
cite it. Left above as written, per the amendment convention; the correction is here. The
`oracle-tier` CI job starts the compose `oracle` profile and runs the golden matrix and the
federated differential for Oracle against it. The dialect axis declares Oracle `Evidence::Executed`,
which requires all four execution golden families, and the job compares each against what that
database answers. `Venue` and `Evidence::RenderOnly` are deleted: no dialect is left whose goldens
only render, and the workspace denies `dead_code` on a variant nothing constructs.

**Limits.**

- One CI job, and no `just validate` leg: no gate there provisions an Oracle, so the conformance
  packs stay unbound for this adapter.
- The example corpus only, answered under one declared user per cell. The *Seventh amendment*'s
  last paragraph stands: the direct driver supplies no per-subject token authentication, and
  `docs/adr/0008` keeps that decision deferred.
- The Seventh amendment's remarks on the `FETCH FIRST` golden and on the quoted identifier case are
  not corrected here.
