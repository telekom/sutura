#!/usr/bin/env bash
# Find an earlier green run of this pull request that tested what this run would test.
#
# A push that leaves the merge tree as it was - a reworded commit, an empty fixup - has nothing new to
# test. A reuse needs all of: the same base commit (`classify` selects jobs from the base-relative
# diff, so the same tree on a moved base can need different jobs); the same tree for the merge and for
# the pull request head; and the same commit-message trailer lines, which `causality` reads and a tree
# does not hold (`ci-range-digest.sh`). Anything that fails a check here runs the full graph instead;
# the lookup only ever shortens a run, and every `exit 0` below without an output is a full run.
#
# Limits, stated next to the claim:
#   * The earlier run's merge commit is read from its `QA checkout (<sha>)` job NAME, which that run's
#     own workflow wrote, so the name is not GitHub's record. It is believed only after git agrees: its
#     parents are this run's base and the run's `head_sha` from the API, its tree is this merge tree,
#     and the run's HEAD tree equals this run's head tree - so the workflow that wrote the name is the
#     one now being run. A forged name would need the final workflow to forge itself.
#   * A reuse holds only while the base commit has not moved; a push after main advanced runs fresh.
#   * External state is not in the tree. A suite or an advisory check that read a live system answered
#     when it ran; the age bound limits that, and the merge queue runs `ci` fresh on the queued tree,
#     so a reused answer gates the pull request, not the merge.
#   * "Same pull request" is the run's `pull_requests` at query time: a run from an earlier, closed
#     pull request on the same branch name can match. The tree and base bind the content, not that.
#   * A tree that was green once is reused even if another run of the same tree failed (a flake).
#   * Only the newest five candidate runs are read, so five reuses in a row can push the run that
#     tested out of the window; that fails closed to a full run.
#   * Whoever edits this script or the job that calls it changes the tree, so cannot reuse a run that
#     tested the old one - but a pull request can write a lying copy of this lookup for its own run,
#     exactly as it can rewrite `ci-aggregate`. No required review count holds that (the ruleset's is
#     0 on read); the merge queue's fresh `ci` and a person's attention are all that do.
set -euo pipefail

# Three days. Chosen, not measured: long enough to cover a pull request resumed after a weekend,
# short enough that a moved advisory database or live system is not trusted for a week.
max_age_seconds=259200
repo="repos/$GITHUB_REPOSITORY"
workflow=.github/workflows/ci.yml
# shellcheck source=nix/ci-range-digest.sh
source "$(dirname "${BASH_SOURCE[0]}")/ci-range-digest.sh"

sha() { [[ "$1" =~ ^[0-9a-f]{40}$ ]]; }
fresh() { printf 'tree reuse: running every job - %s\n' "$1"; exit 0; }

[ "$EVENT" = pull_request ] || fresh "not a pull request run"
[ "$FULL" != true ] || fresh "a full run was asked for"
[[ "$PR_NUMBER" =~ ^[1-9][0-9]*$ ]] || fresh "no pull request number"
sha "$GITHUB_SHA" || fresh "malformed merge commit"
sha "$PR_HEAD_SHA" || fresh "malformed head commit"
# Same-repository only: a fork's run is not evidence this workflow may carry over.
[ "$PR_HEAD_REPO" = "$GITHUB_REPOSITORY" ] || fresh "the head is in another repository"
# The workflow being run is the one in the tree compared below, so its content is part of the match.
[ "${GITHUB_WORKFLOW_SHA:-}" = "$GITHUB_SHA" ] || fresh "the running workflow is not the checked-out one"
[ "$(git rev-parse HEAD)" = "$GITHUB_SHA" ] || fresh "the checkout is not the merge commit"
[ "$(git rev-parse --verify --quiet "$GITHUB_SHA^2" || true)" = "$PR_HEAD_SHA" ] || fresh "the merge commit does not merge this head"
tree=$(git rev-parse "$GITHUB_SHA^{tree}")
base=$(git rev-parse --verify --quiet "$GITHUB_SHA^1") || fresh "the merge commit has no base"
head_tree=$(git rev-parse "$PR_HEAD_SHA^{tree}")
digest=$(range_digest "$base" "$PR_HEAD_SHA")

# Read now rather than from the event, which is frozen: a pull request that has moved on is not
# the head this run is about, and a `ci:full` label added after the event still asks for a full run.
pull=$(gh api "$repo/pulls/$PR_NUMBER") || fresh "the pull request could not be read"
jq -e --arg repo "$GITHUB_REPOSITORY" --arg head "$PR_HEAD_SHA" '
  select(.state == "open" and .base.ref == "main" and .base.repo.full_name == $repo
    and .head.repo.full_name == $repo and .head.sha == $head)' <<< "$pull" >/dev/null ||
  fresh "the pull request is closed, off main, from a fork or has a newer head"
jq -e '[.labels[].name] | index("ci:full") == null' <<< "$pull" >/dev/null || fresh "a full run was asked for"

branch=$(jq -rn --arg branch "$HEAD_REF" '$branch | @uri')
candidates=$(gh api "$repo/actions/workflows/ci.yml/runs?event=pull_request&status=success&branch=$branch&per_page=100" |
  jq -c --arg repo "$GITHUB_REPOSITORY" --argjson pr "$PR_NUMBER" --argjson self "$GITHUB_RUN_ID" \
    --argjson max_age "$max_age_seconds" --arg workflow "$workflow" '
    [.workflow_runs[]
      | select(.id != $self and .event == "pull_request" and .path == $workflow
        and .status == "completed" and .conclusion == "success"
        and .head_repository.full_name == $repo
        and (.pull_requests | length) == 1
        and (.pull_requests[0] | .number == $pr and .base.ref == "main")
        and (now - (.created_at | fromdateiso8601)) <= $max_age)]
    | sort_by(-.run_number) | .[:5][]') || fresh "the run list could not be read"

while IFS= read -r run; do
  [ -n "$run" ] || continue
  run_id=$(jq -er '.id | select(type == "number")' <<< "$run") || continue
  attempt=$(jq -er '.run_attempt | select(type == "number")' <<< "$run") || continue
  run_head=$(jq -er '.head_sha' <<< "$run") || continue
  sha "$run_head" || continue
  # Only a run that executed the graph is evidence. A run that itself reused another has `classify`
  # skipped, so a reuse never chains: it would stand on a receipt instead of on a test.
  green=$(gh api "$repo/actions/runs/$run_id/jobs?filter=latest&per_page=100" |
    jq -ce --arg head "$run_head" --argjson attempt "$attempt" '
      select(.total_count == (.jobs | length))
      | .jobs | sort_by(.name) | group_by(.name)
      | map(select(length == 1) | .[0]
        | select(.head_sha == $head and .run_attempt == $attempt and .status == "completed"
          and .conclusion == "success") | .name)') || continue
  jq -e 'index("classify") != null and index("identity-classify") != null
    and index("ci") != null and index("ci-aggregate") != null' <<< "$green" >/dev/null || continue
  tested=$(jq -er '
      map(select(test("^QA checkout \\([0-9a-f]{40}\\)$"))) | select(length == 1)
      | .[0] | capture("\\((?<sha>[0-9a-f]{40})\\)").sha' <<< "$green") || continue
  { git cat-file -e "$tested^{commit}" && git cat-file -e "$run_head^{commit}"; } 2>/dev/null ||
    git fetch --no-tags origin "$tested" "$run_head" 2>/dev/null || continue
  # The name is the run's own claim; these make git agree with it, and with this run.
  [ "$(git rev-list --parents -n 1 "$tested" | wc -w | tr -d ' ')" = 3 ] || continue
  [ "$(git rev-parse "$tested^1")" = "$base" ] || continue
  [ "$(git rev-parse "$tested^2")" = "$run_head" ] || continue
  [ "$(git rev-parse "$tested^{tree}")" = "$tree" ] || continue
  [ "$(git rev-parse "$run_head^{tree}")" = "$head_tree" ] || continue
  [ "$(range_digest "$base" "$run_head")" = "$digest" ] || continue
  {
    printf 'reused=true\n'
    printf 'run_id=%s\n' "$run_id"
  } >> "$GITHUB_OUTPUT"
  printf 'tree reuse: tree %s was tested by green run %s (head %s)\n' "$tree" "$run_id" "$run_head"
  exit 0
done <<< "$candidates"
fresh "no recent green run tested tree $tree"
