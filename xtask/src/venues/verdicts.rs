//! What a VERDICT cell has to be consistent with, once `page` has classified it and `rows` has
//! established that the row it sits over can be judged at all.
//!
//! The fourth seam `venues.rs` has been split on, and the same 1000-line gate forced it: the
//! anchor rule below took the file over the unexemptable limit, and nothing under `xtask/` may be
//! listed in `devco/max-lines-ignore`. Split HERE because these two functions are the only ones
//! there that read a verdict against the TREE - the invocation set and the test-task set - rather
//! than against the page.
//!
//! # Why each of these rules exists, and the limit each does not reach
//!
//! * **A test that is WRITTEN and has never run says `unrun`, and its venue's section has to use
//!   that word.** The verdict exists because `can` was carrying two states that a reader cannot
//!   tell apart and a citation must: *the standing test lives in another venue* and *the standing
//!   test lives here and nothing has run it*. The second is not evidence for anything, and the
//!   first is. Before this, a venue in that state had to say `can` and explain itself in prose -
//!   which put the difference exactly where nothing reads it.
//! * **A venue CI INVOKES may not say `unrun`**, which is the half review found missing and the
//!   reason [`super::sources::invoked`] exists. The three page-shaped rules above hold a spelling; not one of them
//!   reads whether a run has happened, so the transition out of `unrun` was still held by recall -
//!   and the concrete failure was cheap to reach: wire the leg into a job, watch it go green on
//!   every push, and the page goes on telling its next reader that nothing has run it while
//!   `just validate` stays green. So the venue's `Reached by` task is now resolved against every
//!   `just <task>` and `nix run .#<app>` the workflows, the local composite actions and the shared
//!   `nix/` shell invoke - the same three places `crate::workflows` scans, through the one walk
//!   both gates share, for the reason `crate::workflows::sources` gives - and an `unrun` cell
//!   whose venue is among them is refused.
//!
//!   **The limit, stated where the claim is:** what this reads is an INVOCATION, not a green run.
//!   A wired job that always skips still reddens the cell, and a run somebody did by hand is
//!   invisible to it - so *`unrun` is no longer honest* is mechanical, and *`yes` is earned* stays
//!   review's, with the run named beside it. That is one half of a two-sided rule, and it is the
//!   half whose failure was silent.
//! * **A venue CI DOES invoke, whose run nobody has seen, says `wired`** - the state the rule above
//!   left with nowhere to go. `unrun` and `yes` were the only two ends of that transition, and the
//!   change that wires a leg into a job is not the change that can produce its first green run: the
//!   run happens after the push. So a correct wiring had exactly two moves, one refused by the rule
//!   above and one an overstatement, which is a gate that can only be satisfied by a lie. Measured
//!   on telekom/sutura#287: wiring `nix run .#bigquery-two-principals` into `ci.yml` reddens
//!   `check-venues`, and the leg cannot be green because the five values it is pointed at do not
//!   exist yet. `wired` says *something reaches this and no run has been observed*, and it is
//!   **not citable** - it counts exactly as `unrun` does towards a row having a reason to exist,
//!   and exactly as `unrun` does towards a claim being answered, which is not at all.
//!
//!   **Its two rules are `unrun`'s pointing the other way**, so the pair cannot both be satisfied
//!   and neither can be satisfied vacuously: the section has to use the word, and a `wired` cell
//!   whose venue CI does **not** invoke is refused - because the honest state for a venue nothing
//!   reaches is `unrun`, and a `wired` that nothing reaches would be the softer spelling this whole
//!   vocabulary exists to refuse.
//!
//! **The split moved no assertion**, which is what `.agents/skills/sutura/gates/causality-plan.md` prescribes: the
//! causality gate never reverts a file that adds a `#[test]`, so moving tests out of `venues.rs`
//! would orphan them and read as green-against-base. Every `#[test]` stayed there; only these two
//! readers moved.

use std::collections::BTreeSet;

use super::PAGE;
use super::page::{CITABLE, ON_DEMAND, Venue, section_body};
use super::sources::cited_invocations;

/// Everything the two un-citable verdicts have to be consistent with, for the venues stating them.
///
/// Together rather than beside the other page rules, because these are the whole difference
/// between `unrun`/`wired` being tokens and being caveats, and they fail in opposite directions:
/// one catches a cell whose section never explains it, the others a cell that has stopped being
/// true - in either direction, since `unrun` expires when CI reaches a venue and `wired` is not yet
/// earned until it does.
pub(super) fn transition_problems(
    text: &str,
    listed: &[Venue],
    unrun: &BTreeSet<&str>,
    wired: &BTreeSet<&str>,
    invoked: &BTreeSet<String>,
) -> Vec<String> {
    let mut problems = Vec::new();
    // The shared half: a cell stating one of these has to say the same word in its own SECTION.
    // One loop over both, because the argument is identical and two copies of it would be two
    // places for the wording to drift - which is the failure this whole module is about.
    for (word, venues) in [("unrun", unrun), ("wired", wired)] {
        for venue in listed.iter().filter(|venue| venues.contains(venue.name.as_str())) {
            if !section_body(text, &venue.name).is_some_and(|body| body.contains(word)) {
                problems.push(format!(
                    "{PAGE}: `{}` says `{word}` in the matrix and its own section never uses that \
                     word - the cell is where the state is read and the section is where it is \
                     explained, and a section that explains it in other words is how the two came \
                     apart",
                    venue.name
                ));
            }
        }
    }
    for venue in listed.iter().filter(|venue| unrun.contains(venue.name.as_str())) {
        // **A venue CI INVOKES may not say `unrun`**, which is the half the page-shaped rules do
        // not hold. They read a spelling; none of them reads whether a run has happened, so a leg
        // wired into a job could go green on every push while this page went on saying nothing had
        // run it - green `just validate` included. The `Reached by` cell is the venue's own answer
        // to *what reaches me*, so it is what gets resolved.
        //
        // THE LIMIT, and it is why this is stated here as well as in the header: an INVOCATION is
        // not a green run. A wired job that always skips reddens this too, and a hand-run is
        // invisible to it. What is mechanical is that `unrun` stops being honest; that `yes` is
        // EARNED stays review's.
        let reached_by_ci: BTreeSet<String> = cited_invocations(&venue.reached)
            .into_iter()
            .filter(|name| invoked.contains(name))
            .collect();
        if !reached_by_ci.is_empty() {
            problems.push(format!(
                "{PAGE}: `{}` says `unrun` and CI invokes {reached_by_ci:?} - `unrun` is a test \
                 that EXISTS and has not been run, and a venue a job reaches is no longer in that \
                 state. Either the run has happened and the cell is `yes` with the run named in \
                 the section, or nobody has seen one yet and the cell is `wired`, or the job does \
                 not reach this venue and its `Reached by` cell ({}) is not what reaches it. What \
                 is read here is the INVOCATION and not a green run: a job that always skips \
                 reddens this too, and a hand-run is invisible to it",
                venue.name, venue.reached
            ));
        }
    }
    // And the mirror. `wired` says *CI reaches this and no run has been observed*, so a cell
    // stating it over a venue no job invokes is claiming a wiring that is not there - which would
    // make `wired` a spelling of `unrun` that skips `unrun`'s own expiry rule.
    for venue in listed.iter().filter(|venue| wired.contains(venue.name.as_str())) {
        // A job reaches it, so it does not run nowhere. Two cells of one row contradicting each
        // other is the shape the `yes`/`can` guard above was found missing.
        if venue.runs_nowhere() {
            problems.push(format!(
                "{PAGE}: `{}` says `wired` and its own `Where it runs` cell says `{}` - `wired` is \
                 *a job reaches this*, so the two cells of this row contradict each other. A venue \
                 that runs nowhere and has a written test is `unrun`",
                venue.name, venue.runs
            ));
        }
        let reached_by_ci: BTreeSet<String> = cited_invocations(&venue.reached)
            .into_iter()
            .filter(|name| invoked.contains(name))
            .collect();
        if reached_by_ci.is_empty() {
            problems.push(format!(
                "{PAGE}: `{}` says `wired` and CI invokes nothing its `Reached by` cell ({}) \
                 names - `wired` is *a job reaches this and no run has been observed*, so a venue \
                 no job reaches is `unrun` instead. Either the wiring is missing from the \
                 workflows or the `Reached by` cell does not name what reaches it",
                venue.name, venue.reached
            ));
        }
    }
    problems
}

/// Every `yes` cell over an on-demand venue whose section never says a run was observed, or still
/// carries the word for a state the cell no longer states.
///
/// **The gap `unrun`/`wired` left, found the same way they were: a cell can move and the section
/// can stay still.** Both un-citable verdicts tie their word to their venue's own section through
/// [`transition_problems`], so a cell drifting from the prose beside it is refused - but `yes` had
/// no such tie at all. A row can move from `wired` (or `unrun`) to `yes` in one edit to the matrix
/// while its section still reads as the state the cell left, and `check-venues` had nothing that
/// read the section for a `yes` cell to disagree with. The fixture below carries exactly that
/// shape: a `yes` cell over a venue whose section still says `unrun`.
///
/// **Two rules, only for a venue that runs `a GitHub environment` - on demand.** An `in process`
/// venue is answered on every push, so its own token already says what holds a `yes` there - see
/// [`anchor_problems`]'s header for why that rule is not universal, and the reason repeats here
/// unchanged. An on-demand `yes` is different in kind: nothing but a job's own run makes it true,
/// so the section is the only place that run can be named at all.
///
/// 1. The section has to name a run somebody **observed** - the word this page already uses to say
///    the opposite (`wired`'s own definition: *no run of it has been observed*), so adopting it for
///    the positive case reuses a word the page's own header already carries rather than inventing a
///    second one. Because *what a green run means* is review's question, the run has to be NAMED
///    beside the word: the section must carry `observed` in a sentence that is not a denial, AND
///    either a GitHub Actions run link (`actions/runs/` followed by digits) or an ISO date
///    (`2026-01-01`). A sentence that says `No run has been observed…`, `not observed` or
///    `never observed` is the opposite of a held `yes` and refuses with the rest - the same limit
///    [`transition_problems`] states for `unrun` and `wired`: a word and a shape are read, and
///    what they mean stays review's.
/// 2. The section may not still say `unrun` or `wired` - the two words a cell in either of those
///    states is required to carry. A `yes` cell whose section keeps one of them is not a rewording
///    away from that state, it is still IN it, wherever the matrix now says.
///
/// **The limit, stated where the claim is: this reads a WORD and a SHAPE, not a run.** A section
/// can say *observed on 2026-01-01* over a run nobody performed, and this passes it - exactly as
/// `unrun`'s expiry rule cannot see a job that always skips. What is mechanical is that a `yes`
/// cell can no longer sit over a section with nothing beside it, over one still describing the
/// state the cell left, or over one denying the run outright; that *the named run is real and
/// answers this claim* stays review's, as it already did for every citable cell before this.
pub(super) fn citable_problems(text: &str, listed: &[Venue], answered: &BTreeSet<&str>) -> Vec<String> {
    let mut problems = Vec::new();
    for venue in listed
        .iter()
        .filter(|venue| answered.contains(venue.name.as_str()) && venue.site() == Some(ON_DEMAND))
    {
        let body = section_body(text, &venue.name).unwrap_or_default();
        // An on-demand `yes` has to name a run somebody OBSERVED: the word, positive rather than
        // denied, AND a run link or an ISO date beside it. A negation that still carries `observed`
        // and a date (`No run has been observed on 2026-09-14`) would satisfy a bare substring
        // check while stating the opposite of a held `yes` - review found that passing, so both
        // halves are read.
        let observed_positive = has_positive_observed(&body);
        let run_named = contains_run_link(&body) || contains_iso_date(&body);
        if !observed_positive || !run_named {
            problems.push(format!(
                "{PAGE}: `{}` states a verdict only a run can earn ({CITABLE:?}) and runs in `{}` \
                 - ON DEMAND, so nothing but a job's own run makes that true - and its own section \
                 never names a run somebody OBSERVED \
                 holding it: it must say `observed` in a sentence that is not a denial (not \
                 `No … observed`, `not observed` or `never observed`) and carry either a GitHub \
                 Actions run link (`actions/runs/` plus digits) or an ISO date (`2026-01-01`). \
                 Either name the run that way, or the honest cell is `unrun` or `wired`",
                venue.name, venue.runs
            ));
        }
        for word in ["unrun", "wired"] {
            if body.contains(word) {
                problems.push(format!(
                    "{PAGE}: `{}` states a verdict only a run can earn and its own section still \
                     says `{word}` - such a cell has left that state, and a section still \
                     describing it is the \
                     drift this rule exists to catch: the cell moved and the prose beside it did \
                     not",
                    venue.name
                ));
            }
        }
    }
    problems
}

/// Whether the on-demand `yes`'s section says a run was OBSERVED in the positive. `.` separates a
/// sentence here; the real page's observed line (and the negation review found passing) carries the
/// whole phrase inside one period-delimited sentence. The needle lives alone in this fn so the
/// gate's fn-local substring check does not compare it against the denial phrases it widens.
fn has_positive_observed(body: &str) -> bool {
    body.split('.').any(|sentence| {
        let sentence = sentence.trim();
        sentence.contains("observed") && !denies_observed(sentence)
    })
}

/// The denial shapes a sentence may use instead of asserting a run, kept out of
/// [`has_positive_observed`] so its two needles - neither a substring of the other - sit apart
/// from the bare `observed` they widen.
fn denies_observed(sentence: &str) -> bool {
    sentence.starts_with("No ") || sentence.contains("never observed") || sentence.contains("not observed")
}

/// Whether `body` names a run through a GitHub Actions run link - `actions/runs/` followed by
/// digits, which is the one un-mistakeable spelling of *a CI job ran this*.
fn contains_run_link(body: &str) -> bool {
    const MARKER: &str = "actions/runs/";
    let marker = MARKER.as_bytes();
    let bytes = body.as_bytes();
    body.find(MARKER)
        .is_some_and(|at| bytes.get(at + marker.len()).is_some_and(u8::is_ascii_digit))
}

/// Whether `body` carries an ISO date - `YYYY-MM-DD` - anywhere, which is the other un-mistakeable
/// way a section names a run. The real page spells it `2026-08-31`, doubled in the negation line
/// this rule refuses.
fn contains_iso_date(body: &str) -> bool {
    let bytes = body.as_bytes();
    (0..=bytes.len().saturating_sub(10)).any(|at| {
        (0..4).all(|k| bytes.get(at + k).is_some_and(u8::is_ascii_digit))
            && bytes.get(at + 4) == Some(&b'-')
            && bytes.get(at + 5).is_some_and(u8::is_ascii_digit)
            && bytes.get(at + 6).is_some_and(u8::is_ascii_digit)
            && bytes.get(at + 7) == Some(&b'-')
            && bytes.get(at + 8).is_some_and(u8::is_ascii_digit)
            && bytes.get(at + 9).is_some_and(u8::is_ascii_digit)
    })
}

/// Every citable or wired venue whose citation is anchored in nothing the tree runs a test with.
///
/// **The gap this closes, and it was the last one on the page a false leg-2 `yes` fits through.**
/// `Reached by` earning a verdict meant *this cell names a task*, and for `wired` also *CI invokes
/// that task* - and CI invokes lints, builds, docs and release jobs. Both halves were recorded on
/// the page as review's, with the measurement beside them: pointing the two-keys row at a real,
/// CI-invoked, entirely unrelated lint and moving its cell passed at exit 0, and a `yes` with no
/// run ever performed passed at exit 0 because only `unrun` and `wired` read the invocation set.
///
/// **Two rules, and the SECOND one is conditioned on the run site**, which is what makes that
/// closed vocabulary do mechanical work rather than only be spell-checked:
///
/// 1. Every citable or `wired` verdict needs a cited task that RUNS TESTS. A task that runs no
///    test is not what reaches a venue whose venue-hood is a test.
/// 2. A venue that runs in [`ON_DEMAND`] additionally needs CI to invoke that task, because *on
///    demand* means a job is the only thing that can demand a run there.
///
/// **Why rule 2 is not universal, measured rather than assumed.** Requiring it everywhere refused
/// every `in process` venue, whose claims are answered on every push: this workspace's suite
/// runs in CI as a nix CHECK, and [`super::sources::invoked`] resolves `just <task>` and
/// `nix run .#<app>` - so `just test` is genuinely run by CI and is invisible to that reader. A
/// gate that reddens correct work gets disabled, and the run-site token already states the
/// difference the rule needs: *in process, every run* against *a GitHub environment, on demand*.
///
/// **What that leaves, said where the claim is.** For an `in process` venue the anchor is rule 1
/// alone, so what holds `yes` there is that the suite really is the venue - which its own token
/// asserts and nothing here proves. And for every venue, what is held is that the named task runs
/// tests, never that it runs THIS venue's tests: repointing a row at another venue's test task
/// still passes.
///
/// **A narrower anchor was measured against `justfile`'s own recipes and not built, because the
/// tree's cheapest candidate refutes it.** The `BigQuery` recipes each carry a real `cargo nextest
/// -E` filter, and one venue's own section names its standing test file, so binding a `Reached by`
/// task to a POSITIVE `binary(<stem>)`/`test(<name>)` atom naming that file looks like the
/// discriminator this gap is missing - until `bigquery-acceptance` is read against it:
/// `just bigquery-acceptance`'s filter is `not binary(exchanged_identity) and not
/// binary(cross_resource)`, a NEGATION that selects everything else in the package and never
/// positively names its own `acceptance` binary at all. A rule requiring the positive atom would
/// refuse that venue's own, true citation on today's clean tree - a check that reddens the tree it
/// is meant to start green over is worse than the limit stated above, so this is left unbuilt
/// rather than shipped wrong.
pub(super) fn anchor_problems(
    listed: &[Venue],
    citable: &BTreeSet<&str>,
    invoked: &BTreeSet<String>,
    runs_tests: &BTreeSet<String>,
) -> Vec<String> {
    let stating = || listed.iter().filter(|venue| citable.contains(venue.name.as_str()));
    let mut problems: Vec<String> = stating()
        .filter(|venue| !cited_invocations(&venue.reached).iter().any(|name| runs_tests.contains(name)))
        .map(|venue| {
            format!(
                "{PAGE}: `{}` states a verdict only a venue something RUNS may state, and its \
                 `Reached by` cell ({}) names no task that runs a test - a lint, a build or a docs \
                 job is something CI invokes and is not something a venue is proven in. Either the \
                 cell does not name what reaches this venue, or the honest cell is `unrun`. What is \
                 held is that the named task runs tests, never that it runs THIS venue's tests",
                venue.name, venue.reached
            )
        })
        .collect();
    problems.extend(
        stating()
            .filter(|venue| venue.site() == Some(ON_DEMAND))
            .filter(|venue| {
                !cited_invocations(&venue.reached)
                    .iter()
                    .any(|name| invoked.contains(name) && runs_tests.contains(name))
            })
            .map(|venue| {
                format!(
                    "{PAGE}: `{}` says it runs in `{}` - ON DEMAND - and states a verdict only a \
                     venue something RUNS may state, while no job invokes a test-running task its \
                     `Reached by` cell ({}) names. A job is the only thing that can demand a run \
                     there, so until one does the honest cell is `unrun`. An `in process` venue is \
                     run by the suite itself and is not held to this",
                    venue.name, venue.runs, venue.reached
                )
            }),
    );
    problems
}
