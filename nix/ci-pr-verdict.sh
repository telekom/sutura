#!/usr/bin/env bash
# Look up a singleton queue entry's latest successful ordinary PR run.
set -euo pipefail

# shellcheck source=nix/ci-range-digest.sh
source "$(dirname "${BASH_SOURCE[0]}")/ci-range-digest.sh"

sha() { [[ "$1" =~ ^[0-9a-f]{40}$ ]]; }
refuse() { printf 'queue PR verdict fallback: %s\n' "$1" >&2; exit 0; }
refuse_causality() { printf 'queue causality fallback: %s\n' "$1" >&2; exit 0; }

# The suffix and event base must name the sole parent. Batched or unfamiliar queue shapes run fresh.
[[ "$QUEUE_REF" =~ ^refs/heads/gh-readonly-queue/main/pr-([1-9][0-9]*)-([0-9a-f]{40})$ ]] || refuse "queue ref is batched or does not identify a singleton PR entry"
pr_number=${BASH_REMATCH[1]}
ref_base=${BASH_REMATCH[2]}
sha "$QUEUE_HEAD" && [ "$QUEUE_HEAD" = "$GITHUB_SHA" ] && [ "$QUEUE_BASE" = "$ref_base" ] || refuse "queue event SHAs do not match its ref suffix and checkout"
[ "$(git rev-parse HEAD)" = "$QUEUE_HEAD" ] || refuse "checkout does not match the queue head"
[ "$(git show -s --format=%P HEAD)" = "$QUEUE_BASE" ] || refuse "queue head is not a single-parent commit on the declared base"

repo="repos/$GITHUB_REPOSITORY"
pr_head=$(gh api "$repo/pulls/$pr_number" |
  jq -er --arg repo "$GITHUB_REPOSITORY" '
    select(.state == "open" and .base.ref == "main" and .base.repo.full_name == $repo
      and .head.repo.full_name == $repo) | .head.sha') || refuse "PR is closed, no longer targets main, or is from a fork"
sha "$pr_head" || refuse "current PR head SHA is malformed"

# A newer failed, cancelled, or pending run supersedes an older green run.
run=$(gh api "$repo/actions/workflows/ci.yml/runs?event=pull_request&head_sha=$pr_head&per_page=20" |
  jq -ce --arg sha "$pr_head" --argjson pr "$pr_number" '
    [.workflow_runs[] | select(.event == "pull_request" and .head_sha == $sha
      and .path == ".github/workflows/ci.yml")]
    | max_by(.run_number)
    | select(.status == "completed" and .conclusion == "success")
    | select((.pull_requests | length) == 1 and
      (.pull_requests[0] | .number == $pr and .head.sha == $sha and .base.ref == "main"))') || refuse "no latest successful PR workflow run matches the current PR head"
run_id=$(jq -er '.id | select(type == "number")' <<< "$run") || refuse "successful PR run has no numeric run ID"
run_attempt=$(jq -er '.run_attempt | select(type == "number")' <<< "$run") || refuse "successful PR run has no numeric attempt"
# The names of the unique successful jobs of one attempt of one run, whose jobs ran on $2.
green_of() {
  gh api "$repo/actions/runs/$1/jobs?filter=latest&per_page=100" |
    jq -ce --arg sha "$2" --argjson attempt "$3" '
      select(.total_count == (.jobs | length))
      | .jobs | sort_by(.name) | group_by(.name)
      | map(select(length == 1) | .[0]
        | select(.head_sha == $sha and .run_attempt == $attempt and .status == "completed"
          and .conclusion == "success") | .name)'
}
qa_checkout() {
  jq -er '
    map(select(test("^QA checkout \\([0-9a-f]{40}\\)$"))) | select(length == 1)
    | .[0] | capture("\\((?<sha>[0-9a-f]{40})\\)").sha' <<< "$1"
}
run_head=$pr_head
green=$(green_of "$run_id" "$pr_head" "$run_attempt") || refuse "PR job inventory is incomplete or has no unique successful jobs for this attempt"

# A run that reused an earlier run's tested tree has no `ci` or QA verdict of its own. It carries a
# receipt naming the run that did, followed once, and only to a run of this pull request, under the
# same age bound the lookup applies (`ci-tree-reuse.sh`, keep equal), whose checkouts are checked below
# against the reusing run's: same base, same head tree, same merge tree, same commit-message trailers.
# GitHub's `pull_requests[].head` is the PR's CURRENT head, not the run's, so the run is tied to its
# own head through its merge checkout's parents instead.
reuse_origin=$(jq -r '
    [.[] | select(test("^tree-reuse-receipt from PR run [1-9][0-9]*$"))] | select(length == 1)
    | .[0] | capture("run (?<id>[0-9]+)$").id' <<< "$green")
if [ -n "$reuse_origin" ]; then
  reuse_checkout=$(qa_checkout "$green") || refuse "reusing PR run lacks exactly one successful QA checkout receipt"
  origin=$(gh api "$repo/actions/runs/$reuse_origin") || refuse "the reused PR run could not be read"
  jq -e --argjson pr "$pr_number" --arg repo "$GITHUB_REPOSITORY" '
    select(.event == "pull_request" and .path == ".github/workflows/ci.yml"
      and .status == "completed" and .conclusion == "success" and .head_repository.full_name == $repo
      and (now - (.created_at | fromdateiso8601)) <= 259200
      and (.pull_requests | length) == 1
      and (.pull_requests[0] | .number == $pr and .base.ref == "main"))' \
    <<< "$origin" >/dev/null || refuse "the reused run is not a successful run of this pull request"
  run_id=$reuse_origin
  run_attempt=$(jq -er '.run_attempt | select(type == "number")' <<< "$origin") || refuse "reused PR run has no numeric attempt"
  run_head=$(jq -er '.head_sha' <<< "$origin")
  sha "$run_head" || refuse "reused PR run head SHA is malformed"
  green=$(green_of "$run_id" "$run_head" "$run_attempt") || refuse "reused PR job inventory is incomplete or has no unique successful jobs"
fi
tested_commit=$(qa_checkout "$green") || refuse "PR run lacks exactly one successful QA checkout receipt"
git cat-file -e "$tested_commit^{commit}" 2>/dev/null ||
  git fetch --no-tags origin "$tested_commit" || refuse "PR QA checkout commit could not be fetched"
# Actions' pull_requests base SHA may lag the base used by the tested merge checkout.
tested_parents=$(git show -s --format=%P "$tested_commit") || refuse "PR QA checkout commit is unavailable"
read -r tested_base tested_pr_head extra <<< "$tested_parents"
sha "$tested_base" && [ "$tested_pr_head" = "$run_head" ] && [ -z "$extra" ] || refuse "QA checkout is not the expected two-parent PR merge for the tested head"
git merge-base --is-ancestor "$tested_base" "$QUEUE_BASE" || refuse "PR QA base is not an ancestor of the queue base"
if [ -n "$reuse_origin" ]; then
  # The reusing run's own checkout must be a merge of the CURRENT head on the SAME base, and hold the
  # tested tree, the tested head's tree and the tested range's commit-message trailers.
  git cat-file -e "$reuse_checkout^{commit}" 2>/dev/null ||
    git fetch --no-tags origin "$reuse_checkout" || refuse "reusing PR run's QA checkout commit could not be fetched"
  git cat-file -e "$run_head^{commit}" 2>/dev/null ||
    git fetch --no-tags origin "$run_head" || refuse "reused PR run's head commit could not be fetched"
  read -r reuse_base reuse_pr_head extra <<< "$(git show -s --format=%P "$reuse_checkout")"
  [ "$reuse_pr_head" = "$pr_head" ] && [ -z "$extra" ] || refuse "reusing run's QA checkout is not a merge of the current head"
  [ "$reuse_base" = "$tested_base" ] || refuse "reusing run's checkout is on a different base from the run it names"
  [ "$(git rev-parse "$reuse_checkout^{tree}")" = "$(git rev-parse "$tested_commit^{tree}")" ] ||
    refuse "reusing run's checkout holds a different tree from the run it names"
  [ "$(git rev-parse "$pr_head^{tree}")" = "$(git rev-parse "$run_head^{tree}")" ] ||
    refuse "reusing run's head holds a different tree from the run it names"
  [ "$(range_digest "$tested_base" "$run_head")" = "$(range_digest "$reuse_base" "$pr_head")" ] ||
    refuse "reusing run's commit-message trailers differ from the run it names"
fi

# Bind the current PR head to this queue tree. A force update or a different merge result
# needs a new run even if the queue ref still carries the same PR number.
expected_tree=$(git merge-tree --write-tree "$QUEUE_BASE" "$pr_head") || refuse "current PR head cannot be merged cleanly onto the queue base"
[ "$(git rev-parse "$QUEUE_HEAD^{tree}")" = "$expected_tree" ] || refuse "queue tree differs from the current PR head merged onto its base"

# Evidence is usable only under the same workflow, selector and build policy as the queue base.
# Changes to the evidence-producing workflow itself therefore cannot publish a reusable verdict.
policy=(.github nix xtask devco .cargo Cargo.toml Cargo.lock flake.nix flake.lock rust-toolchain.toml .gitattributes)
git diff --quiet "$QUEUE_BASE" "$tested_commit" -- "${policy[@]}" || refuse "PR verdict policy inputs changed since its tested checkout"
git diff --quiet "$QUEUE_BASE" "$QUEUE_HEAD" -- "${policy[@]}" || refuse "queue changes touch verdict policy inputs"
jq -e 'index("ci") != null and index("ci-aggregate") != null and index("qa / integration-verdict") != null' <<< "$green" >/dev/null ||
  refuse "PR run lacks required aggregate or integration-verdict receipt jobs"

{
  printf 'tested_commit=%s\n' "$tested_commit"
  printf 'green_jobs=%s\n' "$green"
  printf 'run_id=%s\n' "$run_id"
} >> "$GITHUB_OUTPUT"
printf 'Using PR #%s run %s as a candidate for suite reuse\n' "$pr_number" "$run_id"

# Causality judges the topic's patch from its merge base. Whitespace-sensitive patch IDs also
# have to match, and control trailers keep their per-commit proof in the queue.
jq -e 'index("causality") != null and index("causality-receipt") != null' <<< "$green" >/dev/null || refuse_causality "PR run lacks the conclusive causality receipt"
pr_base=$(git merge-base "$tested_base" "$pr_head") || refuse_causality "cannot find the PR merge base for causality comparison"
for range in "$pr_base..$pr_head" "$QUEUE_BASE..$QUEUE_HEAD"; do
  messages=$(git log --format=%B "$range") || refuse_causality "cannot inspect commit trailers needed by causality reuse"
  if grep -Eq '^[[:space:]]*(Claim-Cell|Weakens-Test|Live-Cell|Cleanup-Split):' <<< "$messages"; then
    refuse_causality "queue or PR commits carry control trailers requiring a fresh causality run"
  fi
done

patch_id() {
  git diff --binary --full-index --no-ext-diff --no-textconv --no-renames "$2" "$3" -- |
    git patch-id "$1" | awk '{print $1}'
}
for mode in --stable --verbatim; do
  from_pr=$(patch_id "$mode" "$pr_base" "$pr_head") || refuse_causality "cannot compute PR patch identity for causality reuse"
  from_queue=$(patch_id "$mode" "$QUEUE_BASE" "$QUEUE_HEAD") || refuse_causality "cannot compute queue patch identity for causality reuse"
  sha "$from_pr" && [ "$from_pr" = "$from_queue" ] || refuse_causality "queue patch identity differs from the tested PR patch"
done
printf 'causality_reused=true\n' >> "$GITHUB_OUTPUT"
printf 'Reusing conclusive PR causality for the matching queue patch\n'
