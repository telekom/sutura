# Reading a causality verdict

The ratio, the five passes that ran neither run, and the scan that names the tests. Routed from `SKILL.md`.

**READ THE COUNT WITH THE VERDICT, never on its own.** `N of N added tests measured` beside an
INCONCLUSIVE line means the filterset NAMED N tests, not that any of them ran against base. An
inconclusive run once carried `measured:  N of N added tests measured` about twenty lines above its own
corrected `0 of N` - one output, one sentence, two numerators. **What a run prints now, in order:**
`filter:` with the filterset, then `scope:     N of M added tests named`, then the verdict carrying
`(X of M added tests measured)`. So **exactly one line per run carries `added tests measured`, and it
is the verdict's** - which is what makes grepping for that sentence safe. **Held by the compiler, not
by the wording:** the measured sentence takes an `Attributed`, whose `PerTest` carries a
`PerTestResults` witness whose field is private to `causality::base` - so `base::earned` is the only
place that can mint one, from the `BaseOutcome` variants that exist only after a base run has been
classified. A pre-run caller cannot spell a non-zero measured numerator without a compile error; that
it prints no measured sentence at all is a unit test.

**Which verdicts pass.** One of them proved something: *ok - red on base, green on head*. **Five more
pass having run NEITHER run** - `no changed tests`, `EVERY ADDED TEST IS #[ignore]d`,
`NO BASE BEHAVIOUR TO COMPARE AGAINST`, `NOT MECHANICALLY SEPARABLE` and
`nothing to measure - a declared test-file cleanup` - and every one of them asks for evidence instead:
the command you ran, the failure before, the pass after. Four of the five print a ZERO-numerator line
(`0 of 3`), because the numerator is what the filterset NAMES and that equals what was measured only
once both runs are done. The one that prints no number at all is `no changed tests`: its denominator
is zero by construction, and `0 of 0` reads as *the diff added none* rather than as *none was
measured*. This list has been wrong three times for the same reason - an arm changed shape and a
sentence carrying a COUNT was not re-counted - so **what to cite from here is the LIST, never the
number.** The citable claim is: a branch that ran the two runs prints the ratio, and a branch that did
not either says it measured nothing or had nothing to count. An author whose verdict does not match one
of these five sentences exactly should not read that as failure without checking the list first.

**INCONCLUSIVE is neither pass nor fail, and it exits 3.** "The base run named no failure" exits 3;
"the base tree does not build" exits 3 only after a held-back retry also fails; among the other exit-3 arms are those in the files beside this one (a moved test, an edited
call-site file, a base cell that never reached its tier), a claim-arm `BuildFailed` when every cause is `BuildFailed` or `NoTier`, and a green over
an unreachable revert. With nothing held back, a compile failure exits **1**: declared cells already
reached mutation proof, and each remaining test is refused by name. A transient build failure has that
same shape, so rerun before declaring a claim. `causality-base-and-venues.md` has what each venue does
with exit 3. **Everything else fails**, on two sides. The base run produced an answer that is not
evidence about the change: green against base, red outside the diff, or the added tests not running at
all. Or the scan refused before either run: no added line named a test, a test attribute it could not
read a NAME from, a declaration putting a module of tests this diff does not contain into the build, or
a HEAD run that was not green.

**Reconstructing that evidence for "not separable": restore the base's OUTPUT, not its code.** The
obvious move - paste the base file's implementation half under the head file's tests - does not compile
whenever the base spells its private items differently, which is usual for a change that introduced
one: the base module had no `Venue::advice` for the tests to call. What is behaviourally the base is
the STRING each arm produced, so put those back into the head structure,
`git checkout <base> -- <the non-test files the diff also touched>`, and run `just test`: the failures
name themselves and an unrelated red is visible as one. Revert nothing and the run over-reports green -
a justfile recipe the head added is what one of the assertions reads.

**Both runs are scoped to the tests the diff added.** The base run was once the whole suite and any
assertion failure counted, so with fail-fast one unrelated cell was the entire verdict and the tests
under test never ran - `ok - red on base` about something else. The verdict NAMES what reddened now,
and a failure outside the diff is its own answer.

**A TEST NAME IS NOT A KEY HERE.** Some of this tree's test-function names are duplicated -
`deserialization_goes_through_the_constructor` appears four times in `sutura-domain`. Measured on the pinned nextest,
`test(/(?:^|::)sums(?:::|$)/)` matches six tests in three packages, one of them a MODULE called `sums`.
So a collided failure satisfied both the filter and the name comparison, and a vacuous added test still
got *ok - red on base, green on head*. The key is now the binary or package, the module path the file
contributes, and the name.

**The generalisable half:** the filter and the comparison are two ENFORCERS of one key, not two
independent keys. A second check on the same key catches the enforcer failing and never catches the key
being wrong - so "two mechanisms" is only worth what the key is worth, and the argument to write down is
which of the two it is.

**Two smaller ways the same gate lied, both from believing a word rather than measuring it.**
`ABORT [` is nextest's WINDOWS status; Unix prints `SIG<name> [`, so a base run whose only failure was an
abort parsed to zero failures and printed *the base tree does not build* about a tree that built fine.
And a filterset naming only `#[ignore]`d tests matches nothing, which nextest reports as
`no tests to run` and exit 4 - a false RED, so ignored tests leave the scope rather than being named in
a filter or forced to run. `git grep -c -E '^[[:space:]]*#\[ignore' -- '*.rs'` counts them, and the same
command WITHOUT the anchor answers roughly twice as many across twice as many files - because most
`#[ignore` in this tree is a doc comment ABOUT one. **No figure is written here on purpose:** the
argument holds at any count above zero, so a number would only be a second thing to keep true.

**The base run shares the head run's tier, and an absent tier there is not a proof.**
`nix/with-tier.sh` starts the tiers and exports `SUTURA_DEV_REQUIRE_TIER`; the endpoint is published
under the ROOT in a gitignored file, which the base worktree under `target/` does not have. The gate
copies that file into the base worktree (`worktree::add_base_worktree`) and keeps the requirement, so a
tier-backed cell runs on base against the head run's tier and can be proven causal. `just causality` and
`nix run .#causality` both source `nix/with-tier.sh` (Postgres and ClickHouse), and `just ship-check`
calls the recipe. A scoped base cell that fails in the tier lookup - its OWN panic line,
`thread '<its name>' panicked at dev/src/provisioned.rs`, with `requirement::REQUIRED` in the message
under it - makes the whole base run INCONCLUSIVE, never red on base: two such cells were once the whole
of a base run's red, reported as proof about a change that touched neither. Green siblings are judged
first, so an added test that passed on base without a `Claim-Cell:` fails the run whatever the red ones
ended at. Only that line is read, so a cell that prints a tier-absent fixture in its own failure stays
red by its assertion. The claim arm's kill worktree gets no copy; it starts its own tier, and its kill
run asks the same predicate of the cell's own failure, only where that failure's site is
`dev/src/provisioned.rs`.

| Limit | What it costs |
| --- | --- |
| HEAD runs first, base second, on ONE tier | a cell not idempotent against tier state can be green on HEAD and red on base for a state reason - a false proof no gate holds |
| `dev/tests/provisioned.rs` asserts the discovery file's project is its own tree's | with a docker-provisioned ClickHouse in the root, the copied file names the root's project, so that file goes red on base - only when a diff scopes it |
| one test's own tier panic decides the whole base run | a real red beside it is INCONCLUSIVE too, not measured; a green sibling still fails it |
| a copy of the panic line under the failing test's OWN thread name, with the requirement below it | it reads as that test's tier panic |
| a tier cell that never calls `provisioned::here` (an opt-in skip of its own) | it still passes vacuously on a host without that tier, on base and on HEAD alike |

**A `#[cfg(test)]` ITEM IS NOT A TEST, and one attribute was the whole difference between a hard
refusal and a silent pass.** The classifier read a bare added `#[cfg(test)]` as *this file adds a test*
whatever sat beneath it, so a diff adding a test-only HELPER entered the proof and then failed to name a
test that was never there - a refusal no author could act on, since no extractor improvement reads a
name off an item that is not a test. On one real diff, with the attribute the gate exited 1 (*the added
tests could not be NAMED*); with that one line deleted it exited 0 (*NOT MECHANICALLY SEPARABLE*) over
the same ten added tests. So *fix the failure* was the wrong repair - it would have traded a loud wrong
answer for a quiet one. `causality::attributes` answers four ways now: a named test, a `mod` marker, a
`#[cfg(test)]` item that is NOT a module, or nothing. The first two are still asked to name a test, so
the marker refusal is intact; a non-module item is held at HEAD and asked for nothing, because
reverting a helper the held tests call is `DidNotCompile` and then a pass that proves nothing - over
the common case, since a helper usually exists because a new test needed it.

**A VERDICT IS OVER A SUBSET whenever anything is held back, and it says which.** A file carrying an
implementation change and a test together is held, and its own tests are deliberately outside the proof
- so `ok - red on base, green on head` was a statement about a subset while reading as one about the
change. A verdict that ran both runs carries `N of M added tests measured` and NAMES the ones it left
out, `NOT MECHANICALLY SEPARABLE` included, where the honest number is `0 of M`. It STATES rather than
FAILS on purpose, and **that decision is measured rather than argued: replayed over recent branch
diffs, every one that reached a verdict had `measured < M`**. A fail-on-mismatch rule would have
reddened every branch in the sample, and a gate that reddens correct work gets disabled. **What it
therefore is not:** nothing forces the WHOLE remainder to be proven - `7 of 8` is an instruction to run
a mutation by hand, not a mechanism - with ONE exception. A scoped test the base run produced NO
PER-TEST RESULT for (`not run at base: <name>`) proves nothing on either tree, so the gate REFUSES it by
name, after the outcome's own verdict has printed, unless `devco/causality-no-base-exemptions` lists it
with a reason. Every run refuses that file first when it is unreadable, when a line has no reason, or
when a name matches no `fn` in the working tree. Stale is judged against the tree, never against one
diff's added tests, so an entry an earlier change committed cannot refuse an unrelated later one.
**Limits:** the key is the bare fn name, so one entry exempts every scoped test of that name in any
package, and any `fn` of that name keeps it fresh; an entry whose test does produce a base result
exempts nothing and is not refused; and when the per-test lines do not account for nextest's `Summary`
the gate prints `skipped names cannot be identified safely` and refuses nothing - the outcome's verdict
stands.

**`N of N` WAS MANUFACTURED OUT OF AN INPUT THE GATE COULD NOT READ, and that is the one wording that
asserts complete coverage.** The denominator comes from a second scan over the whole diff; when that
scan refused, the added set collapsed to empty and the ratio printed `N of N` - or `0 of 0` beside
`NOT MECHANICALLY SEPARABLE`, which reads as *the diff added no tests*. Two live routes: the whole-diff
scan had **no `is_compiled_rust` filter**, so a changed PROSE page whose line begins `#[test]` was
scanned as a test file; and a changed file whose added `#[test]` the extractor could not name did the
same with no prose involved. An unestablished denominator is its own state now and says so. **The
transferable question: for every ratio a gate prints, ask what it prints when the denominator's source
answered "I do not know".**

**THE SCAN IS AGGREGATE, and that is how a subset hid.** `Scan::of` answered `Runnable` the moment ONE
provable file named a test, so a second provable file whose added `#[test]` yielded no name rode along
unmeasured with nothing in the output naming it - the common case, not a corner. It refuses now, ahead
of `Runnable`, when a file added an attribute that DECLARES a test and no name came out, and it counts
PER ATTRIBUTE rather than per file: `named > 0` ended the file's inspection, so a second unnameable
attribute BESIDE a nameable one survived the first fix one level down. The precision cost of going
per-attribute was measured first - every `.rs` file under `crates/`, `xtask/` and `dev/` walked through
the extractor and no test-declaring attribute failed to name a function - so it refuses nothing this
tree writes. **The question to ask of any aggregate answer: which input did it not need in order to say
yes?** And of any per-file one: what does a SECOND occurrence inside the file do.

**AN EXEMPTION THAT ASSERTS ITS OWN JUSTIFICATION IS NOT AN EXEMPTION.** The other unnameable shape must
not refuse - a `#[cfg(test)] mod tests;` names nothing by design and its module's own file names the
tests - so it was PRINTED as *a test module arrived here; its own file names the tests*. Nothing read
whether that file was in the diff. **A `#[cfg(test)] mod legacy;` added while `legacy.rs` sits untouched
compiles a whole pre-existing module of tests, no added line names any of them, and the declaring file
is held at HEAD so they are in BOTH trees and cannot be red on base either** - and it passed with
`1 of 1`. The refusal for exactly that cause was already in the file and fired only when no sibling
named a test, so one input had two remedies and the one that fired was the pass. The declaration is
RESOLVED now - the module's own file, `#[path]` included - and a module this diff does not contain is its
own refusal with its own remedy (state the evidence; the extractor is not at fault). **The tell to look
for: a printed sentence containing a fact, and no code that reads it.**

**ITS INVERSE PASSED IN SILENCE: which *inputs a gate does not read at all* can change what the tree
compiles.** That refusal reads a `.rs` diff. A pre-existing `#[cfg(feature = "x")] mod tests;` whose `x`
a **`Cargo.toml`-only** diff declares compiles the same whole module of tests with **zero added `.rs`
lines** - so the plan found no changed test file, answered `no changed tests - nothing to prove`, and
passed. It is the same refusal now: `causality::features` reads the feature TABLE on each side of the
base commit and subtracts, so the two causes are one verdict carrying a `Because`.

**WHY DECLARING IS THE WHOLE PREDICATE, which is the non-obvious step and the one to check if this ever
fires wrongly.** Both runs are `--all-features`, so a feature that EXISTS is on - which means the only
way a `cfg(feature)` gate can flip from off to on is for the manifest to declare a name it did not
declare before. A default set, a dependent's feature list and a workspace dependency's were all already
on in both trees. That collapses the feature graph to a set difference, and it makes the predicate
depend on a FLAG rather than on the code: a wiring assertion in `features`' own tests reads
`--all-features` out of `causality::runner` for that reason.

What the scan does not read, each in the silent direction: an implicit feature from
`optional = true`, an INLINE gated `mod tests { .. }`, `#[cfg(all(feature = "x", ..))]`, and a test in a
SUBMODULE of the enabled module. That module's header carries the table and the reason each one fails the
way it does.

**A GATE THAT SCANS A LANGUAGE MUST LEX IT, and this one read an attribute as ONE line.** A continuation
line starts with neither `#[` nor anything else the search skipped, so the downward walk from `#[test]`
stopped on `clippy::disallowed_methods,` and no name came out. Over `crates/`, `xtask/` and `dev/` that
was a handful of sites: a `#[test]` over a wrapped `#[expect(..)]`, and a wrapped `#[ignore = ".."]`
reason string - and the second is worse, because `OnlyIgnored`'s loud PASS was unreachable for them and
they entered the filterset as runnable. It was survivable only while the aggregate scan skipped such a
file in silence; the moment `Unreadable` refused ahead of `Runnable` it became a hard red sending the
author of an unrelated change to fix `xtask`. The bracket balancer is the same lexer that finds where a
`{ .. }` item ends, and an unclosed attribute is an ERROR rather than an answer. **This is the third time
in these files that a scan counted where it should have lexed** - `check-workflows`' braces,
`check-docs`' fences, and now this - so the pattern is the rule, not the instance.
