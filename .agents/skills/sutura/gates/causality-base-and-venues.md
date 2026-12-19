# Causality: the base, the target directory and the venues

Exit 3, where the verdict is visible, how the base is chosen and what the two runs share. Routed from `SKILL.md`.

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
