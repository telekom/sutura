---
name: gates
description: What a green run actually covers - what `just validate` can see that nothing else can, the two ways to lose a file from the nix sandbox, which gates fail open versus closed, and the checks that pass while the thing they describe is broken. Open when a gate is unfamiliar or a check passed that should have failed.
---

# What a green run means

`just --list` and `cargo xtask --help` tell you what exists. This file is about what each thing
covers, because the expensive mistake here is believing a green run said more than it did.

## Only `just validate` counts as verified

It runs the nix checks, which build **their own copy of the tree** - the only way to catch a file
the build needs and that copy does not have. Every other command reads the real tree and cannot see
that class of bug.

Two ways to lose a file, both of which have happened:

- **The copy is GIT-DERIVED.** An untracked file is invisible to it, so a new module compiles under
  `cargo` and then does not exist in the sandbox. `git add -N` is enough.
- **`flake.nix`'s source filter drops things.** Its arms match a REPO-RELATIVE path. They used to
  match the absolute one, which made the whole `||` chain short-circuit to true - a nix source root
  IS `/nix/store/<hash>-source`, so the arm written for our own `nix/` directory matched every path
  in the tree and the filter dropped nothing. **So the rule `flake.nix` states is live rather than
  theoretical: any directory a build or a test reads has to be named there.**

**The blast radius is narrower than that sounds, and worth knowing before believing a green run:**
`clippy`, `doctest`, `fmt`, the xtask package and the release builds read the *filtered* copy, while
`nextest`, `hygiene`, `crap` and `api-docs` each set `src = ./.` and read the whole tree - which is
why the gates that inspect repo files are unaffected. It does not reach the dependency closure at
all: crane synthesises that from the manifests, so it does not move whatever the filter does.

**A check can also fail on an unmodified tree with nothing lost, and it cost a session before it
was named.** The checks decompress one dependency closure for their `target/`, and a build script
may have baked the absolute `$OUT_DIR` it ran in into the code it generated - `utoipa-swagger-ui`
does, into `include_bytes!` literals (a `rust-embed` `#[folder]` up to v9). A linux build
directory is `/build` for every derivation so the literal still resolves; a darwin one is
`/nix/var/nix/builds/nix-<pid>-<random>/`, so it resolves nowhere and a THIRD-PARTY crate fails to
compile in a check that changed nothing -
`just validate` red at `checks.nextest` before running a test, on `main`. `flake.nix`'s
`inheritedArtifacts` pairs every `cargoArtifacts` with `nix/purge-baked-out-dirs.sh`, which
regenerates output naming a directory it no longer sits in. **What it does not reach:** a generated
file naming some OTHER absolute directory, or a path written into a compiled artifact rather than
the output directory's bytes. The sibling `$unitDir/output` is also outside the search, but stale
directive bytes alone are not a broken compiler input: Cargo rewrites the previous literal
`OUT_DIR` in parsed directive values. The script header records the source, independent probe and
its limits, plus a closure scan whose detection time is NOT rebuild cost. None establishes general
relocation safety. The existing four-unit actual-script fixture checks the unit AND its fingerprint
and proves the `output`-only unit SURVIVES; it holds the detector's scope, not Cargo's rewrite.

**And that pairing was a SHAPE rather than a mechanism for as long as nobody asked.** One attrset
makes it hard to separate by accident and holds nothing against `//`, which updates one level deep:
a consumer binding `preBuild` after the pairing keeps the artifacts and loses the sweep, silently.
`check-warm-start` holds it now, and the unit it counts is the transferable part - a **taking**, one
binding of crane's own `cargoArtifacts`, not a line, a file or an occurrence of the word `purge`.
Measured on the tree that added it: 13 occurrences of that identifier across the `.nix` files and
**2 takings**, and two takings written on ONE line still count as two. Each is attributed to what
receives it (the constructor, or an `import`ed module that inlines the sweep itself), an
unattributed one is a refusal - `inherit cargoArtifacts;` included, which has no `=` for a binding
scan to find - and `preBuild` may be bound nowhere else **inside the artifact flow**, a scope
derived as the files naming either identifier rather than the whole tree, because an unrelated
module's legitimate `preBuild` is not this rule's business. **The warm start was the
route that never called the constructor at all**, and its own fix is by construction rather than by
gate: the sweep lives in `cargoWarmStart` after the export it resolves, so all five consumers get
it from one owner instead of three of them inheriting a purge from whichever ran first. **An
ordering is not a mechanism** - and neither is a position, so the gate reads the ORDER (the sweep
below the export) and the NAMES (the variable the sweep resolves against the variable the warmer
exports) rather than trusting either.

**A green `validate` is scoped to ONE TARGET, and that is the third way to lose code from it.**
`just ci` reads `builtins.currentSystem`, so a darwin host builds `checks.aarch64-darwin.clippy`
while CI builds `checks.x86_64-linux.clippy`. Same derivation function, same
`--workspace --all-targets --all-features -- -D warnings`, different target triple - so an item
behind `#[cfg(target_os = "linux")]` compiles to NOTHING locally and both verdicts are true at once.
`builders` is empty on a developer host and `extra-platforms` is `x86_64-darwin`, so
`.#checks.x86_64-linux.*` cannot be built here at all: its plan is ~900 derivations for a system
this machine refuses. **Measured at cost on `telekom/sutura#929`:** two compile errors in a
file-wide-gated test module reached CI's clippy leg while every local `validate` reported clippy
green, and the same file at that commit still passes `just lint` locally at exit 0 with zero
`error[E`. Caching was ruled out separately - the store held a valid output for that tree's darwin
clippy derivation, which makes those greens correct reports about a different target. **The fix is
not to remember it: gate the TESTS and never the module**, so type-checking (which is
target-independent) stays under the local gate and only `/proc` or an `ioctl` is Linux-only. And it
is not just clippy - `nextest`, `doctest` and `crap` read the same `cfg`, so nothing local judges a
whole-file-gated item.

**`flake.nix` cannot be fully modularised.** `apps.<name>`, the `packages = ` block and the
`checks = {` block must stay in it, because two xtask gates scan that file for them **textually**
and both fail closed on finding none. A `nix/` module holds what an app or a check *points at*,
never the declaration.

## One owner per concern

Two owners for one version is one too many, and this is the split. It is worth knowing before
adding a pin anywhere.

| Concern | Owner |
| --- | --- |
| Compiler version | `devco/rust-toolchain-nightly.toml`, read by nix; the top-level `rust-toolchain.toml` is the rustup-facing copy of the same pin |
| The dev shell, tool versions, script names | `devenv.nix` |
| The release build, cross-compilation, the image | `flake.nix` |
| Anything delivered as a conda or Python package | `pixi.toml` |
| Which hooks run at which stage | `.pre-commit-config.yaml`, run by `prek` |
| The gates themselves | `xtask/` |
| The name you type for any of it | `justfile` |

`check-pins` fails if a tool appears in both nix and pixi. `nix` is the only pin for a tool whose
version changes what it reports.

**A new rule usually belongs on a gate that already walks the right files, not on a new gate.** A
submodule under `xtask/src/<gate>/` costs the task table nothing, and a second gate over the same
walk would be a second answer anyway - `check-workflows`' badge rules landed that way. Check what
already reads your subject before registering. The cap's part in that choice is usually believed
rather than real: `#610` attributed two arms to it whose own records blame something else, and
three files cited it directly - in every one the arm was the right shape regardless, so the cap
took credit for a decision the author had already made correctly.

Registration has headroom again. `TASKS` lives in `xtask/src/task_table.rs` since
`github.com/telekom/sutura#610`, which moved it out of `main.rs` at 992 of the 1000-line cap
`max-lines` enforces - a cap `crates/` and `xtask/` cannot be exempted from, because
`UNEXEMPTABLE_PREFIXES` is exactly those two. **No line count is repeated here**, because a
measurement copied into prose rots: three files carried 999 against a tree measuring 992. `just
hygiene` reports the cap's verdict, and it is the only current answer. **Its `ok` line also names
the files closest to the cap and how much each has left** - `github.com/telekom/sutura#626`, filed
because a binary gate says nothing until it refuses, so the next near-cap file was as invisible as
that one had been. A READOUT AND NOT A WARNING: nothing fails or warns below the cap, and the
figures are computed on every run instead of written here. The defect recurred while that readout
was being built - a six-line test fixture took `crates/sutura-exec-datafusion/src/lib.rs` over the
cap, refusing a commit mid-slice, and counted at `a96440c8` THREE files were tighter than it was.
That is why the readout names five rather than one, and it is a count at a named commit rather than
a rank for the reason #626's own correction gives: a rank is a function of every other file's
length, so it rots without anything editing the file it describes.

**And when a new gate reads `flake.nix` for a name, LEX it - do not search the text.** `flake.nix`
declares `apps.<name>` and `checks.<name>` for overlapping sets of names, so *does the file mention
`reuse`* is true of a tree whose CHECK has been renamed away. Measured: that exact substring rule
passed the mutation it existed to catch, and `workflows::declared_block` - which already lexes the
block - refuses it. Same family as the brace-counting and fence-scanning defects further down.

## Never hand-write the cargo line

`just lint` and `just test` ARE the gates' invocations. A hand-written line diverges:

The gate adds **`-D warnings`**, so a bare run turns a `restriction`-category finding into a
warning that a grep for `^error` does not see. It passes locally and fails the gate. (This shell's
bare `cargo` used to be a cranelift nightly while the gates ran on a separate stable toolchain, so
a hand-written line diverged twice; the stable/nightly split is gone, so that half no longer
applies - the shell's bare `cargo` IS what the gates and CI run.)

Another part of the shell environment still **follows cargo into other checkouts and breaks builds
there**: if a developer has opted into cranelift, `CARGO_UNSTABLE_CODEGEN_BACKEND` and
`CARGO_PROFILE_DEV_CODEGEN_BACKEND=cranelift` are set, and the two DuckDB path variables are
unscoped regardless. Measured, not theorised: a control build of a C++-linking crate from this
shell aborted with an uncaught foreign exception behind millions of unwind-table errors, because
cranelift's unwind tables cannot carry an exception across the C++/Rust boundary. The same suite is
green with the four unset. **A red run from this shell in another repo is unexplained until you
unset them.** No gate can see a build somewhere else, which is exactly why it is written down.

`just test-only '<nextest filterset>' [profile]` is `just test` handed a filterset (`-E`) and, with the optional
profile, a Cargo profile (`--cargo-profile`, so a hosted proof venue can align with `checks.nextest`'s `ci`
profile), with no doctest leg: use it for a kill table, one mutation per run, with `NEXTEST_PROFILE=nofailfast`
for a complete table. An empty filterset runs everything, and a filtered green verifies only what it selects
(`just validate` is the gate).

Whole-workspace mutation discovery needs `ci`: run 43609822119 recorded the existing deep-bound cell
`an_expression_chained_past_the_bound_is_not_planned` aborting under the default test profile before
any mutant ran. The profile correlation is a venue diagnosis, not proof that every deep leg is safe;
aligning with `checks.nextest` avoids that abort, and an abort is never kill credit. Bare `just test`
keeps the default profile and can still hit it.

`xtask/src/tasks/test_only.rs` holds that `test-only` carries no command of its own and compares `test`'s every non-comment line (the shebang included).

**Local Rust gates run on the shell's nightly cargo, matching CI.** The formatter, changed-package,
doctest and clippy hook entries run the same `cargo` as the corresponding `just` tasks - there is no
separate stable-toolchain indirection anymore, so a recipe cannot diverge from its hook. What holds that is
execution: the gate-entry regression in `xtask/src/hooks.rs` runs the `fmt`, `lint` and
`check-changed` recipe bodies against fake tools. `just test` is deliberately outside that
enumeration because executing its body would provision a database - there the line is held by
review.

**Pinned Nix routes do not require the dev shell.** `nix/run-gate.sh` probes host cargo (the
shell's nightly when one is active) and falls back to the pinned Nix check; it clears the two
inherited cranelift variables before the Nix route. The two push-tier checks - secret scanning and
the supply-chain gate - need no local Rust toolchain.

## Direction is per-gate, and each one says so at its own decision

- **Fail open:** `classify` / `check-changed` / `changed-packages`. An unmapped path, a bad base
  ref, an empty diff or a git that will not answer all run *everything* and say why, because the
  expensive failure is a new directory silently skipped, not a wasted CI minute.
- **Fail open, with one veto:** the docker gate (`require_docker` / `absent`). No container runtime
  SKIPS on a developer machine and FAILS in CI, because nix deliberately does not pin docker, so
  "not installed" is a legitimate configuration. The veto is the lesson: a daemon that is
  installed, running and **never answers** is a FAULT on a machine that HAS the tier, not a machine
  without one, so `Missing::WedgedDaemon` refuses to be skipped whatever `SUTURA_DEV_REQUIRE_TIER`
  says. Bounding the probe without this changed an indefinite hang into a green run over an
  unprovisioned tier - **a bounded probe that fails closed is worth nothing if its caller fails
  open**, and the two directions have to be read together.
- **Fail closed:** `clean-branches`. It deletes local branches and the worktrees holding them, so
  anything undetermined KEEPS the branch and the report names the signal that was missing. Dry run
  unless `--delete`, and no flag overrides a refusal. `git branch --merged` is deliberately not its
  mechanism - a squash-merged branch's commits are not ancestors of anything on the default branch,
  so it cannot see the case this repository produces every day.

**Neither direction is a default. What a wrong answer costs decides it, per gate.**

## Hooks, and why the push stage is security-only

The push stage runs ONLY the two whole-tree security checks - `secret-sweep`
(`nix/run-gate.sh secrets`) and `cargo-deny` (`nix/run-gate.sh supply-chain`) - and nothing that
compiles first-party code. It used to repeat the commit stage's clippy hook so that
**`git rebase` and `git rebase --continue`, which run no commit hook at all**, could not push a
conflict resolution nobody had compiled. That push-compile tier is **deliberately retired**: the
compile is a commit-stage concern, and an uncompiled rebase now reaches CI rather than being
caught locally. `check-hook-tiers` holds the new shape - every `pre-push` hook is one of the two
security checks, and none of it compiles.

Tiers are bypassable with `--no-verify`, so none of this is an invariant. What the gate holds is
the config: it reads `.pre-commit-config.yaml` and nothing else, so a push hook that compiles OR
that is outside the security-only set fails it. **It does not read the tier prose** - this page and
`CONTRIBUTING.md`'s git hooks paragraph can drift from the config with every gate green; the config is the
authority.

**The commit stage runs no suite, no doctests, no CRAP score and no fuzz replay**, by owner decision,
and `check-hook-tiers` refuses any of them back (`SLOW_AT_COMMIT` in `xtask/src/hooks.rs`; it reads
the hook's entry, not a script the entry calls). The suite runs in `just validate` and CI; CRAP runs in
`just validate`, CI and - as a no-hook surface row, so only for a diff that reaches the scored crate -
`just ship-check`; the fuzz replay in `fuzz.yml` and, by the same no-hook mechanism (the "fuzzed tree"
row), in `just ship-check` for a diff that touches it. **The cost: a commit can hold a failing test,
and CRAP and the replay run only where `ship-check` runs** - the push stage stays security-only.

**The CRAP gate** scores cyclomatic complexity weighted by the tests covering it - the combination
neither a complexity limit nor a coverage percentage catches alone. Split by cost: `check-crap`
reads the policy and compiles nothing, so it is in the sweep; `just crap` runs the coverage build.
It is scoped to the domain crate because `--workspace` coverage is over six minutes and more than 80
CPU-minutes; `docs/crap.md` carries the measured cost of every wider option and what the scope
therefore does not see.

## Fuzzing: regression checking on the merge path vs. searching at a release

`fuzz/` is a libFuzzer target set over the parsers that read input this deployment does not write.
The two halves are deliberately different shapes, and reading one for the other is how a green run
stops meaning anything:

- **`check-fuzz` (a hygiene gate, milliseconds) is what gates every pull request.** It reads the
  fuzz manifest, the `fuzz_targets/*.rs` set, the tracked `fuzz/seeds/`, the workflow's matrix, the
  lock and every `fuzz/dictionaries/*.dict`, and fails when a target stops being declared, seeded
  or run. It compiles nothing, so a green `hygiene` says the harness is wired - **not** that it
  found anything.
- **The dictionaries are in that list because they were not, and one target executed zero inputs on
  every scheduled run for an unknown number of them.** libFuzzer validates `-dict=` at startup and
  an unparseable line is fatal - `ParseDictionaryFile: error in line N`, exit 1 - but only *after*
  the release build the job has already paid for. So the leg took the wall time of a fuzz run and
  reddened nothing on the merge path, and the only witness was a log line. **A job that cannot fail
  a merge and fails late is indistinguishable from one that works**, and the fix is not to read the
  log more carefully: it is a cheap gate on the merge path over the same input.
- **Actual fuzzing runs at a release and on dispatch, and gates neither a merge nor the release.**
  The push-to-`main` leg was removed once measured: a median **16.1 core-hours per push** at 32
  cores over the last twenty runs, **none of which succeeded** (eleven failed, nine cancelled by
  the next push under one shared concurrency group, `refs/heads/main`) - per-push fuzzing was
  destroying the fuzzing it paid for. The weekly cron went with it, by decision. `fuzz.yml` is its
  own workflow rather than a job in `release.yml` precisely so no dependency edge can exist:
  `publish` needs `build` and `gates`, so a crash cannot hold a tag back - and `check-fuzz`
  refuses an invocation of the fuzzer inside `release.yml` to keep it that way. A crash enters the
  tree as a **seed** and a regression, never as a corpus entry.
- **The cost, and it is the whole of the coverage picture.** *Searching* - a budgeted run over
  mutated input - happens at a release and on a manual dispatch, and nowhere else; there is no
  periodic search. *Regression checking* continues on the commits that touch the surface:
  `just fuzz-smoke` at `-runs=0` over every committed seed, in `just ship-check` for a diff that
  touches the "fuzzed tree" row (it replays every target, not only the ones the diff reaches; the
  commit hook is gone by owner decision) and in `fuzz.yml`'s `smoke` job, plus `check-fuzz`, which
  reads the harness and compiles nothing. Since #2095, `ci.yml:fuzz-compile` adds a third leg on
  `pull_request`/`merge_group` - compile only, no fuzzing, no cache writes - but only WHEN SELECTED,
  on a diff that touches the same "fuzzed tree" row; a change outside that row still merges green.
  **So no pull request or merge-queue run replays the seeds, a push that skips `ship-check` is not
  fuzzed, a change that breaks a target's build outside the named surface is still found only at
  the next tag or dispatch, and this repository stops searching for new defects between releases
  while checking only the harness wiring and, when selected, the build between them** - a quiet
  fuzz surface means nobody is searching, not that there is nothing to find.

The `smoke` leg is real but narrow: `-runs=0` replays every tracked seed once with no mutation, so
its verdict is a function of committed files. Neither `fuzz.yml` job appears in
`devco/required-contexts` at all, and that record says why: the workflow triggers on no gating
event, so it reports no status-check context and can be required by nothing. **What is not covered
by a green fuzz run:** DataFusion/DuckDB parsing (upstream), dialect differential fuzzing, and any
parser the harness does not name in its own header - and a release run that finds nothing proves
only that the committed seeds and a finite budget did not find anything, never that a parser is
panic-free.

## Checks that pass while the thing they describe is broken

- **`just validate` renders the site now, and the reason a pixi step is allowed in it is not the
  obvious one.** No nix check builds a page and none can - the docs toolchain is Python, pixi is the
  one resolver for it, and a nix sandbox has no network to materialise a pixi environment. So the
  site build is a `validate` step rather than a check, invoking the ISOLATED docs env. **It CAN
  still fail for an environment reason**, which is the lesson two bullets down: measured with
  `.pixi/` absent, an empty package cache and no network, `failed to fetch ncurses-…conda …
  Connection refused`, exit 1. What makes that acceptable is not that the objection is spent but
  that **`nix run .#deny` in the same recipe already fails offline** - reproduced with every proxy
  pointed at a closed port: *"failed to fetch advisory database `https://github.com/RustSec/advisory-db`
  … Failed to connect to `github.com:443`"*, exit 1. **So the step adds no network requirement
  `validate` did not already have**, and that is the whole argument. Two consequences worth having:
  an offline developer whose env is already materialised CAN run it (measured, exit 0, 2.03s), and
  the recipe splits *materialise* from *render* so a cold environment prints one SKIPPED line, lets
  the nix checks report, and fails at the end - a page that cannot render still aborts at once.
  **Cost as a range, because one machine's number was 2x off on the next:** ~2s wall once the env
  exists (4.0s and 2.0s measured, mkdocs ~2.7s of it), tens of seconds to materialise it (23s and
  51s, both with a warm package cache; a cold cache downloads the env and needs a network).
- **A page can be CORRECTLY GENERATED and still not render, and that is what generating it cannot
  see.** The byte-compare `check-api-docs` used to run, over pages that were then committed, passed
  a generator emitting an unrenderable link *consistently* - `just api` produced no diff on #352 while
  `mkdocs build --strict` aborted. The link scan inside `check-api-docs` reads the destinations now. What the strict build says and rustdoc does not: rustdoc RESOLVED
  the link and was clean under both spellings, so `rustdoc::broken_intra_doc_links` would not have
  caught it either. **The discriminator is `urlsplit` inside mkdocs.** A URL scheme is
  `[a-zA-Z][a-zA-Z0-9+.-]*`, so `](crate::plan::QueryPlan)` parses as a URL with the scheme `crate`
  and is published as a dead href, while `](sutura_domain::plan::LegPlan)` is not a legal scheme
  **because of the underscore**, falls through to relative-path handling and aborts. Confirmed by
  changing one character: `suturadomain::…` builds in 1.68s. So the two are one defect and the
  tolerated spelling is a rename away from the fatal one - every crate here is `sutura-…`, i.e.
  `sutura_…` as a path. The generator drops such a destination and keeps the text now, and
  that scan is the rule over the output; the 78 dead hrefs #321 counted are gone with it.
- **Ask the RENDERER's question, not a well-formedness question that resembles it.** The first
  version of that scan decided by validating every segment of a destination as a Rust
  identifier, which is not what mkdocs asks - and review measured **five shapes that published a
  dead href at exit 0 with the gate green**: `](crate::plan::run())`, plus an `#anchor`, a `?query`,
  a `/path` and a non-ASCII segment. The verdict even counted them (`18 link destination(s), no Rust
  path among them`, `18 = 13 + 5`), which is the *"at least one row"* shape one bullet up wearing a
  different hat: **a count is not a witness that the thing counted was judged correctly.** Both
  halves key on `urlsplit` now - a scheme mkdocs does not recognise is a finding whatever follows
  it, against an ALLOWLIST of real schemes (`http`, `https`) that fails closed, and the generator
  calls `urlsplit` itself rather than reimplementing it. One list in two languages, so the gate
  compares them and fails if they disagree.
  **What neither holds:** a scheme-LESS destination is the site build's class, not the gate's -
  the gate claims only the `::` spelling there, so a single-segment `](Foo)` is caught by `--strict`
  aborting and by nothing else. A destination whose scheme is real is not judged further (an
  `https://` that 404s is nobody's rule). And rustdoc's own unresolved links - 15 of them, #321's
  first class - are #360, still open.
- **A DESTINATION total could not be this gate's floor, and finding out why is the transferable
  part.** 11 of the 13 destinations under `docs/api/` were on the one hand-written page then; the 16
  generated pages contributed 2 between them, and the point of the rewrite is to drive that to zero.
  So `continue`-ing after the marker count left **16 of 17 pages unscanned with the verdict green**
  and the total moving by 2 - `.take(1)` again. A per-page destination floor is impossible (a clean
  generated page has none), so the floor is the pages themselves: `scanned == pages.len()`, and the
  verdict prints both numbers. **When a count is the witness, check what dominates it.**
- **`--strict` escalates WARNINGs and not INFO, and that is the boundary to know.** An unrecognized
  relative link is a warning, so `--strict` fails on it. A link into a page `exclude_docs` keeps out
  of the build is **INFO**: measured as *"contains a link to 'implementation-plan.md' which is
  excluded from the built site"*, **exit 0** - a dead link on a published page behind a green docs
  job. `check-docs` holds that one now, with a fail-closed count of the links it read, so the rule
  here is the general one: a new mkdocs behaviour is unproven until you have read the log AND the
  exit status, because half of what it notices it notices at a level `--strict` ignores.
- **A gate that names ONE input reports over the set that input used to be, and a line cap is what
  splits it.** `check-workflows` refused a literal release build by reading
  `.github/workflows/ci.yml` by name; the unexemptable cap then moved a job into `cross-link.yml`,
  and the refusal covered one file of the six ordinary CI runs. The SAME blind spot ran through the
  other half of that gate: it classified the jobs of workflows whose own `on:` block gates a merge,
  and a called workflow's `on:` is `workflow_call`, so four legs were classified by nothing while
  the verdict read *every gating job classified*. **The fix is a walk, not a second name** -
  `xtask/src/workflows/reach.rs` follows the local `uses:` graph and fails closed on a call it
  cannot open. Two things it deliberately does not reach, both stated at the code: a step that moved
  into `nix/*.sh` (a shared script is reached by a `just` task and by the release path too, so
  *ordinary CI* is not its venue), and a `uses:` behind a YAML anchor.
  **And removing a name from one side leaves it on the other:** the same commit derived the CALL
  side and still rooted the walk at `ci.yml`, so `docs.yml` and `security-audit.yml` - both
  `pull_request`-triggered, neither called by anything - stayed outside it. Caught in review, by
  planting the release build one file over. **A verdict that names no set cannot be told from one
  over a smaller set**, which is why that green line now prints the files it walked.
- **Two readers over one text - and the classes they must NOT share are the whole design.** The
  floor against a key reader going blind is a second, position-blind predicate over the same lines:
  it is what catches a key matched at the head of a trimmed line missing `- uses:` in a sequence or
  a `{ uses: ... }` flow mapping. But run both over the same EXAMINED lines and the block-scalar
  boundary becomes a shape one mistake blinds both to - a `uses:` inside a `run: |` body must be a
  floor for neither, or a correct workflow is refused. So that one class needs fixtures, and here is
  the part that was learned the expensive way: **it needs one per DIRECTION.** The boundary had a
  fixture for the correctly-bounded side only, while the scalar was recorded at the *dash's* column
  rather than the *key's* - so `- if: >` followed by a sibling `uses:` lost its edge silently, at
  exit 0, with the workflow linters green over it because the YAML is valid and GitHub runs the
  step. A fixture over one direction of a two-directional boundary is not the assertion its header
  claims for it. **A second reader is a floor only where the two can disagree**, and saying which
  class is which is the transferable part.
- **The file a gate reads is not always the file that ships, and that defeated the rule the gate
  was added for.** `docs/contributing.md` and `docs/changelog.md` are `pymdownx.snippets` stubs -
  their published body is `CONTRIBUTING.md` / `CHANGELOG.md` at the repo root - so `check-docs`
  read a sixteen-line include directive and counted it as a page. Measured: a link into an
  excluded page written in `CONTRIBUTING.md` left the gate green with the link total unmoved. It
  follows `--8<--` now and resolves a relative target inside an included file against the
  INCLUDING page, the way mkdocs does. **The transferable question: for every file a gate reads,
  ask whether that file is what a reader gets.**
- **Three more ways that one gate read less than its verdict said, found in one review, and each
  is a shape already in this file.** (1) A fence tracker toggling a boolean on any three-backtick
  line inverted on the first NESTED fence and read no link below it - the `check-workflows` rule
  a second time, so `xtask/src/markdown.rs` records the delimiter and its length and makes an
  unclosed block an error rather than an answer. (2) `exclude_docs` was compared as a
  docs-relative path while mkdocs matches it with `pathspec` gitignore semantics, where a pattern
  containing no `/` matches at ANY depth: the pages mkdocs dropped and the pages the gate believed
  were dropped were different sets, and both of that gate's new rules were bypassed on the
  difference. **A gate re-implementing part of a tool has to be measured against the tool, not
  against its documentation.** (3) The only floor was a repo-wide link total, and `.take(1)` on
  the page loop satisfied it with 51 of 52 pages unscanned - *at least one row* again, so the
  floor is per page now. An unreadable page was also dropped in silence eight lines above a
  `FAIL CLOSED` comment, which is the reminder that **a comment is not the direction; the code at
  the decision is.**
- **Prose in `AGENTS.md` and under `.agents/skills/` is gated, which surprises people editing it.**
  `check-guidance` scans both, and `xtask`'s own unit tests assert literal phrases out of `AGENTS.md`
  as the evidence anchoring a rule - so rewording its opening sentence turns a gate's test red rather
  than failing the gate itself. Run `just hygiene` **and** `cargo nextest run -p xtask` after editing
  either.
- **`check-guidance` reads prose and cannot catch a paraphrase.** It holds forbidden phrases, a
  version pin that must agree wherever it is written, claims known false in each recorded wording,
  the gated counts, and a page's own SHAPE - an amendment sequence that must run consecutively and a
  table header that must have a blank line above it, neither of which `mkdocs --strict` can see -
  `cargo xtask --help` and the tables themselves are the authority for how
  many, and a number here would be a second thing to keep true. It fails a cited `just` task that
  does not exist and a fixed list of forbidden phrases (`FORBIDDEN` in `xtask/src/guidance.rs`), each
  matched as a per-line substring. Two entries concern `--all-features`, one exact spelling of a
  clippy line and one of a nextest line, so `cargo nextest run -p xtask` and
  `cargo clippy --workspace -- -D warnings` pass; no rule requires `--all-features` on every cited
  `cargo` line. It reads `md`, `nix`, `yml`, `yaml`, `toml` and `sh` files plus `///` and `//!`
  comments under `crates/` and `dev/`; for the forbidden phrases the justfile, `xtask` and `//`
  comments are outside it, while the task-citation half also reads `just` and `cargo xtask`
  citations in every published `.rs` file, production regions only. Its own stated blind spot: a
  comment marker is not stripped, so a claim wrapping inside a `#` block is not found.
- **A fail-closed arm can cover *cannot say which* and leave *cannot look at all* open, and the
  second is the cheaper defect to ship.** `check-shipped-binaries` gained a refusal over a page
  whose fence never closes, and the read one line above it still said `continue`: measured in
  review, a **non-UTF-8** page under `docs/` documenting a feature `nix/shipped.nix` does not probe
  left the gate at `ok` and **exit 0**, because the other pages kept the reconciled count non-empty.
  Same shape as the unreadable page `check-docs` dropped in silence eight lines above its own
  `FAIL CLOSED` comment. **The question that catches it: for every file a gate is meant to read, is
  the ANSWER over the tree the verdict names?** Both arms are one rule now, and the read guard is
  scoped rather than blanket - a PNG inside a `docs/**` glob is out of SCOPE, not unreadable, and a
  guard that failed on it is one somebody switches off. The test that mirrors the production file
  filter is what keeps those two apart; the first version of it reported `docs/assets/favicon.png`.
- **A lexer's declared divergence has to name BOTH ends of the thing it diverges on.**
  `markdown::opens` declared that an opening fence's indentation is unrestricted, for
  mkdocs-material's admonitions; `closes` diverges identically and said nothing, so a reviewer read
  it as a bug. It is not - a fence opened four columns in is closed four columns in - but the
  omission cost a review round. And the reason was overstated in the other direction: measured
  2026-09-05, `grep -rnE '^\s{4,}```' docs` matches NOTHING, so both divergences are for a shape
  mkdocs renders and this tree does not yet write. **The related loss is real and is not the one the
  limit list named:** a build instruction written as a four-column INDENTED code block is neither
  fenced nor inline, and the fenced reader dropped it silently. Changing the lexer is the wrong fix
  here, because an admonition body IS four columns in and treating it as code would blank every
  admonition `check-docs` reads links out of - so what closes it is a refusal keyed on the full
  instruction shape, read off the PROSE half, where an inline mention is already blanked as a code
  span. It fires on nothing in the tree, which is what a refusal over a shape nobody writes should
  do.
- **A citation that RESOLVES says nothing about the cited file's contents, and that is how four
  comments named `ci.yml` as holding things it never held** - a caller of the image smoke test, the
  command building the `shellcheck` list, the reason a floor of 100 is a floor. None of them was
  falsified by a change; they were false when written. `claims/remedies.rs` deliberately does not
  path-check a bare filename with no slash, because which of eight workflows a sentence meant would
  be a guess - and a path check would have passed anyway, since `ci.yml` exists. So the answer is
  the one #289 took for its printed remedies, applied to prose: **derive the file that holds the
  mechanism and compare it against what the sentence names.** `HOSTED` fails four ways, each
  measured by mutation - the wrong file named, the mechanism moved out of the tree, TWO files
  holding it (two copies to keep in step, and a sentence naming a list orients nobody), and nothing
  attributing it at all, which is the gate-over-silence direction its two siblings each got wrong
  first. **It is a REGISTERED attribution, and that is the limit:** a false pointer nobody has
  registered is invisible, exactly as an unregistered wording is invisible to `CONTRADICTED`. The
  general rule was costed in #289 and refused - a backticked file plus a backticked identifier in
  one sentence caught two of six, and missed the reachable one structurally, because a caller keeps
  the job NAME after the body moves. **The prose discipline that does generalise: name the anchor a
  reader can grep, not the file you believe holds it.**
- **A phrase rule cannot hold a sentence that was TRUE when it was written**, and that is the whole
  argument for the constant check. A published page said an adapter's `IMPERSONATION` was
  `NoPlaceForASubject` while the constant declared `PerSubjectCredential`; the sentence went false
  when a constant three commits away in another file changed, so no recorded wording could have
  forbidden it, and the API reference then republished the doc comment faithfully -
  **regeneration is not verification.** What holds it now RESOLVES rather than matches: for a
  sentence naming a constant by intra-doc link and a sibling variant of that constant's enum, the
  declaration is read out of the tree and the sentence has to name the variant it holds. **The
  instance was fixed by deleting the value from the prose, not by correcting it** - where a reader
  can be sent to the declaration, one copy beats two in step - so what keeps the check from passing
  over silence is a FLOOR: at least one doc comment in the tree must be read as stating a value
  correctly, or the verdict is about nothing. Measured when it landed: 6 resolvable pairs in the
  workspace, one of them stating a value, and one contradiction - the reported instance and no
  false positive. **What it does not reach:** a value the compiler resolves and a text scan does not
  (an alias, a `const fn`, a re-export), a description that gets the value wrong without naming a
  sibling variant, and a claim written across two sentences - the window is one sentence, because a
  window of the doc BLOCK reports `sutura-exec-bigquery`'s own module header, which states the value
  correctly and discusses the other variant fourteen lines down.
  **Doc comments are read directly now.** A doc comment used to reach the wording, task, recipe and
  path rules through its committed `docs/api/` page. No page is committed, so `guidance::DOC_COMMENTS`
  (`crates/*/src` and `dev/src`) feeds the `///` and `//!` lines of those files through
  `absences::prose` into `stale`, `CONTRADICTED`, `WITHDRAWN`, the task and recipe citations and the
  path citations. **`counts` and `hosts` do not read them**: a number or a host named in a doc comment
  is outside both. No wording, task, recipe or path rule treats a `//` line, a block comment or a
  string literal as a place a claim is made.
- **A `just` task cited in a printed Rust string is checked; a raw command line there is not.**
  The scope split is deliberate and was measured before it was taken. What judges a SENTENCE stays
  on prose files, because a rule table written in Rust holds the phrases it forbids and a scan over
  `.rs` would report the gate's own reasoning. What RESOLVES a citation - is this a recipe, is this
  a task - is answered against derived authorities and costs nothing on `.rs`, so `check-guidance`
  reads every published `.rs` file, production regions only, for a backtick span beginning `just `
  or `cargo xtask `. **Measured when it landed: 31 such citations in the workspace, and the check
  found one of them already broken on its first run** - `sutura-dev` printed `just dev-endpoint`
  while the recipe parser kept the `@` off a quiet header in the name, so the only authority for
  "is that a recipe" said no. That is the argument for it. What it does NOT hold: an interpolated
  task NAME, a citation with no backticks, a path, and the half that caught
  `github.com/telekom/sutura#243` in the first place - *an invocation span has to begin `just `*.
  That half stays a unit test in the module whose siblings establish the form, because this tree
  prints `nix run .#…` and shell fragments in backticks legitimately and the general rule would
  fire on correct advice. A citation rule widened past prose without a precision story becomes
  noise, and noise is how a gate gets disabled.
- **A derived number is only a control while a page still states it, and the count shape got that
  wrong.** Derive the value from the tree, then compare it against pages under a `mentioned_in`
  glob, and the check holds nothing when no page states the value. The count was in that state
  after the router rewrite carried the invariants table out of `AGENTS.md` and its `mentioned_in`
  list stayed behind. **A glob matching nothing was already a failure**; what is new is that a
  value no page states is a failure too, so the comparison cannot run over an empty set. Another
  silent-green mode is granularity: an entry counting FILES over a literal that can repeat inside
  one is right only by coincidence, which is why each entry declares files or occurrences rather
  than inheriting a default. A third is scope: an entry whose `mentioned_in` names one path rather
  than the shared doc/config glob only reads that file, so the exact registered wording restated
  anywhere else escapes it - measured as `check-guidance: ok` against a planted duplicate before
  the glob was widened. A fourth is the `stop_before` boundary a fixture-heavy file needs: it cuts
  text, not tokens, so a second occurrence of the same marker earlier in the file - inside a doc
  comment explaining the mechanism, say - truncates there instead. That one fails LOUD rather than
  silent, which is the design's own case for it: cutting to zero trips the zero-count floor and
  cutting mid-file trips the mismatch, so the wrong boundary is a red run, not a quiet one.
- **THE VERSION SHAPE WAS THAT SAME CHECK AND IS GONE, because it REQUIRED the copy it was
  guarding.** One pin, the compiler, compared against every page naming `rust-toolchain.toml`
  beside a version - so its vacuity arm demanded that some page state one, and for a while SIX
  pages named `rust-toolchain.toml` while not one carried a version, the success line saying
  `1 pin(s)` over a comparison with nothing in it. `versions` refuses a version written beside the name
  of anything this repo pins, wherever a comment or a page writes it, and a rule that refuses the
  copy cannot also require it. So the table went rather than widening, and the vacuity arm became a
  floor on the harvest: the check fails when it reads fewer names out of the manifests, or fewer
  comment lines out of the tree, than a working reader must - a name set that comes back empty
  refuses nothing and reads as a clean tree.
- **What that check does NOT reach, which is the half worth knowing before trusting a green run.**
  It keys on a pinned NAME next to the version, because over this tree a version-shaped token is
  usually not a version - an address, an RFC section, a timing, an API route - and refusing by
  shape reddens correct prose. So a version separated from its name by a clause escapes, and so
  does one with no name beside it at all. A bare `v<n>` is not read as a version either, and that
  is a MEASURED retreat rather than an oversight: a planted `the duckdb v1 route` was the one
  false positive the falsifier probes found, and dropping the shape cost a single refusal in the
  whole tree. What is exempt is exempt because something else already compares the copy, or
  because the version IS the content: `docs/crap.md`, where `check-crap` fails when the page stops
  naming the version `nix/crap.nix` pins and has its own test, and `docs/adr/**` plus `VENDOR.md`
  and the changelog, where a dated record and an upstream provenance are what the page is for.
  **A figure followed by a UNIT is not a version either** - `s`, `%`, `GB`, `core-hours` and the
  rest - because a measurement beside the name of the thing it was measured on is exactly the
  content this check protects, and no file holds a measurement. Measured, that retreat spares TWO
  lines in the whole tree, and both are inside `UNITS`' own doc comment - so it costs no refusal
  over any prose a person wrote. **A PRINTED FLOAT is not one either, and that retreat was a
  measured false positive of the check as it merged:** a round-trip artefact has no unit for the
  rule above to spare it by, and the token reader strips a possessive, so the name of the engine
  is adjacent in ordinary prose - *rather than duckdb's 0.30000000000000004* was refused as a
  version of a thing that has never had one. It is keyed on a field WIDER than an `f64` carries
  significant digits, because such a decimal was printed rather than chosen; the widest field any
  version in this workspace's lock carries is five digits. **A SHORT decimal beside a pinned name
  is still refused and that is deliberate** - a rendered `0.3` and a version `0.3` are the same
  bytes, no text rule separates them, and the remedy is a word between the two or a unit after the
  figure. Both halves are pinned by a test, so widening either one is a red rather than a hole.
  **And the harvest reaches NAMES, not every spelling of a pinned thing:** it reads
  dependency keys, flake inputs, `apps.<name>`, pixi dependency tables, compose image names and
  the `nix/` module basenames, so **a tool named only as a nix CHECK is outside all six** -
  `checks.nextest` is not `apps.nextest`, and nine transcriptions of nextest's version survived
  the branch's first sweep until they were removed by hand. **So the gate is a ratchet, not a
  proof that no copy is left**, and a green run means no copy the harvest can SEE.
  **One uncompared claim has FOUR carriers, and only the first is refusable by a text scan:**
  the version itself, the qualifier *the pinned X*, the TENSE - `reads` asserts a standing
  property where the measurement was one observation - and *at the resolved version*. Each
  says *this is true of what is pinned now* and nothing compares any of them, so removing
  only the digits moves the claim rather than settling it. Keep a currency claim in any of
  the four shapes only where a measurement was taken against what is pinned NOW; otherwise
  state what was observed, and date it.
  **The trailing tag on a SHA-pinned action is out of scope by OWNER DECISION - dependabot
  maintains its own tags - and nobody here reproduced what dependabot writes.** It is implemented
  structurally, by a `#` breaking adjacency rather than by a list of those lines, so the exclusion
  is broader than the ruling: a version whose neighbouring token is ENTIRELY punctuation is
  spared, dependabot's or not. Punctuation ATTACHED to a name spares nothing, because the token
  reader strips it off the name too - a COMMA between a pinned name and a version leaves it
  refused, and only a neighbour that reduces to nothing (a table pipe, a `#`) breaks adjacency.
- **The gate that fails a false claim carried one, and the reason generalises.** Its scope is prose
  files, so it never read its own source: the *remedy* a claim prints - the sentence handed to a
  reader as the correction - said a transport surface was absent for as long as it took a person to
  notice, invisible to every gate in the repository including itself. Three properties of a remedy
  are mechanical now: it may not repeat a wording any live claim forbids, every repo path it cites
  must resolve, and every task it cites must exist. **The sentence itself still is not** - a remedy
  is prose and nothing derives it, so a wording nobody has registered is held by review. The
  transferable part: when a mechanism's own data is prose, ask what reads THAT, and expect the
  answer to be nothing.
- **A gate that scans a language must lex it, and the failure mode is INVENTING as well as losing.**
  `check-workflows` counted `{` and `}` over `flake.nix`'s raw text to answer "which checks exist".
  Three shapes broke it at once, and two of them were in the tree for months: a brace inside a `#`
  comment (comments were skipped for names and counted for depth, so one sentence quoting the
  block's own header shifted every line below it), a brace inside an indented `''...''` string (a
  tier's body is shell, so `port=` and `realm=` were reported as declared checks), and a `let`
  binding inside a check's value (`let` opens no brace, so seven bindings read as outputs). The
  invented half is the worse one: a caller cannot tell a fabricated name from a real one, and the
  report came out as eighteen workflow references to outputs "that do not exist" rather than as a
  broken parse. **`check-newtype-leaks` had this right first** - it blanks comments and string
  interiors before matching, and says so, because three doc comments in the tree state *there is
  deliberately no `Deref`*. So the pattern to copy is that one. Two rules fell out: blank the
  non-code half before counting anything, and make an unclosed block an ERROR rather than an answer.
- **A gate's SELF-EXCLUSION fails OPEN, and a predicate one granularity too coarse turns a
  sentence into evidence. Both were in one gate, and both were measured.** `check-examples`
  excluded the single path `xtask/src/examples.rs` from its own scan, so its fixtures could not
  satisfy it - and `mv xtask/src/examples.rs xtask/src/examples/mod.rs` still compiles, silently
  re-admits them, and moves nothing in the verdict but a file count. The 1000-line cap drives that
  move routinely, which makes a path constant there a trap rather than a rule. So the exclusion is
  DERIVED from the crate's own manifest directory, widened to the crate because no gate's test runs
  a deployment example, and it fails closed when it removed nothing: *an exclusion that matches
  nothing is a broken scan*, the `mentioned_in`-glob rule one shape over. The coarse half:
  "is this file test code" was `text.contains("#[test]")`, so the PRODUCTION half of any `src/*.rs`
  carrying a unit-test module was passing evidence, and five files in this tree were test code by
  that substring and by nothing else - the sharpest a module doc reading *"a file that adds no
  `#[test]`"*, classified as test code because the sentence contains the string. The claim is about
  a LINE and `causality::regions::scope` already answers per line. **Ask what granularity a
  predicate answers at, and whether it is the granularity the claim is made at** - and expect the
  verdict to hide the difference, because this one stated the SCAN's size (`one of 223 test
  file(s)`) where the evidence was 16 files for one variant and exactly 1 for the other.
- **"Does a run here reach this line" has THREE parts a per-line rule gets wrong separately**, all
  three measured in `check-examples` at exit 0 after the first two levels were already built
  (`telekom/sutura#400`). (1) The region must come from the attribute **BLOCK**, not from the
  declaring attribute: `#[ignore]` is legal above `#[test]`, so a region anchored at `#[test]` left
  the `#[ignore = ".."]` line one line above itself and a path named in the ignore's own REASON
  STRING counted as a reach from a running test - rustfmt-stable, so nothing else moved it.
  (2) "A run here" has a **scope**, and it is `[workspace] members`: vendored source that
  `[workspace] exclude` keeps out of every venue still carries `#[test]`s, and a variant whose only
  reach was `vendor/mimalloc_rust/src/lib.rs:73` passed. (3) A run-deciding attribute the scan
  cannot evaluate - any `#[cfg(..)]` but the exact `#[cfg(test)]`, any `#[cfg_attr(..)]` - read as
  running. **And the obvious remedy for (3) is wrong:** routing it to the gate's existing
  fail-closed *unresolvable* arm turns the gate RED on the healthy tree, because eight cells in this
  workspace are legitimately written under `#[cfg(feature = "bigquery")]` or its negation. Fail
  closed for the **claim** instead - the cell is not evidence, and a variant whose only reach sits
  in one fails on the variant - and the same attribute over a `mod` CONTAINING the cell is still
  invisible. Transferable: when a rule is fail-closed, ask whether it fails closed on the *file* or
  on the *claim*, because only the second one survives contact with a legitimate tree.
- **Two counting guards, and each has an escape the other cannot see - measured as a pair.**
  `check-examples` now compares (a) every path git publishes against the verdict each one got and
  (b) the corpus's own length against its scan loop's counter. Both were needed: a silent
  `continue` over 8 of 1170 paths gave `gave a verdict to 1162 of the 1170` with (a) on and
  **exit 0 with the sentence still claiming all 1170** with (a) off; a `.take(60)` on the evidence
  loop over 250 corpus files gave `looked at 60 of the 250` with (b) on and **exit 0** with (b)
  off, and no other arm saw it because both variants' evidence sat inside the first 60. The third
  instrument is the one a pair of counts cannot replace: a **set of names**, the manifest's member
  list against the members the scan reached, which is what catches a SCOPE predicate that stopped
  matching - `is_rust` narrowed to `lib.rs` leaves both counts equal and names two barren members.
  See `telekom/sutura#414` for the class.
- **`nix eval` is the authority for a flake's outputs and cannot be the mechanism here.** Weighed
  and rejected once, so it does not need weighing again: `check-workflows` runs inside
  `checks.hygiene`, a derivation with no nix and no network, and evaluating `checks` needs the
  flake's inputs. The authority is unreachable exactly where the check runs.
- **A count in prose is only as good as the command beside it.** An anchored
  `grep -c '^#\[test\]$'` answers zero for tests in an indented inline `mod tests`. One figure in
  this repo was wrong six times. Write the command and the date, or delete the number.
- **A READOUT under a comment claiming it is an assertion, which is the cheapest version of this
  whole class.** Both of the cross link check's steps ended in `file <path>`, and the older one
  said so: *"Proves the arch, not just the exit code."* It proves neither. Measured: `file` on a
  path that does not exist prints ``cannot open`` and **exits 0**, and nothing compared its answer
  to the triple - so a renamed or missing executable was green, and the feature-probe step reads
  that name out of a manifest. `nix/assert-linked.sh` asserts the two things the sentence claimed
  and names the one it still does not (the libc half, unmeasured, so a musl target linked
  dynamically passes). **The transferable question:** for every command a step runs for its side
  effect, ask what its EXIT CODE is a function of. `file`, `echo`, `grep -c` and any `| head` answer zero on
  inputs a reader would call a failure.
- **A SHAPE LIST is the wrong shape of answer, and the floor and the needle are two rules.** The
  rule that a `run:` block looping over the shipped set must refuse an empty one keyed on a line
  beginning `for ` and naming the variable. Three defects, all measured in one review: a guard
  existing only in a COMMENT satisfied it, because the loop search blanked comments and the guard
  search read the raw body - the comment-versus-code split for the third time in one session, and
  the sibling that already did it right was two functions up, every time; `guarded == 0` printed
  *0 step(s) loop over $BINARIES, each refusing an empty one* and passed, the empty-scan defect
  inside the fix for empty-scan defects; and an unguarded `while read -r bin; do ... done <<<
  "$BINARIES"` was INVISIBLE, same variable spelled identically, an empty here-string feeding zero
  lines. The needle is the VARIABLE now - a block that names it, other than in a refusal, reads the
  set - which was measured first: *reads the set* and *loops over the set* select the same eight
  blocks in this tree, so the widening cost nothing. **Neither half substitutes for the other:** the
  floor alone still counted a `while read` step among the eight, and the needle alone still
  permitted a verdict over zero steps. What the widening cannot reach is a read laundered into a
  helper that inherits the variable from the step `env:`, which at least moves the code somewhere
  `just lint-workflows` looks.
- **A PREDICATE'S `false` BRANCH IS A BUCKET, and this one dropped its input on the floor.** The
  same gate's literal rule asked *is this a literal set* and skipped everything that said no - so a
  value it could not compare was neither compared nor reported, and the only thing that could move
  was the printed count. **Four shapes, each mutated one at a time into a clean tree and measured
  against the gate as it stood** (2026-09-06, #329), and the interesting part is that the count
  said something different about each: a null `default:` under an action's `binaries:` input and a
  literal replaced by `${{ env.SHIPPED }}` each printed **`ok - 3 literal(s)` at exit 0** where 4
  is right; a `with:` passing the key with nothing under it printed **`ok - 4` at exit 0**, the
  declaration invisible rather than subtracted, so even the count did not move; and a null
  `BINARIES:` in a workflow `env` was **red at exit 1 - from the sibling LOOP rule**, while the
  literal rule went on dropping it in silence behind that verdict. **So a moving count is the
  LOUDEST of the four failure modes, not the quiet one.** The expression shape is the one no
  empty-set rule could ever have caught, being empty nowhere. The answer is a classification
  rather than a predicate: a set (compared, and **ZERO NAMES IS A SET**, so a null disagrees with
  `nix/shipped.nix` through the comparison that was already there), a reference naming this same
  set (named in the verdict), or a refusal. **Two transferable halves.** *For every predicate a
  scan filters on, ask what happens to the inputs it rejects* - if the answer is nothing, then a
  count is the only witness there is, and a shape that was never counted does not even move that.
  And **a refusing arm has to be preceded by a lexer**: the refusal fails the gate, and
  `BINARIES: "sutura sutura-serve"` and a trailing `# comment` are legal YAML for this set, so a
  quote and a comment come off before the classification - or the gate reddens a correct tree and
  gets disabled. **The rows are still not a floor**, so the verdict names TWO numbers from two
  places - the files the finder found and the files the walk read - and the second is a LIST of
  names, because a count can be satisfied by assigning the first one to it.
- **THAT PAIR THEN FAILED TWICE, AND BOTH ARE THE SAME MISTAKE: A WITNESS WRITTEN BEFORE THE WORK
  IT ATTESTS TO.** Found by mutating the fix, not the original. (1) The name was pushed to the
  *inspected* list BEFORE and independently of the parse, so a `continue` between the two - one
  line, `if name.contains("/actions/") { continue; }` - left BOTH composite actions unread while
  the verdict still read `ok - 2 literal(s) across 12 file(s)`, exit 0, whole suite green. The list
  was complete because it was populated unconditionally: it witnessed that a file had been OFFERED
  to the walk, never that anything was read out of it. The name went in *after* the parse returned
  - **which bought that mutation and not its class**; see the next entry for what it cost. (2) Its only floor over the result was `literals >= 2` on a tree that has 4, so losing half
  sat INSIDE the assertion - *at least one row defends nothing about WHICH row* for the third time
  in this file, in a gate whose own sibling doc states that rule. The test pins the exact
  `file:line` of every literal and every reference now. **The transferable pair of questions: does
  the witness get written before or after the work, and what does the floor let you lose without
  moving?**
- **AND THE CONSUMER OF A CLASSIFICATION IS A SECOND PLACE THE SAME DEFECT LIVES.** All seven tests
  the fix added asserted on the classifier; nothing asserted on the function that turns a
  classification into a mismatch, a row and an exit code. Measured: one match arm,
  `Carried::Set(names) if names.is_empty() => {}`, restored the pre-fix silent green **byte for
  byte** - `ok - 3 literal(s)`, exit 0 - with all 878 tests passing. A mutation table is only worth
  the layer it was applied at: *an empty set is skipped again* was red at the classifier and
  invisible three lines further on, where the exit code is actually decided. **Ask which function
  the exit code comes out of, and test THAT one.**
- **The same review's three cheaper findings, kept because each is a shape rather than an
  instance.** A file the FINDER drops never reaches the walk, so `inspected == files.keys()` holds
  trivially over it: a non-UTF-8 action gave `ok - 3 literal(s) across 11 file(s)`, exit 0, and the
  sibling loop rule's `8 step(s)` quietly became `7` - the unreadable-input shape this file already
  records twice, now fail-closed at the read, with *absent* and *unreadable* told apart because an
  action legitimately has only one of `action.yml` / `action.yaml`. **A reference still lets the
  count drop** (`${{ steps.x.outputs.binaries }}` for a literal is `ok - 3`, exit 0) and no gate
  can resolve one, so that is held by a test pinning every row rather than by a rule that would
  redden a correct tree. And ONE YAML null was read THREE ways - `""` as the empty set, `null` as a
  binary named *null*, `~` as a refusal - which is what a value-shaped `const` list is for.
- **THE ORDERING FIX WAS THE WRONG KIND OF FIX, AND THE THIRD ROUND ON ONE PAIR IS THE LESSON.**
  *After the parse returns* is a statement ORDER, so the push is still an independent statement: a
  skip that carries it walks through in two lines - `walk.inspected.push(name); continue;` -
  measured back at `ok - 2 literal(s) across 12 file(s)`, exit 0. What buys the CLASS is a **data
  dependency**: collect once with a `map` over the caller's whole list and derive both halves from
  that collection, so a name cannot enter the witness without a `Vec<Spelled>` behind it and a
  `filter` drops a file out of both sides. **A fix that closes a mutation without closing its class
  is this repository's single most repeated defect** - `github.com/telekom/sutura#414` collects
  four more instances - and *make the mutation impossible to write* is the only version of it that
  survives a second review.
- **AND THE MODEL EVERYONE REACHES FOR - `read` AGAINST `offered` - DOES NOT COVER A NARROWED
  DISCOVERY.** `guidance::pages` counts both off the SAME `files` slice, so it holds a narrowed
  LOOP and nothing else. Measured on the shipped-set gate with `chmod 000 .github/actions`:
  `ok - 4 step(s)` from the sibling loop rule and `ok - 2 literal(s) across 8 file(s)` from this
  one, exit 0 - **the denominator moved with the numerator**, so the verdict agreed with itself
  over a tree it never looked at, and the two composite actions #111 was about left the scan in
  silence. The cause was `if let Ok(entries) = read_dir(..)` plus `.flatten()` on the `ReadDir`:
  two silent drops in the DOOR into the tree, one level below every count. **Ask which arm
  DISCOVERS the subject, and read that one before believing any pair of numbers above it.** The
  same shape was live one level below, in `repo.rs`' shared walkers, and **the remedy was made
  there rather than per gate**: every door returns a `Census` and the walk RECORDS what it could
  not reach instead of returning a shorter list. Measured on this branch with `chmod 000 docs/adr`
  - the directory holding the ADR this gate's own remedies cite - `check-shipped-binaries` and
  `check-docs` both refuse at exit 1 naming `docs/adr`. **That is not this change's delta**: the
  same seal against the PR's base, `70d5665f`, already refuses byte-for-byte identically, because
  neither `xtask/src/docs.rs` nor `xtask/src/shipped/documented.rs` is touched here - both gates
  route through the same `repo::collect_files(...).into_listing(...)` this fix changed, and were
  already fail-closed on it before this branch existed.
- **A FLOOR COMPUTED INSIDE THE THING IT POLICES IS NOT A FLOOR.** The same gate grew a substring
  sighting of its key, subtracted from the lines its parser accounted for, so a spelling the
  parser does not recognise is a verdict rather than a silence - which is what reached
  `- binaries: sutura-serve sutura extra`, a shipped set in the wrong order with a third name in
  it that was neither compared, reported **nor counted**, and therefore out of reach of the row
  floor too: the verdict was byte-identical to a clean tree's at exit 0. The first version
  computed that subtraction INSIDE the parse function, and a mutation handing that function an
  empty result took the floor away with it - back to `ok - 2 literal(s) across 12 file(s)`, exit
  0. Moving the subtraction to the CALL SITE, off the same `text`, is what made it survive.
  **A floor has to be reachable without the code it polices.** Its price is that the sighting must
  be measured against the real tree first: a bare `contains` would have reddened seven prose
  mentions of the word under `.github`, and a gate that reddens a correct tree gets disabled.
- **A `bool` FIELD AND A `matches!` ARE WHERE A NEW STATE ARRIVES ALREADY EXEMPT.** Two arms of the
  same fix, both held by the compiler rather than by a test: an open block's body became an
  `enum { Nothing, Deeper }` so its closing decision is an exhaustive `match`, and the
  classification gained a fourth class so an input declaring the set and no default is a refusal
  instead of a `None` - the one place #329's symptom survived its own fix, and a *named row* was
  measured saying WHICH while still letting the release path lose a comparison at exit 0. Proof, rather than an assertion: adding a fifth class gives
  `error[E0004]: non-exhaustive patterns` in **both** consumers, and collapsing the fourth back
  into the empty set gives `error: variant ... is never constructed` under `-D warnings`.
  **A `_ =>` arm on an *is this comparable* decision is the same defect as the predicate that
  preceded it.**
- **A GATE THAT RETURNS ON ITS FIRST BROKEN RULE REPORTS HALF OF WHAT IT KNOWS.** Same gate, and it
  is `max-lines`' finding a few bullets up arriving in a second place. With one file spelling the
  shipped set empty and another drifted, only the loop rule printed - exit code right, the drift
  invisible until the first was fixed, one round trip per rule. The rules are collected into a
  `Vec` of an enum and all of them printed before any of them returns; the enum's `match` is
  exhaustive, so a rule added later cannot arrive silent.
- **A single unreadable input dropped in silence, twice more, and the floor did not save it.** Two
  new gates read every workflow with `.ok()` / `else continue` and failed closed only when EVERY
  file was unreadable - so one dropped file was a gating job classified by nothing, or a
  `vars.*` read never compared. Third instance of the shape in this file; the sibling that had it
  right was `hook_coverage`'s own log read. **The question that catches it stays the same:** for
  every file a gate is meant to read, is the ANSWER over the tree the verdict names?
- **A gate that knows two numbers and prints one, again.** `max-lines`' inert-exemption block
  returned before the violations report, so one stale `[warn]` entry left a 1200-line file
  unnamed - the exit code right, the report half of what the gate knew, and a round trip spent.
- **A refusal that is weaker than the claim it defends, and the tell is a quantifier.** The same
  step refuses an EMPTY probe manifest, which reads as *a probe cannot silently disappear* and is
  not that claim: with a second binary declaring a probe, deleting the first one's leaves the
  manifest non-empty and the job green. *At least one row* defends nothing about WHICH row. What
  closes it is a second declaration that must agree - here `cargo xtask check-shipped-binaries`
  reconciling `nix/shipped.nix`'s `probeFeatures` against the `cargo build --features` a page
  documents, failing closed when no page documents one at all.
- **A verdict's rules can hold its SPELLING while nothing holds its TRANSITION, and the second is
  usually what the sentence beside it promises.** `check-venues`' `unrun` arrived with three rules -
  the word is in the vocabulary, a `not built` venue may not claim it, the venue's section must use
  it - and all three read the page. Nothing read whether a run had happened, so *the change that
  carries the first green run moves this cell* was, still, a sentence nothing read. The failure is
  silent and permanent: wire the leg into a job, watch it go green on every push, and the page goes
  on telling its next reader that nothing has run it with every gate green. **The question to ask
  of any state token: what reads the thing that makes it STOP being true?** Here the answer was in
  reach - a workflow invoking the venue's `Reached by` task - and the rule that closed it is
  deliberately one-sided, because an invocation is not a green run and the authority for *did this
  pass* is unreachable from the sandbox the gate runs in. A one-sided rule that names its side is
  worth more than a two-sided one nobody can implement.
- **THE FIX THAT READS A COMMAND READ A SEPARATOR INSIDE SOMEBODY'S QUOTES, and the guard on the
  claim it defends was a substring of free prose.** Same gate, one round later; both measured on the
  merged tree with `ci.yml` and the page restored after each. (1) The invocation scan split each raw
  line on `&&`, `;`, `|`, `(`, a backtick and seven more, so a `just <task>` written inside a quoted
  `echo` began a command: five prose shapes moved the resolved count 18 → 19, which REFUSES the
  honest `unrun` cell and instructs `wired`. It tracks quoting now, and a bare backtick is prose
  here deliberately - `shellcheck` refuses the legacy substitution (SC2006), while a backticked task
  in a YAML `name:` is ordinary writing. **What says a narrowing lost nothing is the SET, not the
  count**: 18 both ways here, and the same 18 names. (2) The predicate refusing `yes` for leg 2
  matched the substring `nowhere` in a free-prose cell - spell it `not anywhere yet`, point
  `Reached by` at a real CI-invoked lint, and the page published `yes` at exit 0. A closed
  vocabulary is what the claims cells already had. **What a vocabulary cannot reach, which is why
  the page still names this as review's:** it holds that a cell MEANS something, never that it is
  true, so `in process, every run` on a venue that runs nowhere passes. **And the issue reporting
  both over-reported one**: a trailing `#` comment was named as a third shape and is not one, in
  four spellings - `#` is in no separator list, so the comment stays glued to what precedes it.
- **A property held for ONE path while the job places several, and the sentence beside it said
  *the* credential.** The same gate built *placed and removed* from the single path
  `GOOGLE_APPLICATION_CREDENTIALS` names, so a second key document written under `$RUNNER_TEMP` and
  never deleted read as clean - exit 0, byte-identical to the run where every copy is removed. **A
  QUANTIFIER is a claim**: *the* credential and *every copy of a secret* are different properties,
  and the record asked for the second. And **a whole-string form is not an argument list**:
  `rm -f "<a>" "<b>"` contains the literal `rm -f "<b>"` for no `<b>` but the first, so the form
  that missed two paths would also have FAILED a job removing three correctly.
- **`just ship-check` is DIFF-SCOPED, and its green used to say nothing about that.** `prek` filters
  every hook by the changed file set - which is what makes it fast enough to run before a push, and
  is correct behaviour. Measured on a branch whose diff was one workflow file and one README: five
  of ten commit-stage hooks printed `(no files to check)Skipped` - no format check, no clippy, no
  `cargo check`, no shellcheck - and the last line still said `green`. Both numbers were available
  and neither was printed. `cargo xtask hook-coverage` now prints them, and the recipe's own last
  line points at them. **The half nobody would have guessed, measured on the pinned prek:** a hook
  silenced with `PREK_SKIP` / `SKIP` prints **no row at all** rather than a skipped one, so a
  verdict computed from the rows would report *8 of 8 ran* over a run with two gates switched off.
  The denominator is derived from `.pre-commit-config.yaml`, and a declared hook with no row is a
  FAILED verdict. **What no filter reaches:** the shell inside `.github/actions/*/action.yml` -
  `zizmor` reads it for injection hazards (template expansion, `GITHUB_ENV` writes), not for shell
  correctness, `actionlint` cannot read a composite action at the pinned version, and a `run:` block
  is not a `.sh` file. `just lint-actions` reads it for shell correctness, and `just lint-workflows`
  runs the same `nix/lint-action-shell.sh`; `ship-check` runs `nix/lint-action-shell.sh` when the
  diff touches one rather than reporting the gap.
- **THE SAME GATE THEN REPORTED A FALSE FULL HOUSE THREE WAYS, and the transferable part is that a
  STATUS COLUMN IS NOT AN OBSERVATION.** All three were found in one review of the fix above, and
  each produced output a reader could not tell from a real run. (1) The loop was over the logs it
  was HANDED, so a stage with no `--log` was neither measured nor mentioned: `hook-coverage --since
  HEAD` printed `ok` having read no prek output at all - *cannot say which* was closed and *cannot
  look at all* was open, one level up from where the same shape had just been fixed. The stage
  denominator is derived from the config now, in both directions, so an unclassified stage is a
  refusal too. (2) `Dry Run` mapped to *inspected this diff*: both stage logs captured with
  `prek run --dry-run` printed `pre-commit - 8 of 10 declared hook(s) ran`, `pre-push - 4 of 4`,
  every surface covered and `ok`, exit 0 - **character for character** the lines the real run
  printed, with nothing having executed. And the only end-to-end fixture for the counting rule was
  itself a `--dry-run` capture under a doc comment calling it a real run. (3) **Several declared
  hooks print `Passed` after deciding not to run** - both of the two on push - because a
  self-skip on a missing tool exits 0. Measured with the `shellcheck` entry verbatim and `nix` off
  `PATH`: notice printed, exit 0. So on any host without nix the verdict was a green run over hooks
  that announced their own abstention.
  **Reading the notice cannot be the mechanism, and that is the measured part:** the pinned prek prints
  a PASSING hook's own output nowhere - verified on a one-hook repository, `Passed` and nothing
  else - and it appears only under `verbose: true`, which would also dump the whole test suite's
  output on every run. So the authority is the shell that DECIDES plus this host's `PATH`, read out
  of the hook's `entry:` and `nix/run-gate.sh`'s `case` arm rather than listed in the gate. **Its
  limit: the `PATH` probed is xtask's own**, which is prek's only because `ship-check` runs both -
  handed a log from another host, it answers about the wrong machine.
- **A green CI leg is not a gate, and only three contexts here are.** Read against the API on
  2026-12-18: `repos/telekom/sutura/rules/branches/main` returns six rules, every one
  `ruleset_source_type: Repository` from ruleset 21290172, and its `required_status_checks` hold
  exactly `ci`, `ci-aggregate` and `pr-title` - the three `devco/required-contexts` lists. Classic
  branch protection is absent (`404 Branch not protected`) and the second repository ruleset
  ("main: human review") is `disabled`. So the four `cross / link (<triple>)` legs, `docs.yml`'s
  `verify`, `security-audit.yml`'s `audit` and `crap-comment` **are required by nothing**; the
  link legs reach a merge only through `ci-aggregate`'s `needs: [qa]` (`qa.yml`'s
  `integration-verdict` needs `cross`), and the other three gate no merge at all. Everything routed through the `ci` job IS
  gated, which is how a step added there is genuinely gating. A step moved OUT of `ci` loses that:
  `causality`, `postgres-linked-driver` (#1280) and `shipped-features` (#1696) are gated only
  because `ci-aggregate` requires them wherever `ci`'s own classification selects them, which
  `xtask/src/affected/moved_jobs_aggregate.rs` and the `aggregate_inputs` table hold.
  `devco/required-contexts` is the record and `check-workflows` holds it against the jobs: a
  required context nothing reports fails the gate, because that state is a permanently pending
  merge rather than an ungated leg. **The organisation-level caveat is resolved, and the endpoint is
  the point:** `repos/<owner>/<repo>/rules/branches/<branch>` returns the EFFECTIVE rules - every
  ruleset that applies, at whatever level - and needs only repository read, where
  `orgs/<org>/rulesets` needs `admin:org`. What is left unknown is narrower and is not about this
  branch: an organisation ruleset that does not apply here today. **The record dates a read and
  nothing re-reads it:** the gate holds only that the record and the tree agree, never that the
  record is true, because no gate can reach the API from `checks.hygiene`. Re-read and move the date
  when the ruleset changes.
  **Two ways the record itself over-reached, both prose and both found in review:** *has never
  blocked a merge* is a claim about the PAST that a ruleset's representation does not carry - and
  the legs reported different context strings before they were renamed, so the earlier names are
  exactly what cannot be checked - and *the merge queue takes its signal from that same context* is
  GitHub's documented behaviour rather than a read, since the `merge_queue` rule's own parameters
  are sizes, grouping, merge method and a timeout, with no status-check list. **A dated
  present-tense sentence is the strongest form available here.** And the reader cannot spell the
  contexts the record is ABOUT: a matrix leg reports `<job> (<value>)` and a reusable-workflow call
  `<caller> / <job> (<value>)`, which no `jobs:` key spells - so requiring one printed *no job
  reports it*, which was false about the one remedy that file discusses. Such an entry is refused
  with that sentence now, pointing at the aggregating job whose plain context IS checkable.
- **THE SUBJECT THAT LANDS IS THE PULL-REQUEST TITLE, and no local hook sees it - #935.** The queue
  squashes and composes `main`'s subject from the title, so `commit-msg` judged every commit except
  the one that becomes history: six of the last hundred landed subjects are outside the vocabulary
  `xtask/src/commit_msg.rs` declares (`batch:` ×3, `batch C:`, `spike(`, and one with no type).
  The title is judged by the required `pr-title` context (`.github/workflows/pr-title.yml`), which
  fires on `edited` so a rename alone re-judges (#1249) and on `merge_group` so the queue never
  waits on it; it fetches the live title, never the frozen payload. Its `grep -E` is held to
  `commit_msg::check_shape` by `pr_title::tests::the_workflow_regex_agrees_with_the_rule`, which
  runs the step body under a fake `gh`; `obligations::pr_title_check` holds both triggers.
  **Limits:** length is not judged (69 of those hundred subjects exceed the commit-msg limit), and
  the agreement is over a corpus - non-ASCII whitespace is outside it.
- **A COLLISION RULE ONLY REACHES THE NAMES IT CAN READ - #937.** `check-guidance` refuses two ADR
  files claiming one ordinal, and the merge queue's own `hygiene` build is where that fires, because
  only the merged tree holds both files. What got past it was a NAMING: a bare `0037.md` planted in
  that directory beside a `0037-a-real-record.md` read as *not judged* and the sweep printed `ok`
  over a real collision, measured on `d5d0448e`. The name is refused now. A reserved-number comment
  is not a mechanism - it cannot see an unpushed branch, and three ordinals were claimed twice while
  it was the only thing behind them. So the ordinals are FROZEN (`xtask/src/adr.rs`) and a new
  record is `just new-adr <slug>`, named by its UTC second; the same rule refuses a new ordinal.
  **Limit:** two branches minting in one second still collide, and that is still the queue's catch.
- **`nix` is the only pin for a tool whose version changes what it reports.** `check-pins` fails if
  a tool appears in both nix and pixi, because two pins are one pin nobody trusts.
- **`check-gate-classification` holds an argument, and stops short of the inputs it argues about.**
  `Kind::Hygiene` carries a `Reads`, so the compiler makes every gate in the sweep say whether a
  `docs/*.md`-only diff can reach what it reads, and the gate fails unless the implementation plan's
  two tables are exactly those two groups - in both directions. What it cannot see is a gate whose
  INPUTS grow into `docs/` while its `Reads` still says `Code`: that is how `check-crap` sat in the
  code group while reading `docs/crap.md` for the `cargo-crap` version. **The reason it gates the
  classification rather than the sweep's size:** a count goes green the moment a new gate is added,
  including one added without being classified, so it holds a number while the sentence the number
  serves rots.
- **A TEST NAME is the cheapest place for this whole class to hide, and the golden suite carried
  one.** `reformatting_a_document_does_not_move_the_digest` loaded ONE directory twice and compared
  the two digests. Reformatting is a claim about two DIFFERENT inputs, so what it held was repeat-load
  determinism - and it would pass for an adapter that hashed raw source bytes, which is the one shape
  the claim rules out. Measured: with `Description::parse`'s trim removed, and again with the
  frontmatter splitter handing the WHOLE document to the description, that cell stays green while the
  new test comparing two differently-laid-out catalogs through the parser goes red. **The question
  that catches it: does the test have TWO inputs, when the property is about two inputs?** Whatever
  the name says, `assert_eq!(f(x), f(x))` is a determinism check.
- **A COMPARATOR built on a display form erases what it was comparing, and it reached a live venue.**
  Both differential legs compared cells through `Value::render`, so `Null` and the text `"null"`
  compared equal, and so did `Integer(1)` and the text `"1"` - and the BigQuery acceptance leg held a
  COPY of that function, so the rows it compares against a real dataset had the same hole. Two
  transferable parts. **A canonical DISPLAY form is not an equality**: `render` exists so an anchor is
  compared the same way everywhere, and reusing it for *are these two answers the same* throws away
  the variant. And **a comparison policy copied into a second consumer is a control that will diverge
  or be wrong twice**; `sutura_domain::warehouse::agreement` is the one policy now, with its own tests
  and one mutation per property it holds. Its own limit is written at the feature switch: nothing
  asserts a shipped artefact leaves the feature off, because `checks.shipped-features` reads crate
  NAMES and the feature adds none.
- **A gate that COMPILES a test runs nothing, and that hid a whole test CATEGORY.**
  `check-default-features` covers the shipped lane with `cargo check --all-targets` and
  `cargo clippy --all-targets`, both of which stop at metadata, while every venue that RUNS a test -
  `just test`, `just serve-e2e`, `just mcp-e2e`, `just declared-source`, the `nextest` nix check -
  passes `--all-features`. So a `#[cfg(not(feature = ..))]` test was compiled by the first and
  excluded by the second: it read as coverage in a diff and held nothing, and a refusal that stopped
  refusing would have been caught nowhere. **Measured by differencing the two test lists**
  (2026-09-04, `cargo nextest list --workspace` against the same with `--all-features`): 1718 and
  1813 tests, 2 in the first and not the second, 97 the other way round.
  `check-default-feature-tests` runs that lane now,
  in `just gates` and in CI, one invocation per shipped package, and `--no-tests fail` makes an empty
  selection red instead of green. **The transferable half: a lane that only compiles is not a lane
  that covers, and the difference of the two lists is what says whether the hole is a pair or a
  category.**
- **Replacing a `contains` with "a real lexer" means picking the reader by the file's COMMENT
  SYNTAX, and the obvious one is Rust-only.** `serde_parse::scan::code_lines` was named twice as the
  fix for a `contains`-based wiring test - it is a real lexer, of **Rust**: `//`, `/* */`, char
  literals, multi-line string interiors blanked and single-line ones kept. Measured on the two lines
  the test had to reject (2026-09-05): `#  run: nix run .#default-feature-tests` and
  `# cargo run -q -p xtask -- check-default-feature-tests` both survive it **verbatim**, so a fix
  built on it keeps the false green it was chosen to close. For `#`-commented files three readers
  exist already: `workflows::collect` for workflow YAML (`a_comment_is_not_a_reference` holds it
  to skipping a `#` line), `tasks::recipe_body` for a justfile recipe, `warm_start::live_lines`
  for nix.
  **And the limit every one of them shares, `code_lines` included:** they are comment-stripped LINE
  scans, so a needle inside a single-line string on a line that IS live is still a live anchor. What
  they buy is that a commented-OUT line is not one - which is the whole property a wiring assertion
  needs, and nothing more.

**A PATH WITH NO KEY IN IT IS ONE PATH FOR EVERY CHECKOUT ON THE MACHINE, and the failure is a
confident wrong verdict rather than an error.** `telekom/sutura#405` collected six collisions
measured in one day; the transferable part is the shape of the argument that hid the live one.
`sutura-conformance` renamed its corpus onto `<temp_dir>/sutura-conformance/<table>.csv` and the
comment beside it said *the bytes are identical either side of the rename* - **true per tree, false
per machine**. Reproduced 2026-09-07 with two worktrees, each running its own `on_disk`, one row
differing by one cent: the `DuckDB` binding failed two cases as CONTENT faults naming this
repository's own corpus, while the run that overwrote the file was green. The window is wide because
`attach_csv` builds a VIEW over `read_csv_auto`, so the bytes are read at QUERY time and the view
holds only the path.

Three things worth carrying:

- **The default is under the worktree, not keyed under a shared root.** `Scope::state_dir()` needs no
  key because the tree IS the key. `Scope::scratch(purpose)` exists for one reason - a unix socket
  path caps around 100 bytes, so a server cannot sit under a deep worktree - and it is a NAME rather
  than an allocation, the same asymmetry `dev/src/scope.rs` argues for naming over ports.
- **The first segment below the root is the question.** That corpus DID carry the process id, in the
  staged file it renamed away from, so a rule asking *is a key anywhere near this* would have passed
  the very defect it was written for. `cargo xtask check-worktree-state` reads the first `.join`
  argument and nothing deeper.
- **AN ANCHOR IS STRICTLY STRONGER THAN A COUNT FLOOR, and the ORDER of two refusals decides
  whether a gate refuses for its own reason.** Both of `check-worktree-state`'s conservation laws
  take their numbers from one scope predicate, so a predicate that stops matching leaves them
  agreeing over a subset with every floor satisfied - which is why the gate anchors named subjects,
  one per arm, instead: an unreachable subject refuses whether or not anybody reads a number. The
  trap is what came next. Written as a refusal inside the witness's constructor, the anchor made the
  gate's verdict over the falsifier tree - where no anchor can exist - come from a MISSING INPUT
  rather than from its own rule, measured - exactly the case `registry::Falsifier`'s per-gate seed
  now exists to rule out. So a violation is reported AHEAD of a missed anchor, through an exhaustive `Decision` a test can
  read. **A fail-closed precondition placed ahead of the rule turns a rule-refusal into an
  input-refusal, and nothing but reading the verdict will tell you.**
- **A NEEDLE HAS TO BE CODE, and the two words the gate's own remedy printed were the ones that
  defeated it.** `check-worktree-state` matched its key spellings as substrings of the raw path
  expression, so `temp_dir().join("sutura-scratch")` passed - the word was in the BASENAME, not in a
  derivation - and so did `"shared-digest-cache"` and `"my-tempdir"`: three written, machine-shared
  paths at exit 0. `scratch` and `state_dir` are exactly what its `explain()` tells a developer to
  use, so following the printed remedy produced a path it then accepted. **And the planted fixture
  could not see it**, because the basename it used (`"sutura-planted-fixture"`) contained no needle -
  a fixture that cannot express the shape it covers is the recurring failure here. The blanking is
  language-scoped (`"$( .. )"` in shell still executes) and keeps `{..}` placeholders, which are
  code: dropping those would redden `format!("sutura-{digest}")`.
- **A `/tmp/` literal cannot be judged from a line, and the measurement is why the gate does not
  try.** Every rooted literal in this workspace is a fixture value that never reaches a filesystem
  - `cargo xtask check-worktree-state` prints the count, so no figure is copied here;
  a rule reddening them would redden correct work, so the gate reads the STATEMENT for a filesystem
  mutation and answers `Unwritten` where there is none. What that does not reach is a mutation
  laundered into a helper - stated at the variant rather than left to be found.

## The causality gate, and how it can lie

`just causality` proves red-before-green by reverting changed files that **added no test** and
keeping every file that **added one**. The trap is orphaning: a test module whose `mod` declaration
lives in a reverted file is never compiled, Rust does not build an unreferenced `.rs`, so the base
tree compiles with none of the new tests and everything passes - verdict *green against base
behaviour*, which is a failure.

**The rule that predicts it:** a file that adds a `#[test]` is never reverted. So *moving tests out
of a file* turns that file from held into revertible and takes the new module's declaration with it.
When a file with tests hits the 1000-line cap, move the **harness** - fakes, fixtures, builders,
anything with no `#[test]` - and keep every assertion where it is. Orphaning now reports itself -
*the tests this diff added did not run on base* - rather than passing as green, because nextest
fails a filter that matches nothing.

**AND THAT SAME RULE DECIDES WHETHER THE RUN EXITS 0 OR 1, WHICH DECIDES WHETHER A PULL REQUEST CAN
MERGE.** `plan` only reaches *NOT MECHANICALLY SEPARABLE* - `Verdict::Pass`, **exit 0**, measured -
when NO changed test file is separable; one pure-test file in the diff is enough to make it
*Separable*, revert the implementation, and try to measure. So a **new file whose only `#[test]`
characterizes behaviour the diff does not change** is the worst thing to put in a diff: it cannot be
red against base whatever happens, and it converts that pass into `FAILED - the tests this diff
added did not run on base` at exit 1. CI turns exit 3 - `Verdict::Inconclusive`, a different arm -
into a warning and returns exit 1 as red, so that shape blocks the merge queue over a test that was
never measurable. Measured on the branch that added
`check-warm-start`'s pairing reader, where the retry's own hint blamed orphaning and the real cause
was different: the modules held at HEAD called a `pub(crate)` lexer the same diff added, so the base
tree did not compile at all, and the retry then dropped those modules and orphaned the file it was
trying to measure. **The fix is the rule above, read the right way round: the characterization
`#[test]` belongs in a file that changes behaviour and adds tests together, and the new file keeps
only the harness.**

**THE `Claim-Cell:` BIJECTION IS PER COMMIT and one-directional since
`github.com/telekom/sutura#954`, so a claim cell and ordinary new tests CAN share a PR.**
`Claim::of` keys each declaration to its own commit, and `claim::validate` checks only that each
declared name is a test THAT commit added or modified. An undeclared addition is no claim refusal:
the separable arm proves it by the ordinary base/head run beside the claim arm (`scoped.minus` in
`causality::separable_verdict`). Two arms still refuse one, because neither has a base run that
could redden it: a tests-only diff (`causality::tests_only`), where nothing is reverted, and an
inseparable one (the `Plan::NotSeparable` arm of `causality::run`). The old range-wide rule cost two
full runs on `telekom/sutura#929` (`×135` not declared). Never declare other tests to quiet a
refusal: a `Claim-Cell:` over a test that pins NEW behaviour is a false claim, and the trailer is
the one thing here that cannot be wrong.

**AND THE SECOND HALF OF THAT RULE DECIDES WHICH FILE IS MEASURED: a comment-only change holds
nothing back.** `has_non_test_additions` treats a blank line, a comment and an attribute as carrying
no behaviour, so a file whose added test sits beside nothing but a **doc comment** is not
*inseparable* - it stays the diff's PROVABLE test file and its test becomes the whole measurement,
while every file that carries a real implementation change is held back and its tests are not
measured at all. Measured on the branch that wrote this paragraph: a doc correction plus one
characterisation test in `causality/scoped.rs`, three other files carrying the actual change, and the
verdict was `FAILED - green against base behaviour` **about the one test that was never meant to be
causal**. So before adding a test that pins EXISTING behaviour, ask which file it lands in: beside an
implementation change it is held back and merely unmeasured, and beside a doc comment it is the
verdict.

**Expect that harness move to answer INCONCLUSIVE, and know why before reading it as a pass.**
Measured on #119: the new harness file added no `#[test]`, so it is *revertible*, while the test file
declaring `mod <harness>;` added tests and is *held* - so the base tree is a `mod` pointing at a file
that is not there, `E0583`, and the verdict is `INCONCLUSIVE - the base tree does not build`. That is
the gate being honest rather than broken, and it is the **expected** outcome of following the rule
above, not a sign of doing it wrong. What it costs is the proof: causality establishes nothing about
your assertions in that run, so a **mutation** takes its place - break the thing each new test
claims, one at a time, and paste the test that reddens. Scope it to a whole test binary
(`-E 'binary_id(<pkg>::<target>)'`), never a name pattern: a filter that omits the guarding test
reports green and proves nothing, which happened on that same PR before it was caught.

**A BRANCH THAT ADDS A CRATE USED TO GET NO VERDICT AT ALL, and the cause was one line of
classification - #936.** Every `Cargo.toml` was held at HEAD as a build input, so the reconstruction
removed the new crate's sources and left its manifest declaring them: `no targets specified in the
manifest`, cargo refusing before the compiler, `INCONCLUSIVE` at exit 3 for every adapter - which is
how adapters arrive. `causality::membership` withdraws a NEW member's whole membership instead, and
the scope is measured rather than reasoned: with only the new manifest, the root manifest and the
lock at base, `cargo metadata` still refused with `` `dependency.<crate>` was not found in
`workspace.dependencies` `` from an EXISTING member's manifest held at HEAD, so **every changed
manifest and the lockfile** go together. Two things it does not do: a new crate with any file kept
at HEAD keeps its manifest (removing it would take the package a measured test compiles into out of
the workspace), and reverting every changed manifest also reverts any other dependency the branch
added - which is `the base tree does not build`, loud, and still not a pass.

**#936'S OWN "KEEPS ITS MANIFEST" CASE HAD A SECOND GAP - #1629.** A crate kept because some file of
it is held still needs its conventional entry (`src/lib.rs`) to be a resolvable target, and a branch
whose held file is a SUBMODULE (`src/call.rs`, declared via `mod call;`) rather than the entry itself
reverts the entry like any other impl-only file - new here, so there is nothing at base to check out,
and deleting it orphans the held submodule's `mod` line: the manifest stays, the entry does not, same
`no targets specified in the manifest` refusal one level in. `membership::stub_entries` answers it by
writing that entry as a synthetic empty file rather than checking it out or deleting it - the manifest
resolves and the rest of the PR is measured. The stub declares no `mod`, so the held file is not
compiled at base and its test produces no base result: a new crate's submodule tests are refused by
name unless `devco/causality-no-base-exemptions` lists them, as any added test with no base run is.
A branch that only adds files still takes the no-base-behaviour pass before any stub is written. **The limit:** only `src/lib.rs` is considered; a crate whose entry is `src/main.rs`
and nothing else, kept this way, is not yet covered.

**A SECOND CAUSE WEARS THAT SAME VERDICT, and this file recorded only the first one - #332.** *A
commit that changes a public signature a kept-at-HEAD test file calls.* The gate holds test files at
HEAD and reverts implementation files to base, so if the change altered an item's ARITY or TYPE the
held tests cannot compile against the base implementation, the retry puts everything at base, and the
answer is `the base tree does not build` (exit 3) for a reason that has nothing to do with the tests
being non-causal. **With nothing held back there is no retry:** a base that does not compile on the
first attempt is `FAILED - the base does not compile with nothing held back` (exit 1), which names
each unmeasured test and asks for a `Claim-Cell:` - `causality::reconstruct_and_run`. Hit twice in one day - #331 changed `FederatedPlan::new`'s arity; #286 hit it earlier and
supplied a restatement instead of a mutation, which its review correctly refused. **The verdict is
indistinguishable from the harness move, so an author who reads only the paragraph above does not
recognise their own situation and never reaches for the substitute.** Two substitutes, both used on
#331: **scope the gate per commit** - `just causality <the commit before the signature change>` -
which is the one that yields a real `ok - red on base, green on head`, or **prove by mutation** as
above.

**The existing tests that change only to follow such a signature no longer cause it.** A test file
that existed at base under the same path is EDITED, not added, when its whole change is call-site
arguments wrapped - `render(&defs)` -> `render(&Wrapper::of(&defs))` - plus added imports of names
the base never spells and some accepted wrapper does. `causality::edited::callsite` compares the two
images as `proc_macro2` token trees: inside a call's `(..)`, each head argument is the base one or
contains it as one contiguous token run behind only identifiers, `&`, `:` and `(` and ahead of only
`)`. An enum that gains a variant is the same shape: an arm that gained `| Path`, `| Path { .. }` or
`| Path(_, ..)` directly before its `=>`, the last segment a name the base file never spells, is an
edit, and `=> E,` reads as `=> { E }` where `E` holds no top-level `;`, since the formatter blocks an
arm the alternative pushed past the line width. Such a file is reverted with the implementation and none of its tests counts as proof. **Any
edited file is named with its tests, and caps the run at INCONCLUSIVE (exit 3), never a pass** -
`Plan::EditedTests` when nothing else is in scope, and `callsite::cap` over a passing proof of the
tests added beside it. A changed literal, assertion, statement, helper body, name, extra argument,
operator, removed import, unneeded import, new arm, guard, binding or reworded panic message anywhere
in the file leaves it ADDED - so a variant that rewords an arm's message loses the edit. **The limit:** the
wrapper's own behaviour is not read - `f(x)` -> `f(weaken(x))` is a wrap by that criterion - and a
trait a wrapper's import brings into scope can change an unchanged `x.method()` elsewhere, and a
gained alternative's variant may have existed at base and reached another arm; the cap is what bounds
all three, so a wrong admission is a disclosed exit 3, never a silent exit 0. A file that ALSO
adds a test is added as a whole, so its wrapped calls still break the base build and the substitutes
above still apply.

**AND A TEST THAT PINNS EXISTING BEHAVIOUR NEED NOT BE PROVEN BY HAND when it declares a claim
cell.** A test the base tree already satisfies can never be red against base - there is nothing to
revert - so the only honest proof is a mutation, and `causality::claim` is the mechanism that lets a
PR carry it, on the `Cleanup-Split:` precedent: the trailer is a CLAIM the gate CHECKS rather than a
permission. `Claim-Cell: <test-fn-name>` is a commit trailer read PER COMMIT, NOT range-wide: each
declaration answers for the tests its OWN declaring commit added or modified and nothing else
(`github.com/telekom/sutura#954` - the old range-wide unity made one legitimate declaring commit
refuse every other added test in the range as undeclared, measured `×135` on #929). The gate
requires each declared name to be a test the DECLARING COMMIT added or MODIFIED (declared-not-added
is a refusal). MODIFIED is what `Scan::of` names through `super::edited`: an added line inside a
pre-existing `#[test]` item's own span (`touched_in`), or inside a `#[cfg(test)]` helper that test
calls in the same file (`edited_helper_caller`) - never merely a test in a changed file; a pure
deletion is `Weakens-Test:`'s. It is the added-test path itself, held through `causality::run` by
`gas_tests`' four edited-assertion cells on the tests-only arm (no claim refused, no patch refused,
a non-killing patch refused, claim plus killing patch accepted). Undeclared, a modified test green
on base REFUSES on the tests-only arm, and on the separable arm whether or not another scoped test
is red on base: `AddedTest::is_edited` keeps it out of `provenance::Moved`, so it is a pin, never a
move (`a_modified_test_green_on_base_beside_an_implementation_change_is_refused`). Two limits, for
added and modified tests alike. The base check is per test: beside a red one, an added test that
PASSED on base (not moved, no failing result) is `RedWithGreenSibling` and FAILS, and one with NO
base result is refused by name unless exempted (*A VERDICT IS OVER A SUBSET*, below). And in an
INSEPARABLE file either gets the same non-verdict pass - no base run exists there to redden it. The
gate resolves each cell to a committed mutation at
`devco/claim-mutations/<test-fn-name>.patch`, applies it in the isolated causality
target, runs the named cell, and requires it to FAIL *naming that cell* by its OWN ASSERTION - the
mutation kills it. The composite half of #954: the reverse direction - an added test no declaration
names - is NOT the claim arm's to refuse; it lands the ordinary base/head proof, so a branch that
carries a claim cell AND ordinary red-on-base tests beside it must satisfy BOTH (the claimed
cells' mutations kill AND the rest are red on base). A patch that does not apply, CREATES a file, touches a test LINE, or leaves the
cell green refuses the whole arm. A created file is read from the patch's own bytes (a
`--- /dev/null` file section, or a git rename/copy header's `to` path), never from whether a path
happens to be found at HEAD, because a new file's own test region has no HEAD image to
text-compare - closing a gap once masked by the
accident that `git checkout HEAD -- <new>` fails afterward and reads as an unrelated restore
failure. The test-line rule is a PATH half and a TEXT half. The PATH half reads git's
own `--numstat` paths and refuses a touch of any file that is all test at HEAD (a `/tests/` target,
a `#![cfg(test)]` or out-of-line `#[cfg(test)] mod` file). The TEXT half decides a MIXED file
(production + an inline `#[cfg(test)] mod tests`): it APPLIES the patch and then requires every
`#[cfg(test)]` region of the post-image to be byte-identical to HEAD's, with the regions RE-LOCATED
by content on each image - so a deletion-only hunk above the region (which shifts line numbers and
used to let a second hunk smuggle an edit into the cell's own assertion past a line-number rule)
still refuses as `patch rewrites the cell`, while a genuine production-line mutation stays a valid
target - the shape an inline claim cell needs to patch its own file. A run reports a KILL only when
its `panicked at <path>:<line>` lands in the cell's OWN file, inside the cell's OWN test fn
(located by the fn's name on the post-image - `fn`, `async fn`, any visibility in front, the same
shapes `scoped::function_name` recognises, never by a line): a planted `panic!`/`unwrap()` in
PRODUCTION, a downstream `.expect()` in an unpatched file, a panic inside ANOTHER file's test
region (a shared `tests/common` helper), a panic on a production line of the cell's OWN file (still
outside its own test fn), an exit/abort/signal death, or a FAIL with no site at all refuses as *not
by the cell's own assertion*. All
cells killed, the gate accepts the DECLARED half (`ok - claim cells: N declared, N killed`) and -
composite half of #954 - the remaining undeclared additions still go through the normal proof,
whose verdict is ANDed (a claimed cell failing, or an undeclared test green against base, both
refuse the diff). **What an accepted arm does and does not prove:** it proves each
cell dies under its compiled mutation by its own assertion (at +N isolated rebuilds per declaration
- the same ~68 s each base/head run pays); it does NOT prove red-on-base (the behaviour pre-exists,
which is the whole point) and it does not prove HEAD green (that stays `just test`). And it does NOT
prove that the mutation is the behaviour the cell CLAIMS: the author picks the patch (a `const`
flip, a body replaced by `Default::default()`) and the gate holds only that it kills by the cell's
own assertion - whether it is the right break is review-held, with the patch visible in the diff for
exactly that reason. It does NOT prove a `#[track_caller]` panic or a cell-line `unwrap()` on a
mutated `None` is refused: those panic AT THE CELL'S OWN LINE, which is inside its own test fn, so
no site-based rule can close them - that shape is review-held, the reviewer reads the patch. Nor
does it prove a `Cargo.toml` feature/`[patch]`/path edit is refused (changes what the cell compiles
against), a `build.rs` edit is refused (`cargo:rustc-cfg`, `env!`), or a `macro_rules!` shadow of
`assert_eq!`/`assert!`/an `unwrap`-like helper in production lines above the inline test module is
refused (the region's bytes are unchanged; a textual-scope macro shadows the prelude one inside the
module, reasoned from rustc's caller-location rule rather than measured in a compiled crate) - all
three are ACCEPTED, each visible in the committed patch, review-held the same way. And
the `return claim::run(..)` wiring in `causality::run` is read by review, not measured by a cell
here (stated, not hidden). The trailer never disables red-before-green for anything UNDECLARED: a claim
cell without a trailer still reaches the green-against-base refusal unchanged.

**THAT LAST SENTENCE WAS FALSE ON ONE ARM UNTIL `github.com/telekom/sutura#1016`: a tests-only diff
- `Separable::revert` empty, no old behaviour anywhere in the diff to revert - used to reach
*tests changed but no implementation did*, `Verdict::Pass`, exit 0, UNCONDITIONALLY. Measured on
#1010: two added tests, neither declared, `measured: 0 of 2`, exit 0. Every test that shape can add
IS a pin (there is nothing to revert, so nothing this gate can compare it against), so
`causality::tests_only` now asks the same question the arm above does: an added test not named by a
`Claim-Cell:` trailer is a refusal naming it (*FAILED - a tests-only diff added a test with no
Claim-Cell: declaration*); a fully declared set runs through `claim::run` exactly as above,
exiting 0 with *ok - claim cells: N declared, N killed*; a PARTIALLY declared set is still a
refusal - naming only the undeclared remainder - because there is no ordinary proof to run for the
rest on this arm. A cell holds that the partial set refuses; WHICH tests the refusal names is held
by review alone (the fixture captures no stdout, and naming the whole scope was measured green).
*tests changed but no implementation did* is retired as a verdict string: nothing prints it any
more. **The limit stated where the fix landed narrowed under `github.com/telekom/sutura#1025`:**
`Scan::of` used to ask only about an ADDED test, so a changed assertion inside an EXISTING test, in
a file whose production code did not change, reached `no changed tests - nothing to prove`
untouched. `causality::edited` now names that test too - from the PRE-existing `#[test]` down to
the item an added line lands inside, the same brace-balancing walk `regions::cfg_test_regions`
already does for a `#[cfg(test)]` marker - so it reaches this same tests-only arm (or the
`Plan::NotSeparable` claim arm, if the same file also carries an implementation change). **What was
still not reached was narrowed by `github.com/telekom/sutura#1031`:** a pure DELETION
of an assertion, with no line added in its place, is now `Plan::DeletedTests`: it names and
refuses each weakened test unless a commit carries `Weakens-Test: <test-fn-name> - <reason>`.
The gate echoes that reason but cannot verify its safety; neither run can measure a line the diff
took out. A waiver excuses only that deletion: a fully waived set falls through to the ordinary
plan, so a test the same range adds is still proven (`github.com/telekom/sutura#1068` - it used to
pass the range unmeasured). The same fall-through means a waived deletion beside an inseparable file
now reaches `Plan::NotSeparable` and refuses where it used to pass; only a `Claim-Cell:` clears it
there. It reads the PRE-image, threaded into `causality::plan::plan_with_deleted` as its base reader
(`edited::deletion_in`). A test file the diff deletes WHOLE is held to the same rule: it has no
post-image, so `causality::diff` returns it apart (`Changes::gone`) and only this check reads it -
never a revert, a hold or a measurement. **Not held:** a path with a space (git ends its `--- a/`
line with a tab) or with a `"`, `\`, control or non-ASCII byte (git quotes it), because the header
parse misses both and opens no entry; a `vendor/` or `fuzz/` path (`Reach::Outside`); a non-Rust
path; a delete git pairs with an added file as a rename (that stays the `files` rename entry); a
test moved unchanged out of the deleted file, which is exempt as for a live file. An edit inside a
`#[cfg(test)]` helper fn that a `#[test]`
calls is routed into proof when it adds a line (`edited::edited_helper_caller` names the caller);
a pure behavioural deletion in that helper names the caller for the `Weakens-Test:` refusal.
**What still slips through is a helper a test calls from a
DIFFERENT file** - a module-path reach this brace walk does not follow (`causality::edited`'s own
header states it).

**AND READ THE COUNT WITH THE VERDICT, never on its own.** `N of N added tests measured` beside an
INCONCLUSIVE line means the filterset NAMED N tests, not that any of them ran against base. #307
made those arms print `0 of N`; that fixed the verdict and not the line above it - `prove` printed
the ratio BEFORE the head run, so an inconclusive run carried `measured:  N of N added tests
measured` about twenty lines above its own corrected `0 of N`, one output, one sentence, two
numerators. **What a run prints now, in order:** `filter:` with the filterset, then
`scope:     N of M added tests named`, then the verdict carrying `(X of M added tests measured)`. So
**exactly one line per run carries `added tests measured`, and it is the verdict's** - which is what
makes grepping for that sentence safe. **Held by the compiler, not by the wording:** the measured
sentence takes an `Attributed`, whose `PerTest` carries a `PerTestResults` witness whose field is
private to `causality::base` - so `base::earned` is the only place that can mint one, from two of six
`BaseOutcome` variants that exist only after a base run has been classified. A pre-run caller cannot
spell a non-zero measured numerator without a compile error; that it prints no measured sentence at
all is a unit test. #331's body had to say in prose which numerator was which; there is one to say.

**Which verdicts pass.** One of them proved something: *ok - red on base, green on head*. **Five more
pass having run NEITHER run** - `no changed tests`, `EVERY ADDED TEST IS #[ignore]d`,
`NO BASE BEHAVIOUR TO COMPARE AGAINST`, `NOT MECHANICALLY SEPARABLE` and
`nothing to measure - a declared test-file cleanup` - and every one of them asks for evidence
instead: the command you ran, the failure before, the pass after. **`tests changed but no
implementation did` used to be a sixth, unconditionally; `github.com/telekom/sutura#1016` retired
it as a verdict string** - the arm it named (a tests-only diff, nothing to revert) now either
refuses an undeclared added test by name or runs the claim arm, so nothing prints that sentence any
more. Four of the remaining five carry `0 of M` beside the prose; the paragraph
on those four further down has the accounting and says which one prints no number. An author whose
verdict does not match one of these five sentences exactly should not read that as failure without
checking the list first. **INCONCLUSIVE is neither pass nor fail.** "The base run named no failure"
exits **3**; "the base tree does not build" exits **3** only after a held-back retry also fails.
With nothing held back, a compile failure exits **1**: declared cells already reached mutation
proof, and each remaining test is refused by name. A transient build failure has that same shape,
so rerun before declaring a claim. See the paragraph below for what each venue does with exit 3.
**Everything else fails**, on two sides. The base run produced an answer that is not evidence
about the change: green against base, red outside the diff, or the added tests not running at all.
Or the scan refused before either run: no added line named a test, a test attribute it could not read
a NAME from, a declaration putting a module of tests this diff does not contain into the build, or a
HEAD run that was not green.

**Reconstructing that evidence for "not separable": restore the base's OUTPUT, not its code.** The
obvious move - paste the base file's implementation half under the head file's tests - does not
compile whenever the base spells its private items differently, which is usual for a change that
introduced one. Measured on #268: the base module had no `Venue::advice` for the tests to call. What
is behaviourally the base is the STRING each arm produced, so put those back into the head
structure, `git checkout <base> -- <the non-test files the diff also touched>`, and run `just test`:
the failures name themselves and an unrelated red is visible as one. Revert nothing and the run
over-reports green - a justfile recipe the head added is what one of the assertions reads.

**What it could not tell apart until #278.** The base run was the whole suite and any assertion
failure counted, so with fail-fast one unrelated cell was the entire verdict and the tests under
test never ran - `ok - red on base` about something else. Both runs are scoped to the tests the diff
added now, the verdict NAMES what reddened, and a failure outside the diff is its own answer.

**A TEST NAME IS NOT A KEY HERE, and the first fix for #278 was keyed on one.** 23 of this tree's
1782 test-function names are duplicated - `deserialization_goes_through_the_constructor` four times
in `sutura-domain`. Measured on the pinned nextest, `test(/(?:^|::)sums(?:::|$)/)` matches six tests in
three packages, one of them a MODULE called `sums`. So a collided failure satisfied both the filter
and the name comparison, and a vacuous added test still got *ok - red on base, green on head*. The
key is now the binary or package, the module path the file contributes, and the name.

**The generalisable half:** the filter and the comparison are two ENFORCERS of one key, not two
independent keys. A second check on the same key catches the enforcer failing and never catches the
key being wrong - so "two mechanisms" is only worth what the key is worth, and the argument to write
down is which of the two it is.

**Two smaller ways the same gate lied, both from believing a word rather than measuring it.**
`ABORT [` is nextest's WINDOWS status; Unix prints `SIG<name> [`, so a base run whose only failure
was an abort parsed to zero failures and printed *the base tree does not build* about a tree that
built fine. And a filterset naming only `#[ignore]`d tests matches nothing, which nextest reports as
`no tests to run` and exit 4 - a false RED, so ignored tests leave the scope rather than being
named in a filter or forced to run. `git grep -c -E '^[[:space:]]*#\[ignore' -- '*.rs'` counts them,
and the same command WITHOUT the anchor answers roughly twice as many across twice as many files -
because most `#[ignore` in this tree is a doc comment ABOUT one. **No figure is written here on
purpose:** the argument holds at any count above zero, so a number would only be a second thing to
keep true - and the review that reported this defect cited the unanchored one.

**The base run shares the head run's tier, and an absent tier there is not a proof.**
`nix/with-tier.sh` starts the tiers and exports `SUTURA_DEV_REQUIRE_TIER`; the endpoint is published
under the ROOT in a gitignored file, which the base worktree under `target/` does not have. The gate
copies that file into the base worktree (`worktree::add_base_worktree`) and keeps the requirement, so
a tier-backed cell runs on base against the head run's tier and can be proven causal. `just causality`
and `nix run .#causality` both source `nix/with-tier.sh` (Postgres and ClickHouse), and `just
ship-check` calls the recipe. A scoped base cell that fails in the tier lookup - its OWN panic line,
`thread '<its name>' panicked at dev/src/provisioned.rs`, with `requirement::REQUIRED` in the message
under it - makes the whole base run INCONCLUSIVE, never red on base: two such cells were once the whole
of a base run's red, reported as proof about a change that touched neither. Green siblings are judged
first, so an added test that passed on base without a `Claim-Cell:` fails the run whatever the red
ones ended at. Only that line is read, so a cell that prints a tier-absent fixture in its own failure
stays red by its assertion. The claim arm's kill worktree gets no copy; it starts its own tier, and
its kill run asks the same predicate of the cell's own failure, only where that failure's site is
`dev/src/provisioned.rs`.

| Limit | What it costs |
| --- | --- |
| HEAD runs first, base second, on ONE tier | a cell not idempotent against tier state can be green on HEAD and red on base for a state reason - a false proof no gate holds |
| `dev/tests/provisioned.rs` asserts the discovery file's project is its own tree's | with a docker-provisioned ClickHouse in the root, the copied file names the root's project, so that file goes red on base - only when a diff scopes it |
| one test's own tier panic decides the whole base run | a real red beside it is INCONCLUSIVE too, not measured; a green sibling still fails it |
| a copy of the panic line under the failing test's OWN thread name, with the requirement below it | it reads as that test's tier panic |
| a tier cell that never calls `provisioned::here` (an opt-in skip of its own) | it still passes vacuously on a host without that tier, on base and on HEAD alike |

**A `#[cfg(test)]` ITEM IS NOT A TEST, and one attribute was the whole difference between a hard
refusal and a silent pass.** The classifier read a bare added `#[cfg(test)]` as *this file adds a
test* whatever sat beneath it, so a diff adding a test-only HELPER entered the proof and then failed
to name a test that was never there - a refusal no author could act on, since no extractor
improvement reads a name off an item that is not a test. **Measured on #271's head, same tree, same
base:** with the attribute the gate exited 1 (*the added tests could not be NAMED*); with that one
line deleted it exited 0 (*NOT MECHANICALLY SEPARABLE*) over the same ten added tests. So *fix the
failure* was the wrong repair - it would have traded a loud wrong answer for a quiet one.
`causality::attributes` answers four ways now: a named test, a `mod` marker, a `#[cfg(test)]` item
that is NOT a module, or nothing. The first two are still asked to name a test, so the marker
refusal is intact; a non-module item is held at HEAD and asked for nothing, because reverting a
helper the held tests call is `DidNotCompile` and then a pass that proves nothing - over the common
case, since a helper usually exists because a new test needed it.

**A VERDICT IS OVER A SUBSET whenever anything is held back, and it now says which.** A file
carrying an implementation change and a test together is held, and its own tests are deliberately
outside the proof - so `ok - red on base, green on head` was a statement about a subset while
reading as one about the change. A verdict that ran both runs carries `N of M added tests measured`
and NAMES the ones it left out, `NOT MECHANICALLY SEPARABLE` included, where the honest number is
`0 of M`. It STATES rather than FAILS on purpose, and **that decision is measured rather than
argued: replayed over thirteen recent branch diffs, twelve reached a verdict and ALL TWELVE had
`measured < M`** - seven at zero, three partial, two on arms that measure nothing at all. A
fail-on-mismatch rule would have reddened every branch in the sample, and a gate that reddens
correct work gets disabled. **What it therefore is not:** nothing forces the WHOLE remainder to be
proven - `7 of 8` is an instruction to run a mutation by hand, not a mechanism - with ONE
exception. A scoped test the base run produced NO PER-TEST RESULT for (`not run at base: <name>`)
proves nothing on either tree, so the gate REFUSES it by name, after the outcome's own verdict
has printed, unless `devco/causality-no-base-exemptions` lists it with a reason. Every run refuses
that file first when it is unreadable, when a line has no reason, or when a name matches no `fn` in
the working tree. Stale is judged against the tree, never against one diff's added tests, so an
entry an earlier change committed cannot refuse an unrelated later one. **Limits:** the key is the
bare fn name, so one entry exempts every scoped test of that name in any package, and any `fn` of
that name keeps it fresh; an entry whose test does produce a base result exempts nothing and is not
refused; and when the per-test lines do not account for nextest's `Summary` the gate prints
`skipped names cannot be identified safely` and refuses nothing - the outcome's verdict stands.

**FIVE passing arms run NEITHER run, and *every verdict carries the ratio* was false for them** -
which is the same defect class one level up, so it is worth the row. `no changed tests`,
`EVERY ADDED TEST IS #[ignore]d`, `NO BASE BEHAVIOUR TO COMPARE AGAINST`,
`NOT MECHANICALLY SEPARABLE` and `nothing to measure - a declared test-file cleanup` all return
exit 0 without either run having happened, and two of the thirteen replayed branches landed on one
of them with 3 and 7 added tests - the 3-added-tests branch on *tests changed but no implementation
did*, the sixth member of this list until `github.com/telekom/sutura#1016` retired it (see above).
**Four of the five print a ZERO-numerator line** (`0 of 3`), because the numerator is what the
filterset NAMES and that equals what was measured only once both runs are done. The one that prints
no number at all is `no changed tests`: its denominator is zero by construction, and `0 of 0` reads
as *the diff added none* rather than as *none was measured*. This paragraph said *four* and
*they all do*; both were corrected by #319, and the count was wrong because
`NOT MECHANICALLY SEPARABLE` was left out of a list the same sentence claimed to include. **It has
now been wrong three times for the same reason - an arm changed shape and a sentence carrying a
COUNT was not re-counted - so what to cite from here is the LIST, never the number.**
**So the citable claim is: a branch that ran the two runs prints the ratio, and a branch that did not
either says it measured nothing or had nothing to count.**

**`N of N` WAS MANUFACTURED OUT OF AN INPUT THE GATE COULD NOT READ, and that is the one wording
that asserts complete coverage.** The denominator comes from a second scan over the whole diff; when
that scan refused, the added set collapsed to empty and the ratio printed `N of N` - or `0 of 0`
beside `NOT MECHANICALLY SEPARABLE`, which reads as *the diff added no tests*. Two live routes,
both measured: the whole-diff scan had **no `is_compiled_rust` filter**, so a changed PROSE page
whose line begins `#[test]` was scanned as a test file (three pages under `.agents/skills/` carry
such a line); and a changed file whose added `#[test]` the extractor could not name did the same
with no prose involved, on a diff of the shape this very branch had. An unestablished denominator
is its own state now and says so. **The transferable question: for every ratio a gate prints, ask
what it prints when the denominator's source answered "I do not know".**

**THE SCAN IS AGGREGATE, and that is how a subset hid.** `Scan::of` answered `Runnable` the
moment ONE provable file named a test, so a second provable file whose added `#[test]` yielded no
name rode along unmeasured with nothing in the output naming it - the common case, not a corner. It
refuses now, ahead of `Runnable`, when a file added an attribute that DECLARES a test and no name
came out, and it counts PER ATTRIBUTE rather than per file: `named > 0` ended the file's inspection,
so a second unnameable attribute BESIDE a nameable one survived the first fix one level down.
**The precision cost of going per-attribute was measured before it was taken** - every `.rs` file
under `crates/`, `xtask/` and `dev/` walked through the extractor, and ZERO test-declaring
attributes fail to name a function - so it refuses nothing this tree writes. **The question to ask
of any aggregate answer: which input did it not need in order to say yes?** And of any per-file
one: what does a SECOND occurrence inside the file do.

**AN EXEMPTION THAT ASSERTS ITS OWN JUSTIFICATION IS NOT AN EXEMPTION.** The other unnameable shape
must not refuse - a `#[cfg(test)] mod tests;` names nothing by design and its module's own file
names the tests - so it was PRINTED as *a test module arrived here; its own file names the tests*.
Nothing read whether that file was in the diff. **A `#[cfg(test)] mod legacy;` added while
`legacy.rs` sits untouched compiles a whole pre-existing module of tests, no added line names any of
them, and the declaring file is held at HEAD so they are in BOTH trees and cannot be red on base
either** - and it passed with `1 of 1`. The refusal for exactly that cause was already in the file
and fired only when no sibling named a test, so one input had two remedies and the one that fired
was the pass. The declaration is RESOLVED now - the module's own file, `#[path]` included - and a
module this diff does not contain is its own refusal with its own remedy (state the evidence; the
extractor is not at fault). **The tell to look for: a printed sentence containing a fact, and no
code that reads it.**

**ITS INVERSE PASSED IN SILENCE UNTIL #343, and the general question it stands for is which
*inputs a gate does not read at all* can change what the tree compiles.** That refusal reads a `.rs`
diff. A pre-existing `#[cfg(feature = "x")] mod tests;` whose `x` a **`Cargo.toml`-only** diff
declares compiles the same whole module of tests with **zero added `.rs` lines** - so the plan found
no changed test file, answered `no changed tests - nothing to prove`, and passed. Strictly
asymmetric, and it is the same refusal now: `causality::features` reads the feature TABLE on each
side of the base commit and subtracts, so the two causes are one verdict carrying a `Because`.

**WHY DECLARING IS THE WHOLE PREDICATE, which is the non-obvious step and the one to check if this
ever fires wrongly.** Both runs are `--all-features`, so a feature that EXISTS is on - which means
the only way a `cfg(feature)` gate can flip from off to on is for the manifest to declare a name it
did not declare before. A default set, a dependent's feature list and a workspace dependency's were
all already on in both trees. That collapses the feature graph to a set difference, and it makes the
predicate depend on a FLAG rather than on the code: a wiring assertion in `features`' own tests reads
`--all-features` out of `causality::runner` for that reason.

**Frequency measured before it was taken, over the last 80 first-parent commits on `main`**
(squash-merged, so one commit is one branch - which holds for the 210 first-parent commits and not
for the 318 an all-commits scan covers, so scanning all of them over-scans): 16 touched a member
`Cargo.toml`, **2** declared a new feature name (`agreement` in `sutura-domain`, `bigquery` in
`sutura-cli`), and **0** would have been refused - both added the gated module in the same diff,
which is the shape that does not fire. Over the whole history there are **8** declarers and **0**
would have been refused. Review replicated the predicate independently and reached the same two
names and the same zero. What the scan still does not read, each in the silent direction: an
implicit feature from `optional = true`, an INLINE gated `mod tests { .. }`,
`#[cfg(all(feature = "x", ..))]`, and a test in a SUBMODULE of the enabled module. That module's
header carries the table and the reason each one fails the way it does.

**A GATE THAT SCANS A LANGUAGE MUST LEX IT, and this one read an attribute as ONE line.** A
continuation line starts with neither `#[` nor anything else the search skipped, so the downward
walk from `#[test]` stopped on `clippy::disallowed_methods,` and no name came out. **Measured over
`crates/`, `xtask/` and `dev/` on 2026-09-05: ten sites**, eight a `#[test]` over a wrapped `#[expect(..)]` and
two a wrapped `#[ignore = ".."]` reason string - and the second pair is worse, because
`OnlyIgnored`'s loud PASS was unreachable for them and they entered the filterset as runnable. It
was survivable only while the aggregate scan skipped such a file in silence; the moment `Unreadable`
refused ahead of `Runnable` it became a hard red sending the author of an unrelated change to fix
`xtask`. The bracket balancer is the same lexer that finds where a `{ .. }` item ends, and an
unclosed attribute is an ERROR rather than an answer. **This is the third time in this file that a
scan counted where it should have lexed** - `check-workflows`' braces, `check-docs`' fences, and now
this - so the pattern is the rule, not the instance.

**A GREEN CAUSALITY STEP USED TO BE AN INCONCLUSIVE ONE, and no required job could tell.** Both
`INCONCLUSIVE` arms returned `Verdict::Pass`, so `base did not compile` and `the base run named no
failure` were exit 0. **Measured, on a finished branch:** its `ci` causality step was green off
`INCONCLUSIVE - the base tree does not build` (a `-D dead-code` error, because a `#[cfg(test)]`
helper was held at HEAD while its only caller was removed at base), while the same commit refused
locally. So the branch had red-before-green evidence in neither venue and its author had a green
check.

**They exit 3 now (#307), and the shape of the fix is the transferable part.** (A base that does
not compile with nothing held back is not one of them - it exits 1, see #332's paragraph.) **Failing
was rejected on
measured cost - the harness move lands on `DidNotCompile` every time, so does a changed signature on
the retry, and a gate that reddens correct work gets disabled - so the decision moved to the venue
with the **default closed**: 3 is neither 0 nor 1, so a consumer that has not been taught the code
fails on it. Two have been taught it, at one line each, and **both still continue** - `ci.yml` writes
the step summary and emits a workflow annotation, `ship-check` retains the verdict and goes on to the
remaining hooks. **So the job is still green on an inconclusive run.** What changed is that continuing
is a stated decision in one readable place, and `just causality` by hand now exits non-zero. **That
the default stays closed is `check-inconclusive`'s** - the invocation sites are a declared list, and a
venue that suppresses 3 with a `|| true`, or captures it and never compares it against 3, fails the
gate rather than quietly restoring exit-0 semantics.

**WHERE THAT VERDICT IS AND IS NOT VISIBLE, stated because the first version of this paragraph
overstated it and an overstated control is itself the defect.** It said the verdict *reaches the pull
request* / *reaches a reviewer who never opens the log*. It does not. `$GITHUB_STEP_SUMMARY` renders
on the workflow **run summary page** - that is what the variable is for - and a `::warning` with no
`file=`/`line=` is a **path-less annotation**: it lands in the job log, the run's annotations list and
the check run, anchored wherever GitHub chooses rather than where the author chose. Neither surface is
the pull-request conversation. **A reviewer who reads only the conversation sees one green `ci` check
and nothing else** - #307's failure mode with one click removed, not closed. The conversation
mechanism exists in the same file: `crap-comment` posts a marker-keyed sticky comment from a separate
job holding `pull-requests: write`. Routing the inconclusive verdict through that shape is the open
improvement; it was not taken here because the step's exit-3 branch **has executed in no venue** - no
run of this repository has reached it - so a delivery path added on top of it would be assumed rather
than proven. Two things therefore stay unheld: that the author supplied the substitute evidence, and
that anybody saw the verdict. **When citing this gate, cite the VERDICT LINE from the log, never the
step's colour.**

**THE BASE IS THE OTHER WAY IT LIES, and the ref is no longer what the gate measures.** `git diff
<ref>` compares whatever that ref points to NOW, so once `origin/main` moved the diff carried
commits the branch never made and the gate reverted them. `just causality` passed the ref straight
through while `ship-check` and `ci.yml` each resolved a merge base first, which put the wrong
answer in the venue a person runs by hand. The gate resolves `git merge-base <ref> HEAD` itself now
and PRINTS the commit beside the ref; `causality::provenance::Commit` is the type every consumer
takes, so a moving tip does not typecheck. Idempotent for a commit already behind HEAD, so
`just causality <a commit>` still scopes per commit.

**AND THE DEFAULT ON A STACK WAS THE FAILING DIRECTION, closed by #358.** On the second PR of a
stack the merge base with `origin/main` is the fork point of the WHOLE stack, so the diff carried the
branch below's implementation and the gate reported `FAILED - green against base behaviour` about two
halves that do not read each other. `causality::stack` derives the base from the parent branch the
branch tool records at `refs/branch-metadata/<branch>`, and the guard is the part worth knowing:
metadata can be stale or retargeted by hand, so the parent's fork point is taken **only when its
merge base with the named one EQUALS the named one** - which is exactly *the named base is an
ancestor of it*, so the diff can only SHRINK and can never move off this branch's history. Every
other answer (detached HEAD, untracked branch, unparseable blob, unrelated parent) falls back to the
named ref, which is what CI gets and what CI needs. The printed line names the derived commit, the
branch, and the commit it replaced, out of one value - so it cannot claim a narrowing that did not
happen.

**AND *CAN ONLY SHRINK* INCLUDES SHRINKING TO EMPTY, which is the limit that belongs next to that
claim, because the true half is not the half a reader needs.** Off-history is genuinely unreachable -
review tried a stale parent, a deleted one, a self-naming one, a three-deep chain, a parent merged
into the trunk, malformed JSON and a missing key, and `forked` is always `merge-base(x, HEAD)` and
therefore always an ancestor of HEAD. The reachable failure is the degenerate endpoint INSIDE
history: **a recorded parent whose commit CONTAINS this branch forks at HEAD**, a base equal to HEAD
makes the diff the uncommitted working tree alone, and the gate answers *no changed tests - nothing
to prove* at **exit 0 over every file the branch changed**. Reproduced twice. **The trigger is a
condition, not a list of shapes: it fires whenever HEAD is an ancestor of the recorded parent's
commit** - reflexively, so a parent sitting exactly ON HEAD counts. Ordinary states that satisfy it
include metadata still naming the branch ABOVE after a hand retarget, and a branch with no commit
of its own yet whose parent's tip IS HEAD; there are others, and counting them would be the mistake
this arm exists to record, in a second spelling. A parent STRICTLY behind HEAD cannot fire, and
strictly is the load-bearing word: merging `main` into a branch that has a commit of its own leaves
`main` a strict ancestor of the merge commit, so the fork point is `main`'s own tip and this arm is
not reached - while `main` FAST-FORWARDED onto that same branch satisfies *ancestor* without the
strictness, and fires. It is `causality::stack::Origin::Contains` now, refused AHEAD of the
equality because the equality passes for it (`merge-base(named, HEAD)` is `named` whenever named is
an ancestor of HEAD, and it always is). **The transferable half: a guard against a degenerate COMMIT
that compares NAMES enumerates one spelling of one input** - the first version did exactly that, and
it was untested glue, which is what let the enumeration stand.

**What is STILL not asked, and a correct base does not rule it out:** whether the reverted
implementation is something the measured test could even read. #293's pairing was wrong in that
second way too - a `-cli` page test against an `xtask` change - and #358's second candidate shape
(refuse a pairing across packages that do not depend on each other, from `cargo metadata`) is
untaken, because it needs the frequency measurement over real branch diffs first.

**A MOVED TEST USED TO READ AS AN ADDED ONE, which made the failing direction reachable from the
refactor this file recommends.** Move a test into a new file and its subject is unchanged: green on
base, and the verdict was `FAILED - green against base behaviour` about a defect that does not
exist. The gate asks the base tree now - *did a `.rs` file this diff ALSO TOUCHED already have a
function of that name at the base commit?* - and a green run over a scope that was ENTIRELY already
there is `INCONCLUSIVE - these tests were not ADDED here` (exit 3). A MIX still fails, because the
tests that were new passed both ways, and the verdict names the moved ones as tests it is not
about. **Two limits:** the search is `fn <name>(` restricted to the diff's own paths, so a move
whose source file is not in the diff reads as an addition (the old answer); and a genuinely new
test whose name collides with something in the same diff turns a failure into an exit 3.

**The classification is no longer over `.rs` only.** A page, a justfile recipe or a nix file is the
IMPLEMENTATION of every test that reads it, so those are reverted like any other - which is what
makes a documentation-driven suite provable at all; it used to read as *tests changed but no
implementation did*, a pass that proved nothing. **A build input is the exception and is named
rather than reverted** (`Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.cargo/`): reverting a
manifest changes what cargo RESOLVES, and a test file held at HEAD needing a dependency this branch
added would stop compiling. So a manifest-only implementation change still gets no red-before-green
verdict - it is named as `not reverted:` on whichever arm the run lands on. What it no longer does is
pass in silence over a module of tests it put into the build: see the feature-table paragraph above.

**THE SHARED TARGET DIRECTORY WAS A HOLE, and the fix for it is worth reading for the trap rather
than the hole.** Both runs share `CARGO_TARGET_DIR`; cargo sees ONE unit - same package names, same
relative paths, and the metadata hash carries neither tree's path - and decides freshness by mtime.
Measured on cargo 1.100.0-nightly over a synthetic two-crate workspace in the gate's own sequence,
root at `f() -> 1` and worktree at `f() -> 999`: the base run printed `Finished in 0.01s`, compiled
nothing, and answered `ok` over source that says 999; and a warning present only in the worktree was
**re-emitted by the next run at the root**, quoting a source line the root tree does not have. Cargo
replays a fresh unit's saved diagnostics, so a verdict could be manufactured out of the previous
run's output - and under `-D warnings` a replayed warning IS that run's failure.

**THE TRAP: `cargo clean` WITH A PACKAGE SELECTION AND NO `--profile` CLEANS `dev`, AND THIS GATE
BUILDS `ci`.** So the first version of the removal ran, exited 0, removed nothing either run would
reuse, and the whole sequence above reproduced straight through it - caught in review, not by any
gate. Measured against a tree built only at `ci`: `cargo clean --workspace --dry-run` says
`Summary 0 files`, and `--profile ci` says 57. The removal names the profile now, from
`warm_start::WARM_PROFILE` rather than a fourth spelling of `ci`, and
`causality::isolation::Isolated` carries the directory, the tree AND the profile it cleaned while
`runner::nextest` reads all three out of it - so a clean of one profile cannot license a run at
another, and a run built with no removal at all does not compile. **The transferable rule, which
this file already states for `file`, `echo` and `grep -c`: an `Ok` from a subprocess is not evidence
that the side effect happened.** The witness reads cargo's own `Removed <n> files` back and the gate
prints it, so `isolated: removed 0 …` on a warm directory is visible rather than inferred.

**What it costs and what it does not reach.** The removal is 0.3 s and took **442 files / 2.0 GiB**
out of a warm `target/causality-target` on this workspace; the dependency closure is untouched
(measured: the registry dependency was not recompiled) and the warm-start stamp survives, so
`warm_start::profile_for` still answers `ci`. **The bill is our own crates compiled once per run** -
which is what the sharing comment always claimed the gate paid. It is bounded to what cargo calls a
workspace MEMBER at that one profile, so anything else in that directory can still be stale, which
is why *remove `target/causality-target`* is still the last-resort remedy the gate prints. Two runs
of ONE tree still share artifacts, which is cargo's ordinary path and the whole point of sharing.

**A TEST-FILE SPLIT MAY DECLARE ITSELF, AND THE DECLARATION IS CHECKED RATHER THAN BELIEVED.** The
1000-line cap makes splitting a near-cap test file necessary, and the remedy above - move the
harness, leave every assertion where it is - works exactly once: a file left at 892 lines carrying
29 assertions and its imports has no lever left. `Cleanup-Split: <path>` as a commit TRAILER says
*this commit moves test code and changes none*, and `causality::relocation` is the check that holds
the claim. Five conditions, all of them: every path GIT says changed reached the diff reader and is
compiled Rust; every changed line except a BLANK one is test code - an added line in the
post-image, a removed line in the BASE image; every added `mod <name>;` resolves to a file this
diff contains; and the code-line multiset is equal on both sides, keyed on the TRIMMED line outside
a string literal and on the RAW line inside one. The only lines that may be in surplus are a
`#[cfg(test)]`, a `mod` declaration and a `super::`-relative `use` - and only on the ADDED side,
which is what makes a re-pointed import a refusal rather than a wash. The verdict is
`nothing to measure - a declared test-file cleanup`, exit 0. **Trailer present and any one of those
conditions broken is a FAILURE** - *the `Cleanup-Split:` trailer claims a cleanup this diff is not*,
naming every line that broke it - so the trailer narrows what may pass and never disables
red-before-green. **Trailer absent changes nothing at all**, which is the half that makes it not a
loophole: the same pure diff without the trailer reaches exactly the arm it reached before. Trimmed
rather than raw because a test leaving `mod tests { .. }` for its own file loses an indentation
level; keyed on the line's TEXT rather than on a count because a reworded assertion holds the count.
A commit trailer rather than a flag or an allowlist entry, for three reasons that are each one
alternative's failure: *one-time* becomes a property of the object, so there is no entry anyone must
remember to delete; it is visible in `git log` and in review forever, which a flag typed once into a
shell is not; and the venue running the gate cannot supply it, so CI and a hand run read the same
claim off the same commit.

**MEASURED BY ATTACK, on one 998-line file split 998 -> 760 + 242 five ways, because a gate nobody
has seen refuse is not known to refuse.** The point of the table is the two columns together: the
trailer is neither necessary nor sufficient on its own.

| The diff | With the trailer | Without it |
| --- | --- | --- |
| moves every line, changes none | `nothing to measure` · **0** | `FAILED - the tests this diff added did not run on base` · **1** |
| + one added `#[test]` | `FAILED - … claims a cleanup this diff is not` (`+1 -0` per unbalanced line) · **1** | unchanged - `Unclaimed` is a no-op arm |
| one assertion REWORDED, count held | `FAILED - …` naming both spellings (`+0 -1` and `+1 -0`) · **1** | unchanged |
| + one production line | `FAILED - …` naming it twice: `not test code: …lib.rs:95 added at head` AND `did not balance` · **1** | unchanged |
| one assertion DELETED | `FAILED - …` naming the missing line `+0 -1` · **1** | unchanged |

The right-hand column's *unchanged* is structural rather than measured, and the distinction belongs
here: `Relocation::Unclaimed` is an empty match arm, so an untagged run executes the same code it
always did - held by `the_trailer_is_necessary_and_the_same_pure_move_without_one_changes_nothing`
and by the diff, not by four more seven-minute runs. **Only the first row's right-hand cell was
measured end to end**, and it is the one that had to be: it is the failure the trailer exists to
answer.

**WHAT A PURE-RELOCATION PASS DOES NOT PROVE.** That the diff moved test lines is the whole of it.
It says nothing about whether those assertions are any good, and nothing about behaviour - there is
no behaviour in the diff to be about. It does not run the head suite either: like every arm that
answers before the proof block it returns first, and *the suite is green* is `just test`'s property
and the nix `nextest` check's, never this gate's. And **the multiset reads COUNTS, so a REORDERING
balances** - two test lines that swapped places between two test functions pass it. Production
statements cannot reorder past it, because every changed line except a blank one has to be test
code in its own image; what stays in reach is test code shuffled within test code, which smuggles
no untested change in. **The surviving exemption is an added `super::`-relative import**, which can
change which name a byte-identical assertion resolves to - the verdict NAMES every exempt line for
that reason, so it is a thing a reviewer reads rather than a thing nobody can see. A `#[path]`
declaration reads as unresolved, which is a false REFUSAL and the direction this is allowed to be
wrong in. The uncommitted case is the carrier's own limit: `git diff <base>` compares base
against the WORKING TREE, so a hand run over an uncommitted split has a diff and no message to
declare it with. That direction is closed on purpose - a claim that is not in a commit is not in
review either.

**AND THE PREMISE THE TRAILER WAS ASKED FOR ON IS HALF FALSE, measured on that same split.** *Every
new test-bearing module must be declared from the file being reverted, so the orphaning failure is
unavoidable for any assertion-extraction from a test file* is not true: **the DECLARATION'S FORM
decides it.** Same file, same assertions moved, nothing varying but how the new module is declared
and whether the new file itself reads as test code:

| The split, otherwise identical | The verdict | Exit |
| --- | --- | --- |
| `#[cfg(test)] mod spans;`, new file carries no `#[cfg(test)]` | `FAILED - a tests-only diff added a test with no Claim-Cell: declaration` | 1 |
| bare `mod spans;`, new file carries no `#[cfg(test)]` | `NOT MECHANICALLY SEPARABLE` | 0 |
| bare `mod spans;`, new file carries `#![cfg(test)]` | `FAILED - the tests this diff added did not run on base` | 1 |

`causality::attributes::says` is the whole reason: `#[cfg(test)] mod x;` answers `Adds::TestModule`
so the declaring file is HELD at HEAD and the declaration survives into the base tree, while a bare
`mod x;` answers `Adds::Nothing` so that file is REVERTED and the declaration goes with it. Only the
third row both reverts the declarer AND leaves the new file looking like test code, which is what it
takes to be separable and therefore measured - and therefore orphaned. **So one attribute on the
declaration removes the orphaning failure with no gate change, and the first row is what it then
reaches: the moved assertions are added tests, refused without a `Claim-Cell:`.** The
`Cleanup-Split:` trailer is the declaration for a commit that only moves test code.
**Read the middle row as a trap of its own:**
`NOT MECHANICALLY SEPARABLE` at exit 0 there means the new module read as PRODUCTION code - no
`#[cfg(test)]` region, not under `tests/` - so its assertions were held OUT of the proof and that
exit 0 covered nothing. **The first row used to be a trap of the same shape - `tests changed but no
implementation did` at exit 0, covering a genuine move nobody declared - until
`github.com/telekom/sutura#1016` made that arm ask for a `Claim-Cell:` too; a `Cleanup-Split:`
trailer on the same commit still reaches `relocation::decide` first and never gets here at all.**
Three rows, three different answers a reader would have predicted as one.

**AND THE GATE ALREADY KNEW IT WAS A MOVE AND FAILED ANYWAY, which is the alternative that was NOT
taken.** On that third row the run printed, before either verdict,
`already at base: <name>  (a `.rs` file this diff also touched had it - a MOVE, not an addition)`
for all four tests in scope and then `Every test in scope is one of those, so a green base run
proves nothing here` - `provenance::Moved::Wholly`, computed before the base run and passed into
`classify_base` - and still exited 1. The reason is narrow: `classify_base` consults `moved` only on
the SUCCEEDED branch, so `BaseOutcome::GreenAfterAMove` catches a move whose base run went green and
`BaseOutcome::NotRun` - the filterset matching nothing, which is what orphaning produces - never
reads it at all. Teaching that one arm to answer `Inconclusive` for `Moved::Wholly` is a three-line
change reusing a discriminator this gate already trusts, and it would fix the untagged case with no
declaration at all. **It was rejected deliberately**, on two grounds worth keeping: it is a SILENT
computed exception where the decision asked for a declaration a human makes and review can see, and
it would break *trailer absent changes nothing* - the property that makes the trailer's own check
meaningful. If that trade is ever revisited, this paragraph is the measurement it starts from.

**AND THE FIRST VERSION OF THAT CHECK INHERITED A HEURISTIC AS A PERMISSION, which is the most
transferable thing on this page.** Conditions 3 and 5 both delegated *does this line do anything* to
`regions::carries_no_behaviour`, whose own docstring calls itself a heuristic: it treats a blank
line, a COMMENT and an ATTRIBUTE as carrying no behaviour. That is right for the question it was
written for - is this file separable - and catastrophic as the thing that decides what may PASS.
Measured on that head with the trailer present, every one of these was exit 0, each with a
same-shape control one line away that is refused twice over:

| The diff, trailer present | Why it slipped |
| --- | --- |
| `#[serde(deny_unknown_fields)]` DELETED from the tool surface's `Query` | an attribute "carries no behaviour" - and `sutura/invariants` names that exact line as a mechanism |
| `#[ignore]` ADDED to a live test | likewise; `check-ignored-tests` censuses every `#[ignore]` against a committed baseline (`devco/ignored-tests`), so a new one not in the baseline now fails the hygiene sweep |
| **a doctest assertion ADDED in a production file** | a doc comment is a comment - so **an added test skipped red-before-green**, under a verdict printing *no assertion was added*, which is this gate's entire subject |
| the `compile_fail` doctest pinning `Secret`'s missing `Display`, DELETED | same, in the deleting direction |
| an attribute-only change in a SIBLING commit | the claim is range-wide, so it rode along |

**The repair is the shape to remember: an exemption is a SHORT LIST OF EXACT SHAPES, never a
category.** *Any attribute* waves through `#[ignore]`; *any comment* waves through a doctest; *any
`use`* waves through a re-point. Three shapes are exempt now and each is spelled out, the predicate
is `relocation`'s own rather than borrowed, and `has_non_test_additions` is left exactly as it was -
because the defect was never that predicate, it was asking it a question it does not answer.

**THREE MORE, each measured and each closed by a different mechanism.** *Trimming is whitespace-blind
inside a string literal*, and an expected-output fixture is exactly what a test asserts on - so the
region lexer now answers which lines BEGIN inside a literal and those are keyed on their raw text,
blank ones included. *A re-pointed import* changes what a byte-identical assertion asserts - so the
scaffold surplus is added-side only, which leaves the removed half of a re-point with nothing to
balance against. *An added `mod legacy;` beside an untouched `legacy.rs`* compiles a whole module of
pre-existing tests, and `scoped`'s refusal for that shape sits AFTER this arm - so a declaration
that resolves to no file in the diff is its own refusal here. **The general lesson in the third one:
an arm that answers EARLY inherits none of the refusals that come later, so every one of them has to
be re-asked or re-established.**

**AND THE DIFF READER NEVER SEES A DELETED FILE, which is pre-existing and was newly asserted over.**
`causality::diff` builds from the POST-image, so a file this branch `git rm`'d has no entry at all -
its `+++` is `/dev/null`, and `worktree::touched`'s own docstring says so. A 785-line test file with
29 tests could therefore be deleted under *this diff MOVED test code and changed none*, because not
one of its lines was ever read. Git's `--name-only` list is a second input now, and **any path git
says changed that the reader produced no entry for is a refusal** - which is broader than deletions
on purpose, because the next shape that reader cannot see gets the same answer. **The question worth
carrying: for any check that iterates what a reader produced, what does the reader NOT produce?**

**AND THIS CHANGE BROKE THE CAP IT EXISTS TO MAKE SURVIVABLE, which is the cheapest demonstration
of the whole problem.** Adding the literal lexer took `causality/regions.rs` over the cap - 1007
lines at the commit that added it, and nothing under `xtask/` may be listed in
`devco/max-lines-ignore`. It happened TWICE in one branch: the review round's own test cell took
`relocation.rs` over as well. Both splits are the rule on this page applied to itself -
`regions/literals.rs` and `relocation/probe.rs` each carry **implementation or fixtures only**,
never a `#[test]`, because a file that adds one is held at HEAD while the file declaring
`mod x;` is reverted, so the declaration would outlive its target. That is what keeps the verdict
on this branch `NOT MECHANICALLY SEPARABLE` rather than the exit-3 `DidNotCompile` a
tests-carrying split produces. **And the trailer could not help either time**, which is the honest
boundary: a commit that adds a lexer or a test cell is not a pure relocation, so its own check
refuses the declaration. **No live line count is written here on purpose** - `cargo xtask
max-lines` answers it, a number copied into guidance rots, and this page has now been wrong about
one.

**A TWO-SIDED PROPERTY ASKED ON ONE SIDE PASSES HALF ITS TESTS, and the literal fix shipped that
way.** *Is this line's whitespace part of a string's value* is two questions, not one: a line that
BEGINS inside a literal carries its LEADING whitespace as value, and a line that ENDS inside one
carries its TRAILING bytes. They are different lines - the line that OPENS a multi-line literal
begins outside it - so a lexer asking only *did this line begin inside* trimmed the opening line's
trailing bytes away, and dropping two trailing spaces from an expected-output fixture was **exit 0**
under *the multiset is equal on both sides, so this diff MOVED test code and changed none*. The
repair is the same lexer asked on both sides of the feed, and keeping the two answers APART is what
still lets a relocation dedent that line - its leading margin is code layout, its trailing margin is
value. **The transferable question: for any property of a span, does the check ask it at both
edges?** The first version of the fix was reviewed, tested and wrong in the half nobody probed.

**AND A MUTATION TABLE IS NOT A CENSUS. A table proves the cells you chose; a census finds the one
you did not.** An 8-mutation census over this check killed 7 by name and left one alive: widen
`relocation`'s position check to exempt any `#`-prefixed line and **all sixteen tests still passed**,
because every one of them reached the multiset instead. The gap was exact - position is the SOLE
refusal for an ATTRIBUTE moved out of production into a test file, since removing it once and adding
it once BALANCES - so the comment half of that claim was asserted and the attribute half was not.
**That is `#636`'s own finding one level down**, an exemption widening into a permission, which is
why it earned the same treatment: a regression cell, measured to fail under exactly that mutation
and under no other. The cell asserts the multiset is NOT doing the work, so it cannot be satisfied
for the wrong reason.

**A cell trailer on a merge commit is refused** by `refusals::report_merged_trailers`, which
`causality::run` calls before any trailer reader: a `Claim-Cell:`, `Weakens-Test:`, `Live-Cell:` or
`Cleanup-Split:` line on a merge commit of `base..HEAD` exits 1, because the squash drops a merge
commit's message. A line matches as each reader's first filter does, trimmed and then prefixed by the
trailer. Re-cut the merge as a linear commit. It reads parent counts, not the repository's merge
settings, so it assumes squash merges.

## The Live-Cell trailer

`Live-Cell: <test-fn-name> <system> <ci-job>` moves a `crates/sutura-app/tests/` matrix cell out of
the offline scope, as an `#[ignore]` would, when its changed lines run only for a data system
unavailable offline.

| Shape | Answer |
| --- | --- |
| `<system>`'s `Unavailable` entry has no `runs_in: Some("<ci-job>")` | refused |
| `<ci-job>` is neither a job under `jobs:` in `ci.yml` (or in the `qa.yml` it calls) nor a QA suite id in `devco/ci-suites.json` | refused |
| the cell's own run at HEAD, captured, prints no `exempt: <system> from Unavailable` line | refused - that run is the checkout as it stands, so an uncommitted edit is what it reads |
| the name is also a `Claim-Cell:` | refused - the mutation is the proof |
| the cell is outside `crates/sutura-app/tests/` | stays in scope, so the ordinary proof answers |
| a per-system macro cell | every system's row leaves, the offline ones too - the name is bare |

**What it does not hold:** whether the changed lines run only for that system, and whether the job
selects the cell - review holds both. The job skips a fork or a Dependabot pull request, and
`ci-aggregate` requires it only on any other same-repository pull request or a merge group that
selects its category, so elsewhere nothing that
gates a merge measures a live cell. A cell whose subject is test code that runs offline is not a live cell.

## The Claim-Cell trailer

`Claim-Cell: <test-fn-name>` says the test pins behaviour the base tree already has, so it cannot be
red on base; its proof is the killing mutation at `devco/claim-mutations/<test-fn-name>.patch` -
production lines only, no test line, no new file - which must fail the cell by its own assertion.
What `causality::claim::validate` holds:

| Shape | Answer |
| --- | --- |
| trailer on the commit that ADDS or MODIFIES the test | measured by its mutation. MODIFIED is `Scan::of`'s answer through `super::edited`: an added line in the test's own span, or in a same-file `#[cfg(test)]` helper it calls (#1286 declared five edited cells this way) |
| trailer on a commit that neither adds nor modifies that test | `not added:` (*its commit added or modified no such test*) - read PER COMMIT, so the trailer sits on the commit that adds or edits it |
| trailer, no committed patch | `no patch:` |
| an EDITED test, renamed | a rename counts as added: `Claim-Cell: <new-name>` on the renaming commit. The old name reads as a deleted test, so the range also carries `Weakens-Test: <old-name> - <reason>` (`causality::weakens`), or causality exits 1 |
| an EDITED test, not renamed, green on base, undeclared | refused by name on the tests-only and the separable arm - `AddedTest::is_edited` keeps it a pin, never a move (`a_modified_test_green_on_base_beside_an_implementation_change_is_refused`): declare it on the editing commit |

**Exit 3 (`INCONCLUSIVE`) is not a verdict.** Quote it verbatim and supply a hand mutation table in
its place - each mechanism removed, and the cell that goes red. Exit 1 `the base does not compile
with nothing held back` is not that case: declare each test it names.

**Never turn causality green by reverting an ordinary changed test** - that deletes the evidence
rather than supplying it. After independent killing-mutation proof, a file whose only changes are
accepted claim-test bodies may follow the existing held-file retry; ordinary cells remain at HEAD.
`Separable::after_claims` requires identical bytes outside existing private bare-test bodies and
refuses visible references or external modules. It uses the gate's lexer, without macro expansion.

**A hollow green, measured once and not yet refused:** a range whose only other change is an
untrailered patch under `devco/claim-mutations/` answers `NO BASE BEHAVIOUR TO COMPARE AGAINST` with
`measured: 0 of N` and exits 0, because the patch reads as a new implementation file. Read the
`measured:` line, not the exit code.
