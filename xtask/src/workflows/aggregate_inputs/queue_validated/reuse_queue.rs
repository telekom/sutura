//! `nix/ci-pr-verdict.sh` follows a reuse back to the run that tested the tree - and only then.
//!
//! The merge queue reads a pull request's latest run for its QA receipts. A reused run has none of its
//! own, so the script follows the `tree-reuse-receipt` it carries to the run that has them. Real git,
//! fake `gh`; the default fixture is a reused run whose origin tested the identical tree, and each cell
//! changes one thing about it.

use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// One scratch directory per run: the cells of this file share a process under `cargo test`.
static RUNS: AtomicUsize = AtomicUsize::new(0);

const FIXTURE: &str = r#"
set -eu
git init -q -b main --template= .
git config user.name Fixture
git config user.email user@example.com
git config commit.gpgsign false
git config core.hooksPath /dev/null
: "${HEAD_ONE_MESSAGE:=topic}" "${HEAD_TWO_MESSAGE:=reworded}"
mkdir src
printf base > src/f
git add src
git commit -qm base
base=$(git rev-parse HEAD)
printf topic > src/f
git commit -qam "$HEAD_ONE_MESSAGE"
head_one=$(git rev-parse HEAD)
tree=$(git rev-parse 'HEAD^{tree}')
other_base=$(git commit-tree "$(git rev-parse "$base^{tree}")" -m moved-main)
head_two=$(git commit-tree "$tree" -p "$base" -m "$HEAD_TWO_MESSAGE")
printf other > src/f
git commit -qam other
other_tree=$(git rev-parse 'HEAD^{tree}')
origin_merge=$(git commit-tree "$tree" -p "$base" -p "$head_one" -m origin)
other_merge=$(git commit-tree "$other_tree" -p "$base" -p "$head_one" -m other-tree)
foreign_merge=$(git commit-tree "$tree" -p "$base" -p "$head_one" -m foreign)
moved_merge=$(git commit-tree "$tree" -p "$other_base" -p "$head_two" -m moved-base)
forged_head=$(git commit-tree "$other_tree" -p "$base" -m forged)
forged_merge=$(git commit-tree "$tree" -p "$base" -p "$forged_head" -m forged-merge)
reuse_merge=$(git commit-tree "$tree" -p "$base" -p "$head_two" -m reuse)
queue=$(git commit-tree "$tree" -p "$base" -m queue)
git checkout -q --detach "$queue"

: "${SCENARIO:=reuse}" "${ORIGIN_PR:=7}" "${ORIGIN_CONCLUSION:=success}" "${ORIGIN_TESTED:=origin}"
: "${REUSE_CHECKOUT:=reuse}" "${RECEIPT:=yes}"
: "${ORIGIN_AGE_DAYS:=1}" "${ORIGIN_BASE_REF:=main}" "${ORIGIN_REPO:=org/repo}"
origin_head=$head_one
case "$ORIGIN_TESTED" in
  origin) origin_tested=$origin_merge ;;
  head) origin_tested=$reuse_merge ;;
  forged) origin_head=$forged_head; origin_tested=$forged_merge ;;
  *) origin_tested=$other_merge ;;
esac
case "$REUSE_CHECKOUT" in reuse) reuse_tested=$reuse_merge ;; base) reuse_tested=$moved_merge ;; *) reuse_tested=$foreign_merge ;; esac
pr_head=$head_two
[ "$SCENARIO" = reuse ] || pr_head=$head_one

# GitHub reports the pull request's CURRENT head in `pull_requests[].head`, not the run's own.
run_json() { # id head pull-request-number conclusion age-days
  jq -n --argjson id "$1" --arg head "$2" --argjson pr "$3" --arg conclusion "$4" --argjson age "$5" --arg current "$pr_head" --arg base_ref "$6" --arg repo "$7" '
    {id: $id, run_number: $id, run_attempt: 1, event: "pull_request", path: ".github/workflows/ci.yml",
     head_sha: $head, status: "completed", conclusion: $conclusion, head_repository: {full_name: $repo},
     created_at: (now - $age * 86400 | todate),
     pull_requests: [{number: $pr, head: {sha: $current}, base: {ref: $base_ref}}]}'
}
jobs_json() { # head names...
  head=$1; shift
  printf '%s\n' "$@" | jq -R '{name: ., head_sha: "'"$head"'", run_attempt: 1, status: "completed", conclusion: "success"}' |
    jq -s '{total_count: length, jobs: .}'
}
run_json 100 "$origin_head" "$ORIGIN_PR" "$ORIGIN_CONCLUSION" "$ORIGIN_AGE_DAYS" "$ORIGIN_BASE_REF" "$ORIGIN_REPO" > origin.json
jobs_json "$origin_head" ci ci-aggregate 'qa / integration-verdict' "QA checkout ($origin_tested)" > origin-jobs.json
if [ "$SCENARIO" = reuse ]; then
  run_json 300 "$head_two" 7 success 0 main org/repo | jq -s '{workflow_runs: .}' > latest.json
  names=(tree-reuse ci-aggregate "QA checkout ($reuse_tested)")
  [ "$RECEIPT" != yes ] || names+=("tree-reuse-receipt from PR run 100")
  jobs_json "$head_two" "${names[@]}" > latest-jobs.json
  latest=300
else
  jq -s '{workflow_runs: .}' origin.json > latest.json
  cp origin-jobs.json latest-jobs.json
  latest=100
fi
jq -n --arg head "$pr_head" '
  {state: "open", base: {ref: "main", repo: {full_name: "org/repo"}},
   head: {repo: {full_name: "org/repo"}, sha: $head}}' > pull.json

gh() {
  [ "$1" = api ] || return 2
  case "$2" in
    repos/org/repo/pulls/7) cat pull.json ;;
    "repos/org/repo/actions/workflows/ci.yml/runs?event=pull_request&head_sha=$pr_head&per_page=20") cat latest.json ;;
    "repos/org/repo/actions/runs/$latest/jobs?filter=latest&per_page=100") cat latest-jobs.json ;;
    "repos/org/repo/actions/runs/100/jobs?filter=latest&per_page=100") cat origin-jobs.json ;;
    repos/org/repo/actions/runs/100) cat origin.json ;;
    *) printf 'unexpected gh call: %s\n' "$*" >&2; return 99 ;;
  esac
}
export -f gh
export pr_head latest GITHUB_REPOSITORY=org/repo GITHUB_SHA=$queue GITHUB_OUTPUT="$PWD/out" QUEUE_HEAD=$queue QUEUE_BASE=$base \
  QUEUE_REF="refs/heads/gh-readonly-queue/main/pr-7-$base"
: > out
bash "$SCRIPT"
printf 'tested=%s\n' "$origin_merge"
cat out
"#;

struct Answer {
    exit: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Answer {
    /// The commit the lookup would hand `ci-suite-plan.sh`, when it accepted a run.
    fn accepted(&self) -> Option<&str> {
        self.stdout.lines().find_map(|line| line.strip_prefix("tested_commit="))
    }

    fn origin(&self) -> Option<&str> {
        self.stdout.lines().find_map(|line| line.strip_prefix("tested="))
    }
}

fn lookup(changes: &[(&str, &str)]) -> Answer {
    let root = crate::repo::root().expect("repository root");
    let tag = format!("queue-verdict-{}", RUNS.fetch_add(1, Ordering::Relaxed));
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
        .env("SCRIPT", root.join("nix/ci-pr-verdict.sh"))
        .envs(changes.iter().copied())
        .output()
        .expect("the lookup shell executes");
    Answer {
        exit: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// `changes` leave the queue to run every suite, saying `reason`.
fn refused(changes: &[(&str, &str)], reason: &str) {
    let answer = lookup(changes);
    assert_eq!(answer.exit, Some(0), "{}", answer.stderr);
    assert_eq!(answer.accepted(), None, "{changes:?} was accepted: {}", answer.stdout);
    assert!(
        answer.stderr.contains(reason),
        "{changes:?} was not refused for `{reason}`: {}",
        answer.stderr
    );
}

#[test]
fn a_reused_run_is_followed_to_the_run_that_tested_the_tree() {
    let answer = lookup(&[]);
    assert_eq!(answer.exit, Some(0), "{}", answer.stderr);
    assert!(answer.accepted().is_some(), "{} {}", answer.stdout, answer.stderr);
    assert_eq!(answer.accepted(), answer.origin(), "{}", answer.stdout);
    assert!(answer.stdout.lines().any(|line| line == "run_id=100"), "{}", answer.stdout);
    // The same trailer lines on both heads digest alike, so a reword that keeps them is followed.
    let kept = "Co-Authored-By: A <user@example.com>";
    let kept_both = lookup(&[
        ("HEAD_ONE_MESSAGE", &format!("topic\n\n{kept}")),
        ("HEAD_TWO_MESSAGE", &format!("reworded\n\n{kept}")),
    ]);
    assert!(kept_both.accepted().is_some(), "{} {}", kept_both.stdout, kept_both.stderr);
    // The ordinary run, with no receipt, is accepted as before; a reusing run WITHOUT its receipt is
    // never taken for a tested one.
    assert!(lookup(&[("SCENARIO", "plain")]).accepted().is_some());
    refused(
        &[("RECEIPT", "no")],
        "lacks required aggregate or integration-verdict receipt jobs",
    );
}

#[test]
fn a_reuse_whose_origin_tested_another_tree_is_refused() {
    refused(&[("ORIGIN_TESTED", "other")], "holds a different tree from the run it names");
}

#[test]
fn a_reuse_whose_origin_checkout_merges_another_head_than_the_origin_ran_on_is_refused() {
    refused(
        &[("ORIGIN_TESTED", "head")],
        "QA checkout is not the expected two-parent PR merge for the tested head",
    );
}

#[test]
fn a_reuse_whose_checkout_merges_another_head_is_refused() {
    refused(&[("REUSE_CHECKOUT", "foreign")], "is not a merge of the current head");
}

#[test]
fn a_reuse_on_another_base_than_the_run_it_names_is_refused() {
    refused(&[("REUSE_CHECKOUT", "base")], "is on a different base from the run it names");
}

#[test]
fn a_reuse_whose_origin_head_held_another_workflow_is_refused() {
    refused(
        &[("ORIGIN_TESTED", "forged")],
        "head holds a different tree from the run it names",
    );
}

#[test]
fn a_reuse_whose_commit_trailers_differ_from_the_origin_is_refused() {
    refused(
        &[("HEAD_ONE_MESSAGE", "topic\n\nClaim-Cell: a_test")],
        "commit-message trailers differ",
    );
    refused(
        &[("HEAD_TWO_MESSAGE", "reworded\n\nWeakens-Test: a_test")],
        "commit-message trailers differ",
    );
}

#[test]
fn a_reuse_naming_a_run_that_did_not_succeed_is_old_or_belongs_elsewhere_is_refused() {
    let reason = "is not a successful run of this pull request";
    refused(&[("ORIGIN_CONCLUSION", "failure")], reason);
    refused(&[("ORIGIN_PR", "8")], reason);
    refused(&[("ORIGIN_BASE_REF", "release")], reason);
    refused(&[("ORIGIN_REPO", "fork/repo")], reason);
    refused(&[("ORIGIN_AGE_DAYS", "4")], reason);
    assert!(lookup(&[("ORIGIN_AGE_DAYS", "2")]).accepted().is_some());
}
