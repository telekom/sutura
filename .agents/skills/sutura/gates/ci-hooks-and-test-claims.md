# CI contexts, hook coverage and tests that hold nothing

What `ship-check` and `hook-coverage` measure, which CI contexts gate a merge, and the shapes of a test or gate that passes while the claim is broken. Routed from `SKILL.md`.

- **`just ship-check` is DIFF-SCOPED, and its green used to say nothing about that.** `prek` filters
  every hook by the changed file set - which is what makes it fast enough to run before a push, and
  is correct behaviour. On a branch whose diff was one workflow file and one README, five of ten
  commit-stage hooks printed `(no files to check)Skipped` - no format check, no clippy, no
  `cargo check`, no shellcheck - and the last line still said `green`. `cargo xtask hook-coverage`
  prints both numbers now, and the recipe's own last line points at them. **The half nobody would
  have guessed:** a hook silenced with `PREK_SKIP` / `SKIP` prints **no row at all** rather than a
  skipped one, so a verdict computed from the rows would report *8 of 8 ran* over a run with two
  gates switched off. The denominator is derived from `.pre-commit-config.yaml`, and a declared hook
  with no row is a FAILED verdict. **What no filter reaches:** the shell inside
  `.github/actions/*/action.yml` - `zizmor` reads it for injection hazards (template expansion,
  `GITHUB_ENV` writes), not for shell correctness, `actionlint` cannot read a composite action at the pinned version, and a
  `run:` block is not a `.sh` file. `just lint-actions` reads it for shell correctness, and
  `just lint-workflows` runs the same `nix/lint-action-shell.sh`; `ship-check` runs
  `nix/lint-action-shell.sh` when the diff touches one rather than reporting the gap.
- **`hook-coverage` reported a false full house three ways, and the transferable part is that a STATUS
  COLUMN IS NOT AN OBSERVATION.** Each produced output a reader could not tell from a real run. (1) The
  loop was over the logs it was HANDED, so a stage with no `--log` was neither measured nor
  mentioned: `hook-coverage --since HEAD` printed `ok` having read no prek output at all - *cannot say
  which* was closed and *cannot look at all* was open. The stage denominator is derived from the
  config now, in both directions, so an unclassified stage is a refusal too. (2) `Dry Run` mapped to
  *inspected this diff*: both stage logs captured with `prek run --dry-run` printed every surface
  covered and `ok`, exit 0 - **character for character** the lines the real run printed, with
  nothing having executed. And the only end-to-end fixture for the counting rule was itself a
  `--dry-run` capture under a doc comment calling it a real run. (3) **Several declared hooks print
  `Passed` after deciding not to run** - both of the two on push - because a self-skip on a missing
  tool exits 0. With the `shellcheck` entry verbatim and `nix` off `PATH`: notice printed, exit 0. So
  on any host without nix the verdict was a green run over hooks that announced their own abstention.
  **Reading the notice cannot be the mechanism:** the pinned prek prints a PASSING hook's own output nowhere -
  verified on a one-hook repository, `Passed` and nothing else - and it appears only under `verbose: true`, which would also dump the
  whole test suite's output on every run. So the authority is the shell that DECIDES plus this host's
  `PATH`, read out of the hook's `entry:` and `nix/run-gate.sh`'s `case` arm rather than listed in the
  gate. **Its limit: the `PATH` probed is xtask's own**, which is prek's only because `ship-check`
  runs both - handed a log from another host, it answers about the wrong machine.
- **A green CI leg is not a gate, and only three contexts here are.** `devco/required-contexts` is the
  record of what the `main` ruleset requires: exactly `ci`, `ci-aggregate` and `pr-title`, with
  classic branch protection absent. The four `cross / link (<triple>)` legs, `docs.yml`'s `verify`,
  `security-audit.yml`'s `audit` and `crap-comment` are **required by nothing**; the link legs reach a
  merge only through `ci-aggregate`'s `needs: [qa]` (`qa.yml`'s `integration-verdict` needs `cross`),
  and the other three gate no merge at all. Everything routed through the `ci` job IS gated, which is
  how a step added there is genuinely gating. A step moved OUT of `ci` loses that: `causality`,
  `postgres-linked-driver` and `shipped-features` are gated only because `ci-aggregate` requires them
  wherever `ci`'s own classification selects them, which `xtask/src/affected/moved_jobs_aggregate.rs`
  and the `aggregate_inputs` table hold. `check-workflows` holds the record against the jobs: a
  required context nothing reports fails the gate, because that state is a permanently pending merge
  rather than an ungated leg. `repos/<owner>/<repo>/rules/branches/<branch>` returns the EFFECTIVE
  rules - every ruleset that applies, at whatever level - and needs only repository read, where
  `orgs/<org>/rulesets` needs `admin:org`; what stays unknown is an organisation ruleset that does not
  apply to this branch today. **The record dates a read and nothing re-reads it:** the gate holds only
  that the record and the tree agree, never that the record is true, because no gate can reach the API
  from `checks.hygiene`. Re-read and move the date when the ruleset changes.
  **Two ways the record itself over-reached, both prose:** *has never blocked a merge* is a claim
  about the PAST that a ruleset's representation does not carry - the legs reported different context
  strings before they were renamed - and *the merge queue takes its signal from that same context* is
  GitHub's documented behaviour rather than a read, since the `merge_queue` rule's own parameters are
  sizes, grouping, merge method and a timeout, with no status-check list. **A dated present-tense
  sentence is the strongest form available here.** And the reader cannot spell the contexts the record
  is ABOUT: a matrix leg reports `<job> (<value>)` and a reusable-workflow call
  `<caller> / <job> (<value>)`, which no `jobs:` key spells - so such an entry is refused, pointing at
  the aggregating job whose plain context IS checkable.
- **A pull request run can reuse an earlier green run, and the skip is one switch.** `tree-reuse` in
  `ci.yml` runs `nix/ci-tree-reuse.sh`: a completed, successful `ci` run of the same pull request (base
  branch `main`), from this repository, under three days old, whose `QA checkout (<merge commit>)` receipt
  names a merge commit that git agrees on: parents are this run's base and that run's own `head_sha`, the
  tree is this run's tree, that head holds this head's tree, and the commit-message trailer lines between
  base and head (`nix/ci-range-digest.sh`) match, because causality reads trailers and a tree does not
  hold them. The receipt is a job name that run's own workflow wrote, so the git checks carry the trust,
  not the name. `classify` and `identity-classify` skip and GitHub skips what needs them; `ci-aggregate`
  accepts that skip for four reads only, through `FRESH`, and `aggregate_inputs/tree_reuse.rs` holds that
  shape as text. The queue follows the `tree-reuse-receipt` back to the run that tested, and re-checks the
  run, the age, the base, the trailers and the two checkouts (`nix/ci-pr-verdict.sh`); without that a
  reused run has no QA receipts and the queue runs every suite. **Limits:** valid only while `main` has not
  moved (a different base never matches); a skipped required `ci` passing is GitHub's documented
  behaviour, not read here until a reused pull request shows it; live state (a QA suite, an advisory
  database) is as old as the earlier run, bounded by the age in both the lookup and the queue; "same pull
  request" is read at query time, so a closed earlier pull request on the branch can match, and base plus
  tree bind the content; only the five newest candidate runs are read; a pull request can rewrite the
  lookup for its own run exactly as it can rewrite `ci-aggregate`, and the ruleset requires no review
  today, so the queue's own checks and a human reader hold that, not the gate; the full-history checkout
  adds job wall time that is not measured; a failing lookup job fails closed (both roots skip, the
  aggregate is red), only a lookup that returns nothing runs the graph.
- **THE SUBJECT THAT LANDS IS THE PULL-REQUEST TITLE, and no local hook sees it.** The queue squashes
  and composes `main`'s subject from the title, so `commit-msg` judged every commit except the one that
  becomes history. The title is judged by the required `pr-title` context
  (`.github/workflows/pr-title.yml`), which fires on `edited` so a rename alone re-judges and on
  `merge_group` so the queue never waits on it; it fetches the live title, never the frozen payload.
  Its `grep -E` is held to `commit_msg::check_shape` by
  `pr_title::tests::the_workflow_regex_agrees_with_the_rule`, which runs the step body under a fake
  `gh`; `obligations::pr_title_check` holds both triggers. **Limits:** length is not judged, and
  the agreement is over a corpus - non-ASCII whitespace is outside it.
- **A COLLISION RULE ONLY REACHES THE NAMES IT CAN READ.** `check-guidance` refuses two ADR files
  claiming one ordinal, and the merge queue's own `hygiene` build is where that fires, because only
  the merged tree holds both files. What got past it was a NAMING: a bare `0037.md` planted beside a
  `0037-a-real-record.md` read as *not judged* and the sweep printed `ok` over a real collision. The
  name is refused now. A reserved-number comment is not a mechanism - it cannot see an unpushed
  branch. So the ordinals are FROZEN (`xtask/src/adr.rs`) and a new record is `just new-adr <slug>`,
  named by its UTC second; the same rule refuses a new ordinal. **Limit:** two branches minting in one
  second still collide, and that is still the queue's catch.
- **`check-gate-classification` holds an argument, and stops short of the inputs it argues about.**
  `Kind::Hygiene` carries a `Reads`, so the compiler makes every gate in the sweep say whether a
  `docs/*.md`-only diff can reach what it reads, and the gate fails unless the implementation plan's
  two tables are exactly those two groups - in both directions. What it cannot see is a gate whose
  INPUTS grow into `docs/` while its `Reads` still says `Code`: that is how `check-crap` sat in the
  code group while reading `docs/crap.md` for the `cargo-crap` version. **The reason it gates the
  classification rather than the sweep's size:** a count goes green the moment a new gate is added,
  including one added without being classified, so it holds a number while the sentence the number
  serves rots.
- **A TEST NAME is the cheapest place for this whole class to hide, and the golden suite carried one.**
  `reformatting_a_document_does_not_move_the_digest` loaded ONE directory twice and compared the two
  digests. Reformatting is a claim about two DIFFERENT inputs, so what it held was repeat-load
  determinism - and it would pass for an adapter that hashed raw source bytes, which is the one shape
  the claim rules out. With `Description::parse`'s trim removed, and again with the frontmatter
  splitter handing the WHOLE document to the description, that cell stayed green while the new test
  comparing two differently-laid-out catalogs through the parser went red. **The question that
  catches it: does the test have TWO inputs, when the property is about two inputs?** Whatever the
  name says, `assert_eq!(f(x), f(x))` is a determinism check.
- **A COMPARATOR built on a display form erases what it was comparing, and it reached a live venue.**
  Both differential legs compared cells through `Value::render`, so `Null` and the text `"null"`
  compared equal, and so did `Integer(1)` and the text `"1"` - and the BigQuery acceptance leg held a
  COPY of that function, so the rows it compares against a real dataset had the same hole. Two
  transferable parts. **A canonical DISPLAY form is not an equality**: `render` exists so an anchor is
  compared the same way everywhere, and reusing it for *are these two answers the same* throws away
  the variant. And **a comparison policy copied into a second consumer is a control that will diverge
  or be wrong twice**; `sutura_domain::warehouse::agreement` is the one policy now, with its own tests
  and one mutation per property it holds. Its own limit is written at the feature switch in
  `crates/sutura-domain/Cargo.toml`: `check-default-features` (`just gates`) refuses `agreement` in a
  shipped root's resolved normal dependencies, and `checks.shipped-features` reads crate NAMES, which
  the feature does not add. `check-default-features` resolves the DEFAULT feature set only, not a release's
  `--features` list.
- **A gate that COMPILES a test runs nothing, and that hid a whole test CATEGORY.**
  `check-default-features` covers the shipped lane with `cargo check --all-targets` and
  `cargo clippy --all-targets`, both of which stop at metadata, while every venue that RUNS a test -
  `just test`, `just serve-e2e`, `just mcp-e2e`, `just declared-source`, the `nextest` nix check -
  passes `--all-features`. So a `#[cfg(not(feature = ..))]` test was compiled by the first and
  excluded by the second: it read as coverage in a diff and held nothing, and a refusal that stopped
  refusing would have been caught nowhere. **Differencing the two test lists** (`cargo nextest list
  --workspace` against the same with `--all-features`) found a few tests in the first and not the
  second, and many the other way round. `check-default-feature-tests` runs that lane now, in
  `just gates` and in CI, one invocation per shipped package, and `--no-tests fail` makes an empty
  selection red instead of green. **The transferable half: a lane that only compiles is not a lane
  that covers, and the difference of the two lists is what says whether the hole is a pair or a
  category.**
