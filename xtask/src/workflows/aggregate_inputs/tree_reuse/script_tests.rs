//! `nix/ci-tree-reuse.sh` run for real against a git fixture and a fake `gh`.
//!
//! Only `gh` is replaced: it answers from files this fixture writes, and refuses a path it was not
//! told about, so a lookup that reaches for another one fails rather than passing on a default. The
//! default fixture is a reusable run; each cell changes ONE thing about it and expects the answer to
//! flip, which is what makes a cell a measurement of that guard and not of the fixture.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// One scratch directory per lookup: the cells of this file share a process under `cargo test`.
static LOOKUPS: AtomicUsize = AtomicUsize::new(0);

const FIXTURE: &str = r#"
set -eu
git init -q -b main --template= .
git config user.name Fixture
git config user.email user@example.com
git config commit.gpgsign false
git config core.hooksPath /dev/null
: "${HEAD_ONE_MESSAGE:=topic}" "${HEAD_TWO_MESSAGE:=reworded}"
printf base > f
git add f
git commit -qm base
base=$(git rev-parse HEAD)
other_base=$(git commit-tree "$(git rev-parse 'HEAD^{tree}')" -m moved-main)
printf topic > f
git commit -qam "$HEAD_ONE_MESSAGE"
head_one=$(git rev-parse HEAD)
same_tree=$(git rev-parse 'HEAD^{tree}')
head_two=$(git commit-tree "$same_tree" -p "$base" -m "$HEAD_TWO_MESSAGE")
printf other > f
git commit -qam other
other_tree=$(git rev-parse 'HEAD^{tree}')
forged_head=$(git commit-tree "$other_tree" -p "$base" -m forged)
earlier_merge=$(git commit-tree "$same_tree" -p "$base" -p "$head_one" -m merge)
other_merge=$(git commit-tree "$other_tree" -p "$base" -p "$head_one" -m merge-other)
this_merge=$(git commit-tree "$same_tree" -p "$base" -p "$head_two" -m merge-reworded)
git checkout -q --detach "${CHECKOUT:-$this_merge}"

run_head=$head_one
case "${TESTED:-same}" in
  same) tested=$earlier_merge ;;
  other) tested=$other_merge ;;
  head) tested=$this_merge ;;
  base) tested=$(git commit-tree "$same_tree" -p "$other_base" -p "$head_one" -m moved-base) ;;
  octopus) tested=$(git commit-tree "$same_tree" -p "$base" -p "$head_one" -p "$other_base" -m octopus) ;;
  forged) run_head=$forged_head; tested=$(git commit-tree "$same_tree" -p "$base" -p "$forged_head" -m forged-merge) ;;
esac
[ "${SECOND_RECEIPT:-}" != other ] || SECOND_RECEIPT=$other_merge
: "${RUN_CONCLUSION:=success}" "${RUN_STATUS:=completed}" "${RUN_PR:=7}" "${RUN_REPO:=org/repo}"
: "${RUN_AGE_DAYS:=1}" "${SKIPPED_JOB:=none}" "${QA_RECEIPTS:=1}" "${PR_REPO:=org/repo}"
: "${NEWER_HEAD:=no}" "${WORKFLOW_SHA:=$this_merge}" "${RUN_ID:=200}" "${REUSE_EVENT:=pull_request}"
: "${REUSE_FULL:=false}" "${PR_HEAD:=$head_two}" "${PR_STATE:=open}" "${PR_BASE:=main}"
: "${PULL_HEAD_REPO:=$PR_REPO}" "${PULL_BASE_REPO:=org/repo}" "${PR_LABEL:=none}" "${RUN_BASE:=main}" "${RUN_PATH:=.github/workflows/ci.yml}" "${RUN_PRS:=1}"
: "${JOBS_TOTAL_EXTRA:=0}" "${JOBS_HEAD:=$run_head}" "${REUSE_NUMBER:=7}" "${MERGE_SHA:=$this_merge}"

jq -n --arg repo "$RUN_REPO" --arg head "$run_head" --arg conclusion "$RUN_CONCLUSION" \
  --arg status "$RUN_STATUS" --argjson pr "$RUN_PR" --argjson age "$RUN_AGE_DAYS" \
  --arg base_ref "$RUN_BASE" --arg path "$RUN_PATH" --argjson prs "$RUN_PRS" '
  {workflow_runs: [{id: 100, run_number: 5, run_attempt: 1, event: "pull_request",
    path: $path, status: $status, conclusion: $conclusion, head_sha: $head,
    head_repository: {full_name: $repo},
    pull_requests: [range($prs) | {number: $pr, base: {ref: $base_ref}}],
    created_at: (now - $age * 86400 | todate)}]}' > runs.json
jq -n --arg head "$JOBS_HEAD" --arg tested "$tested" --arg skipped "$SKIPPED_JOB" \
  --argjson receipts "$QA_RECEIPTS" --arg second "${SECOND_RECEIPT:-}" --argjson extra "$JOBS_TOTAL_EXTRA" '
  ["classify", "identity-classify", "ci", "ci-aggregate"] + ([range($receipts)] | map("QA checkout (\($tested))"))
  + (if $second == "" then [] else ["QA checkout (\($second))"] end)
  | map({name: ., head_sha: $head, run_attempt: 1, status: "completed",
      conclusion: (if . == $skipped then "skipped" else "success" end)})
  | {total_count: (length + $extra), jobs: .}' > jobs.json
moved=$head_two
[ "$NEWER_HEAD" = no ] || moved=$head_one
jq -n --arg repo "$PULL_HEAD_REPO" --arg base_repo "$PULL_BASE_REPO" --arg head "$moved" --arg state "$PR_STATE" \
  --arg base "$PR_BASE" --arg label "$PR_LABEL" '
  {state: $state, base: {ref: $base, repo: {full_name: $base_repo}},
   head: {repo: {full_name: $repo}, sha: $head},
   labels: (if $label == "none" then [] else [{name: $label}] end)}' > pull.json

gh() {
  [ "$1" = api ] || return 2
  case "$2" in
    repos/org/repo/pulls/7) cat pull.json ;;
    'repos/org/repo/actions/workflows/ci.yml/runs?event=pull_request&status=success&branch=topic&per_page=100') cat runs.json ;;
    'repos/org/repo/actions/runs/100/jobs?filter=latest&per_page=100') cat jobs.json ;;
    *) printf 'unexpected gh call: %s\n' "$*" >&2; return 99 ;;
  esac
}
export -f gh
export GH_TOKEN=unused EVENT=$REUSE_EVENT FULL=$REUSE_FULL PR_NUMBER=$REUSE_NUMBER PR_HEAD_SHA=$PR_HEAD \
  PR_HEAD_REPO=$PR_REPO HEAD_REF=topic GITHUB_REPOSITORY=org/repo GITHUB_SHA=$MERGE_SHA \
  GITHUB_WORKFLOW_SHA=$WORKFLOW_SHA GITHUB_RUN_ID=$RUN_ID GITHUB_OUTPUT="$PWD/out"
: > out
bash "$SCRIPT"
cat out
"#;

struct Answer {
    exit: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Answer {
    /// The script's `GITHUB_OUTPUT`, which `cat out` appends after its own log line.
    fn reused(&self) -> bool {
        self.stdout.lines().any(|line| line == "reused=true")
    }
}

/// The lookup over the default fixture, with `changes` set as environment variables first.
fn lookup(changes: &[(&str, &str)]) -> Answer {
    let root = crate::repo::root().expect("repository root");
    let tag = format!("tree-reuse-{}", LOOKUPS.fetch_add(1, Ordering::Relaxed));
    let tree = crate::scratch_tree::Tree::of(&tag, &[]);
    // Nothing ambient reaches the fixture: the causality job exports `PR_HEAD` and a CI run sets
    // `GITHUB_*`, and the fixture defaults its knobs from the environment, so a leaked name changes
    // the cell. Only `PATH` (git, jq, bash) and what the cell sets are passed. `HOME` is the scratch
    // directory and git reads no global or system config, so no commit or `init` can reach the
    // caller's repository or identity.
    let output = Command::new("bash")
        .args(["--noprofile", "--norc", "-c", FIXTURE])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", tree.root())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(tree.root())
        .env("SCRIPT", root.join("nix/ci-tree-reuse.sh"))
        .envs(changes.iter().copied())
        .output()
        .expect("the lookup shell executes");
    Answer {
        exit: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// `changes` leave every job to run, saying `reason`.
fn runs_everything(changes: &[(&str, &str)], reason: &str) {
    let answer = lookup(changes);
    assert_eq!(answer.exit, Some(0), "{}", answer.stderr);
    assert!(!answer.reused(), "{changes:?} reused a run: {}", answer.stdout);
    assert!(
        answer.stdout.contains(&format!("running every job - {reason}")),
        "{changes:?} was not refused for `{reason}`: {}",
        answer.stdout
    );
}

const NO_RUN: &str = "no recent green run tested tree";

#[test]
fn a_green_run_that_tested_the_same_base_tree_head_and_trailers_is_reused() {
    let answer = lookup(&[]);
    assert_eq!(answer.exit, Some(0), "{}", answer.stderr);
    assert!(answer.reused(), "{}", answer.stdout);
    assert!(answer.stdout.lines().any(|line| line == "run_id=100"), "{}", answer.stdout);
    // The same trailer lines on both heads digest alike, so a reword that keeps them is reused.
    let kept = "Co-Authored-By: A <user@example.com>";
    assert!(
        lookup(&[
            ("HEAD_ONE_MESSAGE", &format!("topic\n\n{kept}")),
            ("HEAD_TWO_MESSAGE", &format!("reworded\n\n{kept}"))
        ])
        .reused()
    );
}

#[test]
fn a_run_that_tested_another_tree_is_not_reused() {
    runs_everything(&[("TESTED", "other")], NO_RUN);
}

#[test]
fn a_run_on_another_base_is_not_reused() {
    runs_everything(&[("TESTED", "base")], NO_RUN);
    runs_everything(&[("TESTED", "octopus")], NO_RUN);
    runs_everything(&[("RUN_BASE", "release")], NO_RUN);
}

#[test]
fn a_merge_commit_the_run_did_not_test_is_not_taken_from_its_job_name() {
    // The name says a merge of the OTHER head: the run's own `head_sha` disagrees.
    runs_everything(&[("TESTED", "head")], NO_RUN);
}

#[test]
fn a_run_whose_head_held_another_workflow_is_not_reused() {
    // The forged shape: a run on a head with a different tree names a merge commit that holds the
    // tree this run would test. Everything but the head's own tree agrees.
    runs_everything(&[("TESTED", "forged")], NO_RUN);
}

#[test]
fn a_run_whose_commit_trailers_differ_is_not_reused() {
    runs_everything(&[("HEAD_ONE_MESSAGE", "topic\n\nClaim-Cell: a_test")], NO_RUN);
    runs_everything(&[("HEAD_TWO_MESSAGE", "reworded\n\nWeakens-Test: a_test")], NO_RUN);
}

#[test]
fn a_run_that_did_not_finish_green_is_not_reused() {
    runs_everything(&[("RUN_CONCLUSION", "failure")], NO_RUN);
    runs_everything(&[("RUN_STATUS", "in_progress")], NO_RUN);
}

#[test]
fn a_run_of_another_pull_request_repository_or_workflow_is_not_reused() {
    runs_everything(&[("RUN_PR", "8")], NO_RUN);
    runs_everything(&[("RUN_REPO", "fork/repo")], NO_RUN);
    runs_everything(&[("RUN_PATH", ".github/workflows/other.yml")], NO_RUN);
    runs_everything(&[("RUN_PRS", "2")], NO_RUN);
}

#[test]
fn a_run_older_than_the_age_bound_is_not_reused() {
    runs_everything(&[("RUN_AGE_DAYS", "4")], NO_RUN);
    assert!(lookup(&[("RUN_AGE_DAYS", "2")]).reused());
}

#[test]
fn a_run_that_did_not_execute_the_graph_is_not_reused() {
    for job in ["classify", "identity-classify", "ci", "ci-aggregate"] {
        runs_everything(&[("SKIPPED_JOB", job)], NO_RUN);
    }
}

#[test]
fn a_job_list_that_is_incomplete_or_from_another_head_is_not_reused() {
    runs_everything(&[("JOBS_TOTAL_EXTRA", "1")], NO_RUN);
    runs_everything(&[("JOBS_HEAD", "0000000000000000000000000000000000000003")], NO_RUN);
}

#[test]
fn a_run_without_exactly_one_checkout_receipt_is_not_reused() {
    runs_everything(&[("QA_RECEIPTS", "0")], NO_RUN);
    runs_everything(&[("QA_RECEIPTS", "2")], NO_RUN);
    runs_everything(&[("SECOND_RECEIPT", "other")], NO_RUN);
}

#[test]
fn a_run_is_never_its_own_evidence() {
    runs_everything(&[("RUN_ID", "100")], NO_RUN);
}

#[test]
fn a_full_run_a_fork_or_another_event_reuses_nothing() {
    runs_everything(&[("REUSE_FULL", "true")], "a full run was asked for");
    runs_everything(&[("PR_LABEL", "ci:full")], "a full run was asked for");
    runs_everything(&[("PR_REPO", "fork/repo")], "the head is in another repository");
    runs_everything(&[("REUSE_EVENT", "push")], "not a pull request run");
}

#[test]
fn malformed_input_or_a_different_checkout_reuses_nothing() {
    runs_everything(&[("REUSE_NUMBER", "seven")], "no pull request number");
    runs_everything(&[("MERGE_SHA", "not-a-sha")], "malformed merge commit");
    runs_everything(&[("PR_HEAD", "not-a-sha")], "malformed head commit");
    runs_everything(&[("CHECKOUT", "main")], "the checkout is not the merge commit");
}

#[test]
fn a_checkout_that_is_not_the_running_workflow_or_this_head_reuses_nothing() {
    runs_everything(
        &[("WORKFLOW_SHA", "0000000000000000000000000000000000000001")],
        "the running workflow is not the checked-out one",
    );
    runs_everything(
        &[("PR_HEAD", "0000000000000000000000000000000000000002")],
        "the merge commit does not merge this head",
    );
}

#[test]
fn a_pull_request_that_has_moved_on_or_left_main_reuses_nothing() {
    let moved = "the pull request is closed, off main, from a fork or has a newer head";
    runs_everything(&[("NEWER_HEAD", "yes")], moved);
    runs_everything(&[("PR_STATE", "closed")], moved);
    runs_everything(&[("PR_BASE", "release")], moved);
    runs_everything(&[("PULL_HEAD_REPO", "fork/repo")], moved);
    runs_everything(&[("PULL_BASE_REPO", "fork/repo")], moved);
}
