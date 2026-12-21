//! A comment line is not a key, so no indentation it is written at ends a block.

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
