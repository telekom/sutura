#!/usr/bin/env bash
set -euo pipefail

output=$GITHUB_OUTPUT
GITHUB_OUTPUT=$(mktemp)
export GITHUB_OUTPUT
trap 'rm -f -- "$GITHUB_OUTPUT"' EXIT

if [ "$ALL_CHECKS" = "true" ]; then
  if [ "$LIVE_ELIGIBLE" != "true" ]; then
    echo "Full QA requires an event that can run the live suites" >&2
    exit 1
  fi
  nix run .#ci-suites -- --all
elif [ "$EVENT" = "push" ]; then
  if [[ "$MAIN_TESTED_COMMIT" =~ ^[0-9a-f]{40}$ ]] &&
    [[ "$MAIN_GREEN_JOBS" == \[*\] ]] &&
    git cat-file -e "$MAIN_TESTED_COMMIT^{commit}" 2>/dev/null; then
    export GREEN_JOBS="$MAIN_GREEN_JOBS" MAIN_QUEUE_SUITE_RECEIPTS="$MAIN_SUITE_RECEIPTS"
    nix run .#ci-suites -- --main-queue "$MAIN_TESTED_COMMIT"
  else
    nix run .#ci-suites -- --main
  fi
elif [ "$EVENT" = merge_group ]; then
  if [[ ! "$BASE" =~ ^[0-9a-f]{40}$ ]] || ! git merge-base --is-ancestor "$BASE" HEAD; then
    echo "queue suite fallback: merge-group base is missing or is not an ancestor of the checkout" >&2
    nix run .#ci-suites -- --all
  elif [[ ! "$TESTED_COMMIT" =~ ^[0-9a-f]{40}$ ]]; then
    echo "queue suite fallback: no accepted PR QA checkout was provided by the verdict lookup" >&2
    nix run .#ci-suites -- --all
  elif ! git cat-file -e "$TESTED_COMMIT^{commit}" 2>/dev/null && ! git fetch --no-tags origin "$TESTED_COMMIT"; then
    echo "queue suite fallback: accepted PR QA checkout $TESTED_COMMIT is unavailable locally and could not be fetched" >&2
    nix run .#ci-suites -- --all
  else
    nix run .#ci-suites -- --queue "$BASE" "$TESTED_COMMIT"
  fi
elif [ "$EVENT" = "pull_request" ]; then
  if [[ "$BASE" =~ ^[0-9a-f]{40}$ ]] && git merge-base --is-ancestor "$BASE" HEAD; then
    nix run .#ci-suites -- --pr "$BASE"
  else
    nix run .#ci-suites -- --pr
  fi
else
  nix run .#ci-suites -- --all
fi

SUITE_PLAN=$(sed -n 's/^suite-plan=//p' "$GITHUB_OUTPUT")
[[ "$SUITE_PLAN" != *$'\n'* ]]
jq -es '
  length == 1 and (.[0] |
  (.selected | type == "array" and all(.[]; type == "string")) and
  (.reused | type == "array" and all(.[]; type == "string")) and
  (.matrix.include | type == "array") and
  (.matrix.include | length) == .count and
  all(.matrix.include[]; .id | type == "string") and
  ([.matrix.include[].id] - .selected | length) == 0)
' <<< "$SUITE_PLAN" >/dev/null
printf 'suite-plan=%s\n' "$SUITE_PLAN" >> "$output"
