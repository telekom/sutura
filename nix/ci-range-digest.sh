# shellcheck shell=bash
# Sourced by `ci-tree-reuse.sh` and `ci-pr-verdict.sh`.
#
# A digest of what the commit-message gates read from `$1..$2`: for each commit that has any, its
# parent count and every `Word:`-shaped line of its message, in order. `causality` reads the trailers
# `Claim-Cell`, `Weakens-Test`, `Live-Cell` and `Cleanup-Split` per commit and refuses one on a merge
# commit; this matches any `Word:` line, a superset, so the two lists need not be kept equal and a
# reworded message that touches no such line digests the same. A commit with no such line adds
# nothing, so an empty fixup does not move it. The tree does not hold any of this.
range_digest() {
  local commit lines
  for commit in $(git rev-list --reverse "$1..$2"); do
    lines=$(git show -s --format=%B "$commit" | grep -E '^[[:space:]]*[A-Za-z][A-Za-z0-9-]*:' || true)
    [ -z "$lines" ] ||
      printf 'commit parents=%s\n%s\n' "$(git rev-list --parents -n 1 "$commit" | wc -w | tr -d ' ')" "$lines"
  done | git hash-object --stdin
}
