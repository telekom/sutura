# The causality gate: plan and separability

Which files the gate reverts, why a verdict can be a non-verdict, and what to do about each. Routed from `SKILL.md`.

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
