//! A comment line inside a permissions block must not hide the keys written after it.

use super::check;

const CI: &str = "\
permissions:
  contents: read
# a note at column zero
  packages: write

jobs:
  crap-comment:
    runs-on: x
    permissions:
      pull-requests: write
  cancel-on-fast-gate-failure:
    runs-on: x
    permissions:
      actions: write
    # a note shallower than the keys it sits between
      contents: write
  classify:
    runs-on: x
  # a note shallower than the key that follows it
    permissions: write-all
";

#[test]
fn a_write_behind_a_shallow_comment_is_found() {
    let found = check(CI);
    assert_eq!(found.len(), 1, "{found:?}");
    let message = found.first().expect("one finding");
    for held in ["-: packages", "cancel-on-fast-gate-failure: contents", "classify: *"] {
        assert!(message.contains(held), "{held} missing from {message}");
    }
}

#[test]
fn the_two_listed_writers_with_comments_between_their_keys_are_exact() {
    let ci = "\
permissions:
  contents: read
# note
  actions: read
jobs:
  crap-comment:
    permissions:
    # note
      pull-requests: write
  cancel-on-fast-gate-failure:
    permissions:
      contents: read
    # note
      actions: write
";
    assert_eq!(check(ci), Vec::<String>::new());
}
