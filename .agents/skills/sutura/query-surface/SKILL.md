---
name: query-surface
description: The governance boundary - for each kind of change to the query path or either transport, which mechanism fails if the guarantee does not hold, and which changes have no mechanism at all. Plus the generated-artefact rules that are not obvious from the code, and what is built and not wired. Open before touching either surface.
---

# The query path and the tool surface

The tool surface **is** the governance boundary. The question for a change that touches it is not
whether it feels safe - it is **which mechanism would fail if it were not.** A change that cannot be
tied to one is unproven: say so, and adding the missing check beats adding a sentence.

| Change | Must still hold | What fails, or does not |
| --- | --- | --- |
| A new or widened tool input | No field carries SQL, a table, a predicate or row ids | `deny_unknown_fields` makes an *undeclared* field an error naming it - asserted **through** the transport rather than assumed to survive it. A *declared* field needs the committed MCP schema snapshot, which is why that byte-compare exists. **Limit:** there is no equivalent dump for the OpenAPI document, so on HTTP a widened input is caught by the deserializer and review alone |
| A new failure mode | A `RefusalReason` variant inside `ToolOutcome`, never an `Err` | Two exhaustive matches with no wildcard arm, one per transport, so it fails to compile in both. The crates cannot see each other, so their vocabularies are kept equal by a *derivation* - the code is the variant name in snake_case, read off the domain type's own `Serialize` - not by a comparison an adapter may not make |
| A new tool, route or operation | It names a `Capability`, that capability names a scope, and both transports describe the same set | Five exhaustive matches plus `RouteNotGoverned`. `both_transports_describe_the_same_tools` runs **once per transport against the one declaration** - two tests over one source, not a comparison between adapters. Adding a capability changes the DEPLOYED contract: an authorization server is configured with the scope by hand, which is why ids and scopes are pinned by value and are separate literals, so a tool rename cannot rename a scope |
| Reading from the catalog at request time | Descriptive content only - nothing that selects, widens or parameterizes what executes | `load()` has no `RequestContext` to pass it; dimension validation reads the definitions the process pinned at boot, and there is no per-request view over them to read instead |
| A second execution leg | One answer has one asker, and no leg runs as a third identity: each runs as the asker **or** under that source's acknowledged shared identity, and **the answer records which, per leg, even where the two disagree** (`docs/adr/0040`). *"Every leg runs as the same subject"* was the wording here and was overstated - a source serving everyone as one identity does not run as the asker, and making the labels agree would not have made the identities agree. *"Every leg decides identity the SAME way, or the question is refused"* replaced it and is also gone: BigQuery was then the only impersonating adapter, so that refused every BigQuery federation with a shared-posture adapter | Recording and credentials are built and the refusal is deleted; see `../identity/SKILL.md`. A PUBLISHED build can record two different postures on one answer: the release links `bigquery`, wired to execute its leg as the asker, beside leg-executing adapters that are `NoPlaceForASubject` (`postgres`, and `oracle` where linked) - which answer, per leg, the shared identity the operator acknowledged for that source. No served cross-posture run has been observed. **The record is a disclosure, not a control** - it leaves in the same body as the rows; the control is the boot acknowledgement on each source's own entry. **Not the promise:** no test asserts two subjects get different ROWS - that needs a live dataset with row-level security and two real grants |
| A new knowledge kind | The prompt stays the only consumer | Three exhaustive matches plus a `const` assertion on the walk's seed |
| A **second consumer** of a knowledge kind | Same | **Nothing mechanical.** `Query` having no field a phrase fits in is what makes the glossary descriptive, so reading a note elsewhere is an architecture decision - flag it in the handoff |
| Anything that stores or forwards rows | - | **Nothing mechanical.** A human review question, not an agent's to certify: flag it in the handoff |

## Generated artefacts

One owner each, nothing hand-edited, every regeneration checked rather than trusted. The owners are
visible in the code; these rules are not:

- **The MCP schema derive is on the WIRE type and never on a domain type**, because a macro crate on
  a domain type enters the domain's allowlist, which is walked transitively. The byte-compare is a
  snapshot **per capability**, and a second reader checks the same files off the wire as parsed JSON
  - so what a client generator consumes is the document a reviewer accepted, and a transport that
  stopped putting the generated schema on the tool is a failure rather than a green snapshot.
- **A doc comment on a wire type is CALLER-FACING prose.** `schemars` puts it into the schema's
  `description` and a model reads it; reasoning about the type goes in a plain comment beside it.
- **Kept equal by review, not a test:** the field lists of the two wire types doing the same job on
  the two transports, and the prose - deliberately, since a tool description and an OpenAPI summary
  are written for different readers. The exception is `knowledge`: both call one function, and
  `a_caller_reads_the_same_knowledge_over_http_as_over_mcp` holds the two texts equal for one caller
  under the default `catalog_prose: quoted`. HTTP under `omitted` is held by
  `note_bodies_reach_a_caller_over_http_only_under_the_quoted_prose_setting`, MCP by
  `note_bodies_reach_the_mcp_catalog_only_under_the_quoted_prose_setting`; no cell compares the two
  transports under `omitted`. A deliberate divergence: HTTP `?model=` serves a non-metadata-only
  model's description, tags and terms as `model_metadata` always, MCP only with
  `prompt.list_physical_schema`, and HTTP keeps tags under `omitted` where MCP's text half labels them
  untrusted prose.
- **The OpenAPI document is built at startup and served**, not dumped, so a missing path attribute
  fails to compile rather than producing a page with a gap.
- **The attribution document is deliberately WIDER than any one binary**, which is the opposite of an
  SBOM's rule and for a stated reason: an SBOM overstating what is in an artefact is a false claim
  about it, while an attribution document naming a crate that did not ship discharges an obligation
  nobody had. What selects a row is **not being a workspace member**, never the presence of a
  `source` line - `source` means registry-or-git, which omitted the vendored path dependencies while
  a shipped binary links one of them. It is **generated and never committed** - a committed derived
  file went stale on every dependency bump and made each bot bump red on arrival - so
  `check-attribution` refuses an incomplete generation and `check-attribution-owner` refuses a
  committed copy. **Limit:** it carries no Apache-2.0 `NOTICE` text, and **there is no `NOTICE`
  check** - "inspired by" is not a licence position.
- Two attribution gates, split by the input each needs: one reads the lock and holds the crate SET;
  the other regenerates and byte-compares, holding the CONTENT, and needs a resolvable registry.
  Without the second, changing any row's licence to arbitrary text passed.

## The dialect lesson worth carrying

A golden pins the statement **text**, so two data systems can execute identical text and disagree.
Measured: `ORDER BY x` did not say where a null goes, `DataFusion` orders nulls LAST and GoogleSQL
orders them FIRST, and five of 31 corpus questions returned the same rows in a different order - one
at 61 rows, no number wrong. **No golden could see it.** What differed was the order of a certified
answer the plan claims by emitting `ORDER BY`.

The fix converges **behaviour, not text**: the keyword renders for BigQuery, whose default is the
other way, and for DuckDB, whose null ordering the layer treats as configurable rather than fixed;
it collapses for the three where it already is the fixed default (Postgres, ClickHouse, and Oracle
for an ascending sort), and a test asserts its ABSENCE for those three - so "all five dialects
spell it" would have been red the day it was written.

Generalise it: a fifth dialect cannot compile without answering the exhaustive declarations for
identifier case, path depth and bucket shape, and each of those exists because **a parse check was
measured blind to it.**

## Federation, and the four things a two-source answer is not

**Federation is wired, and this section replaces the *built and not wired* row below it.** That row
said *nothing published answers a two-source question* and was cited as an invariant, so it is
rewritten here rather than deleted - what it was protecting is the list of limits, not the sentence.
`sutura-exec-datafusion` declares `EXECUTES_LEGS` and is
non-optional in the shipped binary, so `sutura serve` with one `files` entry per data system
answers a two-source question - measured on the composed binary by
`a_served_deployment_answers_a_question_spanning_two_sources`
(`crates/sutura-cli/tests/served.rs`), which pins the grouped figures, their sum against the
certified ungrouped one, and both legs' recorded postures. Above it,
`crates/sutura-app/tests/differential/federated.rs` compares the real splitter plus two real
executions plus the combiner against the same questions answered whole by one engine, in TWO
passes - two `DuckDB` databases and two instances of the shipped engine - over null and orphan
join keys, remote filters, the whole reduction table above the legs, a zero denominator in one
subgroup, and a distinct count whose values span two join keys (pulled up: the fact leg carries the
values as a key and the combine counts them).
**Four limits, and the first two are the ones that get overstated:**
(1) **not two identities on every answer** - `files` and Postgres sources still use
`NoPlaceForASubject`; two such legs can run under different deployment identities even though both
record `shared-service-user`. A published build now also links BigQuery, the one
`PerSubjectCredential` adapter, so a BigQuery leg beside a leg-executing shared-posture leg can
produce a mixed-posture answer. **The refusal that compared the two postures is DELETED**
(`docs/adr/0040`): the answer carries one `executed_as` entry per source. No served cross-posture
run has been observed, and the record names a posture, not which shared account executed. Two
impersonating `bigquery` legs federate with a per-subject credential at each, each against its own
source's pool. **What no green run here
says:** no federated answer has been produced against a real dataset as the asking subject. The
`bigquery-conformance` CI job (the one venue, never `just validate`) does answer the two-fact ratio
over two BigQuery sources on one dataset, and the dialect axis declares `Dialect::BigQuery`
`Evidence::Executed` for it - but under one shared CI identity with impersonation off. So for the
per-subject path the claim stays *the leg renders for the dialect and the transport submits it with
the subject's own credential and the configured ceiling*; (2) **no golden reaches the engine's leg path** -
it emits no SQL, so `tests/golden/legs.rs` pins rendered legs for five dialects and the conformance
cell plus the differential are the whole of THAT path's evidence. *None of those five is what a
release executes* was the wording here and is spent: `sutura-exec-postgres` declares
`EXECUTES_LEGS` and `nix/shipped.nix` carries the `postgres` feature, so the Postgres statements are
the shape a published binary sends, and its conformance binding executes a leg against the
provisioned tier. Oracle declares the constant too and executes a leg in ONE venue and no gate: the `oracle-tier`
CI job's two-fact walk compared an Oracle leg with the engines' answer (its `two-fact: compared`
line names `oracle`, observed at run 42316428772). One job, the example corpus's two-fact ratio only,
and no `just validate` leg reaches it - and `sutura-exec-bigquery`'s leg is bound the same way
Postgres's is (`execute_packs!` tagged `executes_legs`) but against a fixed lookup table rather than
a provisioned tier or a live dataset - and a BigQuery leg also executes live, in the two-fact
differential (`crates/sutura-app/tests/differential/federated/two_fact.rs`), in the
`bigquery-conformance` CI job alone, under one shared CI identity and with both sources on one
dataset. All three declarations, and what each one's evidence is, live
in `crates/sutura-app/tests/differential/federated/leg_evidence.rs` as a typed `LegEvidence` rather
than a bare name; (3) **two genuinely different POSTURES on one federated answer are answered and
disclosed per leg since `docs/adr/0040`, and a deployment can hold two KINDS** - `#112`'s `crate::serve::kind::AnyWarehouse` is
a closed enum over the adapters a build LINKED, erasing a heterogeneous `Warehouses<AnyWarehouse>`
the way `sutura_app::warehouses`'s own header named as the remedy; `one_kind` is retired, and
`crate::serve::kind::group_by_kind`/`open_mixed` open each declared kind through the SAME per-kind
function the single-kind path always used and merge the results. What is still true: the leg gate
that used to read one `W::EXECUTES_LEGS` for the whole build now reads
`Warehouse::executes_legs()` per LEG instead, because an enum cannot give a truthful type-level
constant to every variant it wraps; (4) `sutura-cli`'s OTHER root - the plain `sutura query`
command, `crates/sutura-cli/src/sources.rs` - still opens one adapter for one source and refuses a
multi-source catalog outright; `#112`'s enum is `sutura serve`'s, not that command's.

**A fifth, about the refusal rather than the answer, and it is `telekom/sutura#338`.**
`FederationNotExecutable` means one thing now - this build's adapter type does not declare
`EXECUTES_LEGS` - and it used to mean two, because a two-source plan the splitter built and
`FederatedPlan::new` then rejected was flattened into it as well. That one leaves as
`sutura_semantic::CompileFailure::NotAssembled`, so a caller can tell *this build cannot run a leg*
from *sutura failed to assemble a plan it had already decided on*. **Nothing holds that split.** It
was an `invariants` row on #432 and was deleted rather than demoted, which is that table's own rule:
flattening `federated_plan`'s `map_err` back into the refusal leaves the whole suite green - 2658
tests, exit 0, measured. The `compile_fail` pair on `compile` holds the error TYPE, which is a weaker
claim - the signature can stand while the value goes back to being a refusal, which is exactly what
that mutation does. Nothing provokes the arm either: every `FederatedPlanError` variant is
unreachable from the splitter as it stands, so the differential above is the venue an edit making
one reachable would redden, and it does - deleting the link key from the lookup leg turns two of its
cells red naming the assembly, measured on the same head. A gate would cost making the refusal
vocabulary unrepresentable, which duplicates most of `RefusalReason`; until someone pays that, this
is prose.

## Built and not wired - do not cite as an invariant

Exists, is tested, has no caller from any binary - a claim about the COMPILE step below, not
about the authored-SQL hatch as a whole: its load half is wired and already has its own row in
the invariants table. Three invariant rows once stated this section's mechanisms as enforced;
they were **deleted rather than demoted**, which is the table's own rule applied to itself.

- **The authored-SQL hatch's compile** (`docs/adr/0004`): the LOAD is wired - a local metric
  document writes `authored_sql:`, and the fragment is admitted as text and pinned under the digest
  as written, exactly as `sutura-catalog-local`'s own tests exercise - but the compile is not.
  `sutura_sql::expression::compile` still has no production caller - a catalog adapter may not reach
  `sutura-sql` (`FORBIDDEN_EDGES`), so the fragment is stored, not checked. What holds, and IS an
  invariant row (`.agents/skills/sutura/invariants/plan-and-statement.md`, "An authored-SQL metric loads and is refused at boot"):
  every shipped adapter takes `Warehouse::EXECUTES_AUTHORED_SQL = false` and `verify_and_validate`
  refuses the bundle at boot, naming the metric. **The gap that is
  not wiring:** no shipped binary could execute an authored expression - the engine generates no SQL,
  and the renderer-backed adapter is a dev-dependency - so the compile belongs to the first adapter
  that executes it. **The engine executing a leg does not narrow this**, and the reason is the same
  fact read the other way: that path builds a logical plan and renders nothing, so there is still no
  statement for an authored expression to be part of.
- **Answer labels load, the planner reads them, and nothing sets one**
  (`docs/adr/20261221055826-answer-labels.md`). A metric or a dimension may carry an `AnswerLabel`,
  and `Metric::new` and `Definitions::assemble` hold the rules on the effective label.
  `ResultLabel::dimension` and `ResultLabel::measure` take the catalog entry, so every plan shape
  projects the effective label, the anchor check reads its column by it, and a remote leg's
  dimension key is matched to the declared dimension by it. But no catalog adapter or document field
  produces a label, and no run against a data system has projected one: the tests are over plans
  and fakes. So no producer may land before its conformance row. What keeps one from landing first
  is the `check-guidance` absence entry "no production code sets an answer label", which fails on a
  production call of `.with_answer_label(`, `.answered_as(` or either with `::`. **The limit:** it
  matches those spellings in `crates/*/src`, so a struct literal inside `catalog`, or any other
  route to the field, is not seen. **A second limit:** a bare name labels a column only under the
  domain's `test-fakes` feature. A name-only call in production code is refused by the
  `check-production` pass of `just check-default-features` (in `just gates`), which builds the
  shipped packages' library and binaries with no dev-dependency feature on. `just validate` builds
  with every feature and does not see it, and the pass does not cover a crate that does not ship, or
  one reached only through a non-default feature.
- **A table named `period` loads; a label spelling a table does not.** `LabelShadowsTable` holds a
  metric's label and each of its dimensions' labels against the tables that metric's declaration
  names: its model's table, a ratio term's table, each joined table of a dimension chain and each
  shared calendar. It no longer holds the time-bucket label: the generator reads a table whose name
  folds to a projected label through an internal alias (`generate/qualify.rs`). Cells read a table
  named `period` on `DuckDB`, Postgres, `ClickHouse`, `BigQuery` and Oracle, and
  `golden/period_table.rs` does it from a catalog document on the first three. `DataFusion` renders
  no SQL, Foundry has no registered data system, and Cube has no cell. **The limit:** no data-system
  cell covers a metric or dimension label spelling a table, so those stay refused. The variant keeps
  its name for them.
- **The DataHub catalog adapter decides a whole metric, and now serves it behind a feature.**
  `sutura-catalog-datahub` provides `Structure`, `Descriptions` and `Relationships` unconditionally
  and declares the metric kinds as **declared-and-empty may-provide** kinds
  (`DefinitionCapabilities::of_may_provide`) - so a DataHub that defines no metric content still
  loads, models and prose and joins, no metrics. Where the deployment defines a string-valued
  `sutura` structured property, that ONE scalar JSON document carries the whole metric - measure,
  time column, grains, required filters, dimensions with their allowlists, anchor and prose -
  certified over the domain's closed vocabularies, with `deny_unknown_fields` at every depth,
  including inside an anchor's range, which is where *every depth* was one depth short until the
  attribute reached `calendar::TimeRangeInput`. `docs/adr/0016`'s amendment and its 2026-09-04 and
  2026-09-14 revisions are the record. **One half now exists and one still does not.** A real
  `AspectReader` does: `sutura_catalog_datahub::http::HttpAspectReader`, behind the crate's
  default-off `http` feature - three paged `OpenAPI` v3 reads into one `Snapshot`, refusing an unexpected
  shape by name rather than guessing. What was measured against a live instance, and only on this
  repository's own docker tier, is in the reader's module header. **A composition root now serves it**, behind
  `sutura-cli`'s `datahub` feature, which a local default cargo build leaves off and `nix/shipped.nix` turns on in every
  published `sutura` binary: the crate is linked with `http`, `catalog.kind:
  datahub` is opened, and the entry's token file is read once at boot and carried as the bearer on
  every request. The crate's only OTHER dependant is `sutura-app`, as a dev-dependency. **Do not
  read the reader's existence as availability, and do not read the declaration as availability
  either:** what is proved is that the adapter decides correctly against a fake reader, that the new
  reader maps the wire correctly against a real local server over the fixture's own corpus, and that
  `sutura --features datahub` serves the loopback fake end to end - not that a deployment's own
  `DataHub` instance answers correctly: nothing here was measured against a deployment's own
  instance.
- **The provisioned DataHub tier proves the VENUE, the PLATFORM's half and, through ONE `#[ignore]`d cell, a read path over the golden catalog.**
  `just dev-up-datahub` stands up DataHub 1.9.1 behind a compose profile - upstream's own
  `quickstart-backend` selection minus its actions container - and `just datahub-acceptance` gets a
  `2xx` off `openapi/v3/entity/dataset` **and** round-trips the recorded corpus's own document
  through a structured property registered under a name the TEST chooses and the library never
  spells: accepted by the platform's validator, served back, decoded through the adapter's own
  `MetricAspect` into a certified `Metric`, with `SINGLE` cardinality, the declared value type and
  the scalar's ceiling all refused server-side - the ceiling named by the platform as its
  Elasticsearch `keywordMaxLength`, an index setting rather than a constant here - what was
  measured is that the refusal NAMES it, not that raising it works. The golden cell
  (`tests/provisioned/golden.rs`) provisions `examples/single-player/catalog` and reads it back
  through `src/http.rs`'s `HttpAspectReader` into definitions equal to the golden minus its named
  `NOT_CARRIED` rows; audience and shared calendar agree only because the golden states the adapter's
  defaults. Every OTHER cell builds its own `ureq` agent and maps the response in the test.
  **Still absent:** any frontend, so there is
  no UI; and any nix check, because the nix sandbox has no docker socket - the CI venue is
  `ci.yml:ci-datahub-tier`, run when `xtask classify` selects `catalog_datahub`. Authentication is ON
  (`METADATA_SERVICE_AUTH_ENABLED: "true"`): the tier mints its own PAT offline, the acceptance run
  presents it as a bearer and asserts a bearer-less read is refused - a self-minted PAT, not a
  DB-backed token-service token. **A platform that accepts the
  document is not by itself a read path**, and the acceptance cells are `#[ignore]`d, so they are evidence of
  whatever the last `ci-datahub-tier` or `just datahub-acceptance` run reported and of nothing in
  the default suite - run
  without `SUTURA_DEV_REQUIRE_TIER=1` they report `ok` having asserted nothing, which is why the task
  sets it.
- **Two DataHub read surfaces, and only one is read-your-writes** - measured 2026-09-04 by
  `just datahub-acceptance` against the then-pinned 1.7.0 tier (not re-timed against the later
  1.9.1 pin above), and it is the caveat the read path's COST claim needs.
  `GET openapi/v3/entity/metric/{urn}` answers a synchronous upsert immediately. The PAGED
  `GET openapi/v3/entity/metric?aspects=..` is search-backed - it answers `facets` and `totalCount` -
  and lagged the same write by ~2.2 s. So a page per entity type is the right cost for a bundle and
  it is eventually consistent, which is the whole reason the acceptance cell polls that surface to a
  deadline and asks the by-urn one exactly once. **The version of that cell before this was red for
  exactly this reason** and had been reported as measured: it wrote, paged once, and only passed on a
  re-run whose index was already warm.
- **DataHub tier parallelism holds for the CONTAINERS, and DISCOVERY caught up.**
  `.sutura-dev/endpoints.json` has two writers, and both used to take a whole-document view of a
  file they only partly own: `xtask dev-up` serialised the document from the docker services it
  read, so a live nix postmaster was absent from the file it left (measured 2026-09-03), and
  `dev-down` removed the file. Both write per ENTRY now (`github.com/telekom/sutura#317`), the last
  entry out takes the file with it, and `Provisioner` hangs off `Endpoint` rather than off
  `Endpoints` - one document-level field could only ever be the last writer's opinion about somebody
  else's service. Held by `dev/src/discovery.rs`'s own cells over a foreign entry this crate did not
  mint, and by `xtask::compose`'s `a_failing_provision_leaves_no_claim_of_its_own...`, which drives
  `with_endpoints_forgotten`. A dropped entry is survivable either way: both nix tiers derive
  `status` from the records and keep a process-only guard for `start`, so the next `start`
  republishes over the server already running - held by `checks.postgres-tier` and
  `checks.keycloak-tier`. **The limit:** nothing compares the Rust writer with
  `nix/tier-endpoints.nix`'s `jq` - the two agree on a shape by review, and a THIRD writer would
  be held by neither.
- **The BigQuery adapter is a whole adapter in this state, and has been leaving a piece at a time.**
  Everything above the wire is decided and tested against a fake; the wire exists behind a
  default-off feature; a real dataset has accepted the whole corpus and reproduced its anchors, green
  in CI; and a composition root opens the kind. **A published artifact links the crate now:** the
  release binary's `features` in `nix/shipped.nix` carry `bigquery`. The `data_systems:` golden
  axis registers it with `available()` answering `true` only where `SUTURA_BQ_DATASET` names the
  provisioned dataset, in CI - the `bigquery-conformance` job and nowhere else. Every other run,
  `just validate` included, skips its cells under the named exemption, and the entry also lets
  `execute_packs!`'s registry gate bind the adapter's own conformance packs (`#710`). The DIALECT
  axis declares it `Evidence::Executed` for that same job.
- **The ClickHouse adapter executes the golden corpus and conformance packs, and every release
  links it.** The golden matrix registers it and runs the example corpus against the server
  `nix/clickhouse-tier.nix` starts - in
  `checks.nextest` and under `just test`, like Postgres - so its `rows`/`refused`/`error`/
  `anchor_report` families are EXECUTED goldens and `dialects.rs` declares `Evidence::Executed`
  (`github.com/telekom/sutura#920`). The conformance packs bind through
  `crates/sutura-exec-clickhouse/tests/conformance.rs` after `#979` measured signed 64-bit overflow
  and preserved decimal scale. **What that does not reach:** unsigned overflow in the live corpus,
  other server versions, or sums beyond the widened type. Both venues - this tier and
  `compose.services.yaml`'s docker service -
  publish one `clickhouse` discovery entry, so the last one started owns it.
- **What both acceptance legs say nothing about is identity.** A service-account key is one identity
  for everybody who asks, so what they establish is *accepted, and correct for that identity*.
