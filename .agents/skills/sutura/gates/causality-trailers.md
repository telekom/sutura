# Causality trailers: Claim-Cell, Weakens-Test and Live-Cell

What each trailer declares, what the gate checks, and what an accepted declaration does not prove. Routed from `SKILL.md`.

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
