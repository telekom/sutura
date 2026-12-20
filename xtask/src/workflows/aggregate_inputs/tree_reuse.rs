//! A reused tree skips the graph through one switch, and the aggregate relaxes four reads for it.
//!
//! `tree-reuse` answers `reused` when an earlier green run of the pull request tested what this run
//! would: the same base, tree, head tree and commit-message trailers (`nix/ci-tree-reuse.sh`). `classify` and `identity-classify` then skip, and GitHub skips every job
//! that needs `classify`. `ci-aggregate` accepts that skip for the four reads that otherwise demand a
//! success - and for nothing else. Held here as text, because a looser spelling of any of these turns a
//! lookup bug into a green merge check:
//!
//! * the lookup job asks for a read scope only, and its lookup step runs only on a same-repository
//!   pull request, cannot fail the job, and honours `ci:full`;
//! * the two roots wait for it and are gated on exactly `reused != 'true'`, so an absent output runs;
//! * no other job reads the switch, so the skip stays in one place;
//! * the aggregate's `FRESH` read is spelled once and used by exactly the four reads, with `:-true` as
//!   its default, so a missing variable is strict;
//! * the receipt that lets the merge queue follow a reuse waits for the aggregate and needs a success.
//!
//! **Limit:** this reads `ci.yml` and the shell it runs as text. It does not evaluate the lookup, which
//! `tree_reuse/script_tests.rs` runs under a fake `gh`, and it cannot show that GitHub treats a skipped
//! required `ci` job as passing; that is observed on the first reused pull request.

use super::early_stop::condition;
use super::job_needs;
use crate::workflows::step;

const LOOKUP: &str = "tree-reuse";
const RECEIPT: &str = "tree-reuse-receipt";
const AGGREGATE: &str = "ci-aggregate";
const ROOTS: [&str; 2] = ["classify", "identity-classify"];
/// Every job allowed to read the switch: the two roots, the aggregate's input and the receipt.
const READERS: [&str; 4] = ["classify", "identity-classify", AGGREGATE, RECEIPT];
const SWITCH: &str = "needs.tree-reuse.outputs.reused";

const ROOT_IF: &str =
    "${{ !startsWith(github.event.head_commit.message || '', 'chore(release):') && needs.tree-reuse.outputs.reused != 'true' }}";
const RECEIPT_IF: &str = "${{ !cancelled() && github.event_name == 'pull_request' && needs.tree-reuse.outputs.reused == 'true' && needs.ci-aggregate.result == 'success' }}";
const FRESH_ENV: &str = "          FRESH: ${{ needs.tree-reuse.outputs.reused != 'true' }}";

/// Lines the lookup job must carry verbatim.
const LOOKUP_LINES: [&str; 5] = [
    "    runs-on: ubuntu-latest",
    "      contents: read",
    "      actions: read",
    "      reused: ${{ steps.reuse.outputs.reused }}",
    "      run_id: ${{ steps.reuse.outputs.run_id }}",
];
/// Lines the lookup STEP, not just the job, must carry: a `continue-on-error` on the checkout does not
/// stand in for the one that keeps a failed lookup from failing the job.
const LOOKUP_STEP_LINES: [&str; 6] = [
    "        id: reuse",
    "        continue-on-error: true",
    "        run: bash nix/ci-tree-reuse.sh",
    "        if: github.event_name == 'pull_request' && github.event.pull_request.head.repo.full_name == github.repository",
    "          FULL: ${{ contains(github.event.pull_request.labels.*.name, 'ci:full') }}",
    "          PR_HEAD_REPO: ${{ github.event.pull_request.head.repo.full_name }}",
];
/// The four reads the switch relaxes, as the aggregate writes them.
const RELAXED: [&str; 4] = [
    r#"require "fast checks" "$FAST_RESULT" "${FRESH:-true}""#,
    r#"require ci "$CI_RESULT" "${FRESH:-true}""#,
    r#"require "QA plan" "$PLAN_RESULT" "${FRESH:-true}""#,
    r#"require QA "$QA_RESULT" "${FRESH:-true}""#,
];

/// `line` without a trailing comment, and `None` for a comment-only or blank line.
fn code(line: &str) -> Option<&str> {
    let code = line.split(" #").next()?;
    let trimmed = code.trim();
    (!trimmed.is_empty() && !trimmed.starts_with('#')).then_some(code)
}

fn lookup(ci: &str) -> Vec<String> {
    let Some(lines) = step::job(ci, LOOKUP) else {
        return vec![format!(
            "tree-reuse rule: `{LOOKUP}` is missing - `classify` waits for it, so nothing could run"
        )];
    };
    let mut out = Vec::new();
    let step_lines = step::named_step(ci, LOOKUP, "Find an identical tested tree").unwrap_or_default();
    for want in LOOKUP_LINES {
        if !lines.contains(&want) {
            out.push(format!("tree-reuse rule: `{LOOKUP}` must carry the line `{}`", want.trim()));
        }
    }
    for want in LOOKUP_STEP_LINES {
        if !step_lines.contains(&want) {
            out.push(format!(
                "tree-reuse rule: `{LOOKUP}`'s lookup step must carry the line `{}`",
                want.trim()
            ));
        }
    }
    if lines
        .iter()
        .filter_map(|line| code(line))
        .any(|line| line.contains(": write"))
    {
        out.push(format!(
            "tree-reuse rule: `{LOOKUP}` decides a string and must hold no write scope"
        ));
    }
    out
}

fn roots(ci: &str) -> Vec<String> {
    let mut out = Vec::new();
    for root in ROOTS {
        if job_needs(ci, root) != [LOOKUP] {
            out.push(format!("tree-reuse rule: `{root}` must need exactly `{LOOKUP}`"));
        }
        if condition(ci, root).as_deref() != Some(ROOT_IF) {
            out.push(format!(
                "tree-reuse rule: `{root}`'s `if:` must be exactly `{ROOT_IF}` - an absent output has to run the graph"
            ));
        }
    }
    out
}

fn readers(ci: &str) -> Vec<String> {
    super::job_ids(ci)
        .into_iter()
        .filter(|(_, job)| !READERS.contains(&job.as_str()))
        .filter(|(_, job)| {
            step::job(ci, job).is_some_and(|lines| lines.iter().filter_map(|line| code(line)).any(|line| line.contains(SWITCH)))
        })
        .map(|(line, job)| {
            format!(
                "ci.yml:{line}  job `{job}` reads the tree-reuse switch; only {READERS:?} may, so the skip stays in one place"
            )
        })
        .collect()
}

fn aggregate(ci: &str) -> Vec<String> {
    let lines = step::job(ci, AGGREGATE).unwrap_or_default();
    let mut out = Vec::new();
    if !job_needs(ci, AGGREGATE).iter().any(|need| need == LOOKUP) {
        out.push(format!("tree-reuse rule: `{AGGREGATE}` must need `{LOOKUP}`"));
    }
    let readers = lines
        .iter()
        .filter_map(|line| code(line))
        .filter(|line| line.contains(SWITCH))
        .count();
    if readers != 1 {
        out.push(format!(
            "tree-reuse rule: `{AGGREGATE}` reads the switch on {readers} line(s); `FRESH` must be the only read, or a second input can relax a fifth check"
        ));
    }
    if !lines.contains(&FRESH_ENV) {
        out.push(format!("tree-reuse rule: `{AGGREGATE}` must carry `{}`", FRESH_ENV.trim()));
    }
    for want in RELAXED {
        if !lines.iter().any(|line| line.trim() == want) {
            out.push(format!("tree-reuse rule: `{AGGREGATE}` must carry `{want}`"));
        }
    }
    let uses = lines
        .iter()
        .filter_map(|line| code(line))
        .filter(|line| line.contains("FRESH") && !line.starts_with(FRESH_ENV))
        .filter(|line| !RELAXED.contains(&line.trim()))
        .count();
    if uses != 0 {
        out.push(format!(
            "tree-reuse rule: `{AGGREGATE}` reads FRESH on {uses} line(s) beyond the four reads, so a skip is accepted where it was not meant to be"
        ));
    }
    out
}

fn receipt(ci: &str) -> Vec<String> {
    let lines = step::job(ci, RECEIPT).unwrap_or_default();
    let mut out = Vec::new();
    if job_needs(ci, RECEIPT) != [LOOKUP, AGGREGATE] {
        out.push(format!("tree-reuse rule: `{RECEIPT}` must need `{LOOKUP}` and `{AGGREGATE}`"));
    }
    if condition(ci, RECEIPT).as_deref() != Some(RECEIPT_IF) {
        out.push(format!(
            "tree-reuse rule: `{RECEIPT}`'s `if:` must be exactly `{RECEIPT_IF}` - it records a verdict, never stands in for one"
        ));
    }
    if !lines.contains(&"    name: tree-reuse-receipt from PR run ${{ needs.tree-reuse.outputs.run_id }}") {
        out.push(format!(
            "tree-reuse rule: `{RECEIPT}`'s name must carry the run it reused, which `nix/ci-pr-verdict.sh` reads"
        ));
    }
    out
}

pub(super) fn check(ci: &str) -> Vec<String> {
    [lookup(ci), roots(ci), readers(ci), aggregate(ci), receipt(ci)].concat()
}

#[cfg(test)]
mod aggregate_tests;
#[cfg(test)]
mod queue_tests;
#[cfg(test)]
mod script_tests;
#[cfg(test)]
mod tests;
