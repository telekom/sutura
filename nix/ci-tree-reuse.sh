#!/usr/bin/env bash
# Find an earlier green run of this pull request that tested exactly this tree.
#
# A push that leaves the merge tree as it was - a reworded commit, an empty fixup, a merge that
# changes nothing - has nothing new to test. The tree is the whole input of every job, so a run that
# went green on it already answered. Anything that fails a check here runs the full graph instead;
# the lookup only ever shortens a run, and every `exit 0` below without an output is a full run.
#
# Limits, stated next to the claim:
#   * The earlier run's tested tree is read from its `QA checkout (<merge commit>)` job, which only
#     `ci-aggregate` success lets run, and fetched by that commit. Nothing here re-derives that the
#     run executed what the tree says; it trusts GitHub's record of the run and of the merge commit.
#   * External state is not in the tree. A suite or an advisory check that read a live system answered
#     for the moment it ran, hence the age bound. The merge queue still runs `ci` fresh on the queued
#     tree, so a reused answer gates the pull request, not the merge.
#   * A tree that was green once is reused even if another run of the same tree failed (a flake).
#   * Whoever edits this script or the job that calls it changes the tree, so cannot reuse a run that
#     tested the old one - but a pull request can write a lying copy of this lookup for its own run,
#     exactly as it can rewrite `ci-aggregate`. Review and the queue hold that, not this file.
set -euo pipefail

# Three days. Chosen, not measured: long enough to cover a pull request resumed after a weekend,
# short enough that a moved advisory database or live system is not trusted for a week.
max_age_seconds=259200
repo="repos/$GITHUB_REPOSITORY"
workflow=.github/workflows/ci.yml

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

# Read now rather than from the event, which is frozen: a pull request that has moved on is not
# the head this run is about.
gh api "$repo/pulls/$PR_NUMBER" |
  jq -e --arg repo "$GITHUB_REPOSITORY" --arg head "$PR_HEAD_SHA" '
    select(.state == "open" and .base.ref == "main" and .base.repo.full_name == $repo
      and .head.repo.full_name == $repo and .head.sha == $head)' >/dev/null ||
  fresh "the pull request is closed, off main, from a fork or has a newer head"

branch=$(jq -rn --arg branch "$HEAD_REF" '$branch | @uri')
candidates=$(gh api "$repo/actions/workflows/ci.yml/runs?event=pull_request&status=success&branch=$branch&per_page=100" |
  jq -c --arg repo "$GITHUB_REPOSITORY" --argjson pr "$PR_NUMBER" --argjson self "$GITHUB_RUN_ID" \
    --argjson max_age "$max_age_seconds" --arg workflow "$workflow" '
    [.workflow_runs[]
      | select(.id != $self and .event == "pull_request" and .path == $workflow
        and .status == "completed" and .conclusion == "success"
        and .head_repository.full_name == $repo
        and (.pull_requests | length) == 1 and .pull_requests[0].number == $pr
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
  git cat-file -e "$tested^{commit}" 2>/dev/null || git fetch --no-tags --depth=1 origin "$tested" 2>/dev/null || continue
  [ "$(git rev-parse "$tested^{tree}")" = "$tree" ] || continue
  {
    printf 'reused=true\n'
    printf 'run_id=%s\n' "$run_id"
  } >> "$GITHUB_OUTPUT"
  printf 'tree reuse: tree %s was tested by green run %s (head %s)\n' "$tree" "$run_id" "$run_head"
  exit 0
done <<< "$candidates"
fresh "no recent green run tested tree $tree"
