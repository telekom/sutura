//! A comment line inside a workflow block must not hide the keys written after it, in the shared
//! block reader and in the write-scope gate that reads through it.

use super::write_scopes::check;
use crate::workflows::step::{job, keyed_block};

const WORKFLOW: &str = "\
permissions:
  contents: read
# a note at column zero
  packages: write
env:
  A: b

jobs:
  first:
    runs-on: x
  # a note at the jobs' own depth
    permissions:
      id-token: write
    # a note one level too shallow for the key list
      pull-requests: write

  # introduces the next job
  second:
    runs-on: y
";

#[test]
fn a_shallow_comment_inside_a_block_does_not_end_it() {
    let workflow = keyed_block(WORKFLOW, "", "permissions").expect("the workflow block");
    assert_eq!(workflow, ["  contents: read", "# a note at column zero", "  packages: write"]);

    let first = job(WORKFLOW, "first").expect("the first job");
    assert!(first.contains(&"      pull-requests: write"), "{first:?}");
}

#[test]
fn comment_lines_before_the_next_key_belong_to_the_next_key() {
    let first = job(WORKFLOW, "first").expect("the first job");
    assert_eq!(
        first.last(),
        Some(&""),
        "the trailing blank line is the block's own, as before"
    );
    assert!(
        !first.iter().any(|line| line.contains("introduces the next job")),
        "{first:?}"
    );

    let second = job(WORKFLOW, "second").expect("the second job");
    assert_eq!(second, ["    runs-on: y"]);
}

#[test]
fn a_run_of_comment_lines_is_cut_whole_or_kept_whole() {
    let workflow = "\
jobs:
  first:
    runs-on: x
  # one
  # two
    needs: y
  # three
  # four
  second:
    runs-on: y
";
    assert_eq!(
        job(workflow, "first").expect("the first job"),
        ["    runs-on: x", "  # one", "  # two", "    needs: y"]
    );
}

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
