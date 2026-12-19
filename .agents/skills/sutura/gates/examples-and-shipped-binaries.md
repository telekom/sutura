# `check-examples`, `check-shipped-binaries` and `check-venues`

How each of these answered `ok` over a tree it had not read, and what closed it. Routed from `SKILL.md`.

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
