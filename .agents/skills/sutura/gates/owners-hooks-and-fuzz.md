# Owners, direction, hooks and fuzzing

Where a pin, a rule or a hook belongs, which way a gate fails, and what the fuzz legs do and do not cover. Routed from `SKILL.md`.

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
