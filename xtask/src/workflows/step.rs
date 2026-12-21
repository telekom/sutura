//! One job of a workflow, and the one step in it that reaches a flake output.
//!
//! **A gate asserting that a lane still invokes it cannot use `contains` over the file.** A
//! commented-out step satisfies a substring while nothing runs, and a step that has been moved to
//! a job nobody requires satisfies it too - both of them the dead-check shape rather than a
//! hypothetical. [`super::collect`] already refuses the first for this repository's own scan, and
//! `a_comment_is_not_a_reference` is the test that says it must; this module adds the second half
//! by narrowing the text to one job before collecting, and hands back the step's own lines so a
//! caller can ask what else that step declares.
//!
//! WHAT IT DOES NOT REACH. Whether the job is a REQUIRED context is a property of the repository's
//! branch ruleset and not of any file here, so no gate in this tree can read it. And a step's
//! condition is returned rather than judged - "does this `if:` ever evaluate true" is a question
//! about an event, which a text scan may not pretend to answer.

// Both only reachable from [`app_step`], which is `#[cfg(test)]` for the reason stated there.
#[cfg(test)]
use super::{Kind, collect};

/// One job's own lines, from its header to the next key at the same indentation or shallower. A
/// comment line never ends the block.
///
/// Two spaces is where a job's name sits and four is where its keys do, so a comment block
/// introducing the NEXT job - which `ci.yml` writes at two spaces - ends the block rather than
/// joining it.
///
/// Here rather than in `venues::acceptance`, which is where both readers were written: that gate
/// reads the acceptance job's properties, this one reads a step's, and two copies of the
/// indentation contract is how one of them stops matching the file after a reindent.
pub(crate) fn job<'a>(text: &'a str, name: &str) -> Option<Vec<&'a str>> {
    keyed_block(text, "  ", name)
}

/// The lines under `name:` written at `indent`, up to the next key no deeper than that key. A
/// comment line never ends the block.
///
/// One reader for two scopes, because the second one is what `venues::acceptance`'s
/// `configures_tracing` was missing: column zero is the WORKFLOW's own mapping, where `defaults:`
/// and `env:` hold keys that decide how a job's shells start. A block is a block at either
/// indentation, so the depth is an argument rather than a second function that can disagree with
/// this one.
pub(crate) fn keyed_block<'a>(text: &'a str, indent: &str, name: &str) -> Option<Vec<&'a str>> {
    let header = format!("{indent}{name}:");
    let mut lines = text.lines().skip_while(|line| *line != header);
    lines.next()?;
    Some(under(lines, &format!("{indent}  ")))
}

/// The leading lines of `lines` that sit under a key, `deeper` being the prefix of its children.
///
/// A comment line is not a key, so one written shallower than `deeper` does not end the block: YAML
/// ignores its indentation, and ending there hid every key after it from the gate reading it. A run
/// of comments and blanks directly before the NEXT key that sits shallower than `deeper` introduces
/// that key, so it is cut off the end. A comment written at child depth stays in the block, and so
/// do the blanks before the first comment of the run.
pub(crate) fn under<'a>(lines: impl Iterator<Item = &'a str>, deeper: &str) -> Vec<&'a str> {
    let mut taken = Vec::new();
    let mut introduction = None;
    for line in lines {
        if !line.trim().is_empty() {
            if line.starts_with(deeper) {
                introduction = None;
            } else if line.trim_start().starts_with('#') {
                introduction.get_or_insert(taken.len());
            } else {
                break;
            }
        }
        taken.push(line);
    }
    taken.truncate(introduction.unwrap_or(taken.len()));
    taken
}

/// One key of a step, whether it is written on the `-` line or below it.
///
/// Reading only the leading-key form hid `- run:` from the acceptance checks, and
/// `- continue-on-error: true` from the failure-downgrade check.
pub(crate) fn step_key(line: &str) -> &str {
    let trimmed = line.trim_start();
    trimmed.strip_prefix('-').map_or(trimmed, str::trim_start)
}

/// The raw shell of every `run:` block, including its key and any shell comments.
///
/// A body ends at a nonempty line no deeper than the KEY's column, not the list marker's.
/// Otherwise an `env:` sibling after `- run: |` becomes shell. Expressions are left unchanged:
/// acceptance must reject even one written inside a shell comment.
///
/// This is an indentation reader, not a YAML parser. A `run:`-shaped line inside a prose block
/// scalar can still be collected; quoting, anchors and folded scalars are not evaluated.
pub(crate) fn shell<'a>(block: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut inside: Option<usize> = None;
    for line in block {
        let indent = line.len().saturating_sub(line.trim_start().len());
        if let Some(depth) = inside {
            if !line.trim().is_empty() && indent <= depth {
                inside = None;
            } else {
                out.push(*line);
                continue;
            }
        }
        let key = step_key(line);
        if key.starts_with("run:") {
            inside = Some(line.len().saturating_sub(key.len()));
            out.push(key);
        }
    }
    out
}

/// The step of `job` that reaches the flake app `app`, as its own lines.
///
/// `None` where no such job exists, where nothing in it reaches the app, or where the reference is
/// not inside a step this can delimit - each of which is a caller's failure rather than its pass,
/// for the reason [`super::declared_block`] gives about a parse that has desynchronised.
///
/// `#[cfg(test)]` for `crate::tasks::recipe_body`'s reason, stated there: the property is asserted
/// per gate - TWO of them now, the two halves of the default-feature lane, which is the second
/// copy of one assertion and therefore the argument for generalising it. The general form wants a
/// payload on `Kind::Standalone` naming the lane so the registry makes every new gate declare its
/// wiring. Widen this attribute when that lands - a run-time gate holding *every standalone gate is
/// invoked by the lane it declares* is the same shape as `check-workflows` reading this file
/// already.
#[cfg(test)]
pub(crate) fn app_step<'a>(text: &'a str, job_name: &str, app: &str) -> Option<Vec<&'a str>> {
    let lines = job(text, job_name)?;
    let mut references = Vec::new();
    collect(&lines.join("\n"), job_name, &mut references);
    let at = references
        .iter()
        .find(|reference| reference.kind == Kind::Runnable && reference.name == app)?
        .line;
    let start = (0..at)
        .rev()
        .find(|index| lines.get(*index).is_some_and(|line| line.trim_start().starts_with("- ")))?;
    let depth = indent(lines.get(start)?);
    let end = lines
        .iter()
        .enumerate()
        .skip(start.saturating_add(1))
        .find(|(_, line)| !line.trim().is_empty() && indent(line) <= depth)
        .map_or(lines.len(), |(index, _)| index);
    lines.get(start..end).map(<[&str]>::to_vec)
}

/// The step of `job` named `step_name`, as its own lines.
///
/// For a step whose body is plain shell over `git`/`bash` rather than a `nix run`/`nix build` -
/// The flake reference scan finds nothing to key on there, which is the gap this closes.
pub(crate) fn named_step<'a>(text: &'a str, job_name: &str, step_name: &str) -> Option<Vec<&'a str>> {
    let lines = job(text, job_name)?;
    let at = lines
        .iter()
        .position(|line| step_key(line).trim_start().starts_with(&format!("name: {step_name}")))?;
    let start = (0..=at)
        .rev()
        .find(|index| lines.get(*index).is_some_and(|line| line.trim_start().starts_with("- ")))?;
    let depth = indent(lines.get(start)?);
    let end = lines
        .iter()
        .enumerate()
        .skip(start.saturating_add(1))
        .find(|(_, line)| !line.trim().is_empty() && indent(line) <= depth)
        .map_or(lines.len(), |(index, _)| index);
    lines.get(start..end).map(<[&str]>::to_vec)
}

/// How deep a line is indented.
fn indent(line: &str) -> usize {
    line.len().saturating_sub(line.trim_start().len())
}

#[cfg(test)]
mod tests {
    mod causality {
        //! Execute the real CI step against divergent main and topic histories, without running Nix.

        use std::process::Command;

        #[test]
        fn pr_causality_measures_the_topic_and_restores_the_merge_for_every_verdict() {
            let root = crate::repo::root().expect("the repository root");
            let workflow = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("the workflow");
            let step = crate::workflows::step::app_step(&workflow, "causality", "causality").expect("the live step");
            let body = crate::workflows::step::shell(&step)
                .into_iter()
                .skip(1)
                .map(str::trim_start)
                .collect::<Vec<_>>()
                .join("\n");
            // `Tree` rather than an exclusive `create_dir` on a pid-keyed path - #938: a pid is
            // not unique across runs, so a leftover panicked setup. The isolation wanted here is
            // "no state a previous run wrote", which `Tree::of` gives by sweeping the path first,
            // and its `Drop` sweeps again even where the assert below fires.
            let tree = crate::scratch_tree::Tree::of("pr-causality", &[]);
            let scratch = tree.root();
            let output = Command::new("bash")
                .args(["--noprofile", "--norc", "-c", HISTORY])
                .current_dir(scratch)
                .env_remove("BASH_ENV")
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_INDEX_FILE")
                .env_remove("GIT_COMMON_DIR")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("CAUSALITY_STEP", body)
                .output()
                .expect("the workflow shell executes");
            assert!(
                output.status.success(),
                "the real step chose the wrong tree, scope or status:\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }

        /// The event's stale base predates the fork; main and the topic then add disjoint files.
        /// The fake app observes Git state and arguments, rather than matching the workflow's source.
        const HISTORY: &str = r#"
set -eu
git init --quiet --initial-branch=main --template= .
git config user.name Fixture
git config user.email user@example.com
git config commit.gpgsign false
git config core.hooksPath /dev/null
printf root > common.txt
git add common.txt
git commit --quiet -m root
stale=$(git rev-parse HEAD)
printf fork > fork.txt
git add fork.txt
git commit --quiet -m fork
fork=$(git rev-parse HEAD)
git checkout --quiet -b topic
printf topic > topic.txt
git add topic.txt
git commit --quiet -m topic
pr_head=$(git rev-parse HEAD)
git checkout --quiet main
printf main > main-only.txt
git add main-only.txt
git commit --quiet -m main
git merge --quiet --no-ff --no-edit topic
merge_head=$(git rev-parse HEAD)

nix() {
  [ "$#" -eq 5 ] && [ "$1" = run ] && [ "$2" = .#causality ] && [ "$3" = -- ] && [ "$4" = --since ] || return 97
  git rev-parse HEAD > seen-head
  printf '%s' "$5" > seen-base
  git diff --name-only "$5" HEAD > seen-paths
  if [ "$GATE_EXIT" -eq 0 ]; then
    # `xtask::causality::base::report`'s real Pass verdict is ONE line - never the standalone
    # `measured:` shape `old-measured` fakes below, which is what the step's old awk matched
    # while production never printed it. Every other mode here is a coverage shape, or a log a
    # PR author's own build/test output could smuggle an extra `xtask test-causality:` line into,
    # that must NOT set `reusable=true`.
    case "${CAUSALITY_OUTPUT:-full}" in
      full)
        printf 'xtask test-causality: ok - red on base, green on head (1 of 1 added tests measured)\n'
        ;;
      partial)
        printf 'xtask test-causality: ok - red on base, green on head (1 of 2 added tests measured)\n'
        ;;
      uncounted)
        printf 'xtask test-causality: ok - red on base, green on head (1 added tests measured, of a total this gate could not establish)\n'
        ;;
      zero)
        printf 'xtask test-causality: ok - red on base, green on head (0 of 0 added tests measured)\n'
        ;;
      ok-then-inconclusive)
        printf 'xtask test-causality: ok - red on base, green on head (1 of 1 added tests measured)\n'
        printf 'xtask test-causality: INCONCLUSIVE - these tests were not ADDED here.\n'
        ;;
      none)
        printf 'build finished; no verdict line this run\n'
        ;;
      old-measured)
        printf '  measured:  1 of 1 added tests measured\n'
        ;;
      injected-then-partial)
        # A full-coverage line a PR author's own output smuggled in, ahead of this run's ACTUAL
        # (non-full) verdict - the last line in the log must win, not the first match.
        printf 'xtask test-causality: ok - red on base, green on head (1 of 1 added tests measured)\n'
        printf 'xtask test-causality: ok - red on base, green on head (1 of 2 added tests measured)\n'
        ;;
    esac
  fi
  return "$GATE_EXIT"
}
export -f nix
export EVENT PR_HEAD BASE GATE_EXIT CAUSALITY_OUTPUT
GITHUB_STEP_SUMMARY="$PWD/summary"
GITHUB_OUTPUT="$PWD/output"
RUNNER_TEMP="$PWD"
export GITHUB_STEP_SUMMARY GITHUB_OUTPUT RUNNER_TEMP

run_step() {
  local expected_exit=$1 expected_head=$2 expected_base=$3 expected_paths=$4
  local original_head actual_exit
  original_head=$(git rev-parse HEAD)
  printf not-called > seen-head
  : > seen-base
  : > seen-paths
  : > summary
  : > output
  # A conditional around the shell would suppress its `set -e`; capture the status afterward.
  set +e
  bash --noprofile --norc -c "$CAUSALITY_STEP"
  actual_exit=$?
  set -e
  printf 'event=%s gate=%s step=%s\n' "$EVENT" "$GATE_EXIT" "$actual_exit"
  [ "$actual_exit" -eq "$expected_exit" ] || { echo wrong-exit; exit 1; }
  [ "$(git rev-parse HEAD)" = "$original_head" ] || { echo merge-not-restored; exit 1; }
  [ "$(cat seen-head)" = "$expected_head" ] || { echo wrong-head; cat seen-head; exit 1; }
  [ "$(cat seen-base)" = "$expected_base" ] || { echo wrong-base; cat seen-base; exit 1; }
  [ "$(cat seen-paths)" = "$expected_paths" ] || { echo wrong-paths; cat seen-paths; exit 1; }
}

# The push arm narrows the base to HEAD's own single parent (see `ci.yml`, `elif [ "$EVENT"
# = push ]`). A real `main` push HEAD is a squash, so the push pass runs at a squash-shaped
# HEAD rather than the merge head. This fixture exports neither GITHUB_REF_NAME nor
# DEFAULT_BRANCH, which is why the arm must be unconditional on push: a branch-filtered arm
# would take its else-branch here and stay green while never executing.
git checkout --quiet -B squashpoint "$merge_head^1"
printf squash > squash.txt
git add squash.txt
git commit --quiet -m squash-of-topic
squash_head=$(git rev-parse HEAD)
git checkout --quiet --detach "$merge_head"

for EVENT in pull_request push merge_group; do
  PR_HEAD=$pr_head
  if [ "$EVENT" = pull_request ]; then
    BASE=$stale
    expected_head=$pr_head
    expected_paths=topic.txt
    # The PR arm derives its own base; any event-supplied BASE is discarded.
    expected_base=$fork
  elif [ "$EVENT" = push ]; then
    # The push arm narrows to HEAD's own single parent; any event-supplied BASE is discarded.
    git checkout --quiet --detach "$squash_head"
    BASE=$fork
    expected_head=$squash_head
    expected_base=$(git rev-parse "$merge_head^1")
    expected_paths='squash.txt'
  else
    # merge_group measures the batch checkout: its base stays what the resolver supplied.
    git checkout --quiet --detach "$merge_head"
    BASE=$fork
    expected_head=$merge_head
    expected_base=$fork
    expected_paths=$(printf 'main-only.txt\ntopic.txt')
  fi
  for GATE_EXIT in 0 1 3; do
    expected_exit=$GATE_EXIT
    [ "$GATE_EXIT" -ne 3 ] || expected_exit=0
    run_step "$expected_exit" "$expected_head" "$expected_base" "$expected_paths"
    if [ "$EVENT" = pull_request ] && [ "$GATE_EXIT" -eq 0 ]; then
      grep -qxF 'reusable=true' output || { echo receipt-missing; exit 1; }
    else
      [ ! -s output ] || { echo invented-receipt; exit 1; }
    fi
    if [ "$GATE_EXIT" -eq 3 ]; then
      [ -s summary ] || { echo inconclusive-was-hidden; exit 1; }
    else
      [ ! -s summary ] || { echo invented-inconclusive; exit 1; }
    fi
  done
done
git checkout --quiet --detach "$merge_head"

# Coverage-shape cases. `GATE_EXIT=0` above already proves the one true full-coverage line
# (`CAUSALITY_OUTPUT` unset, i.e. `full`) sets `reusable=true`; each mode here must NOT.
EVENT=pull_request
BASE=$stale
GATE_EXIT=0
for CAUSALITY_OUTPUT in partial uncounted zero ok-then-inconclusive none old-measured injected-then-partial; do
  run_step 0 "$pr_head" "$fork" topic.txt
  [ ! -s output ] || { echo "invented-receipt ($CAUSALITY_OUTPUT)"; exit 1; }
done
CAUSALITY_OUTPUT=

# PR causality derives its own fork even if ordinary classification had no usable base.
EVENT=pull_request
GATE_EXIT=0
BASE=
run_step 0 "$pr_head" "$fork" topic.txt

# A wrong event head or a non-merge checkout must refuse before invoking the app.
PR_HEAD=$fork
run_step 1 not-called '' ''
PR_HEAD=
run_step 1 not-called '' ''
PR_HEAD=$pr_head
git checkout --quiet --detach "$pr_head"
run_step 1 not-called '' ''
extra_merge=$(git commit-tree "$merge_head^{tree}" -p "$merge_head^1" -p "$pr_head" -p "$fork" -m extra-parent)
git checkout --quiet --detach "$extra_merge"
run_step 1 not-called '' ''
git checkout --quiet --detach "$merge_head"

# A change common to both trees could otherwise be carried silently through checkout.
printf dirty > common.txt
run_step 1 not-called '' ''
[ "$(cat common.txt)" = dirty ] || { echo discarded-dirty-work; exit 1; }
git add common.txt
run_step 1 not-called '' ''
[ "$(git show :common.txt)" = dirty ] || { echo discarded-staged-work; exit 1; }
printf root > common.txt
git add common.txt

# A push HEAD with any parent count but 1 fails open (empty base), like merge_group, rather
# than guessing an ancestor - here at the two-parent merge head, with a base the resolver
# DID supply, so the gate is skipped by the arm and not by an empty input.
EVENT=push
BASE=$fork
git checkout --quiet --detach "$merge_head"
run_step 0 not-called '' ''

# The existing empty-base policy remains unchanged for merge_group.
EVENT=merge_group
BASE=
run_step 0 not-called '' ''
"#;
    }

    mod classify_base {
        //! Execute the real `classify` base-resolution step - #980 review finding 6.
        //!
        //! No `origin/main` ref exists in this fixture at all: the OLD push arm's
        //! `git merge-base origin/main HEAD || true` would therefore fail and the `|| true` would
        //! swallow it, writing an empty base - "cannot tell, run everything", exactly the bug
        //! measured on the real tree (every push selected `identity`, `chore(release):` included).
        //! The fix reads `github.event.before` directly for a push, which needs no such ref.

        use std::process::Command;

        #[test]
        fn a_push_bases_on_the_actual_previous_tip_not_an_empty_diff() {
            let root = crate::repo::root().expect("the repository root");
            let workflow = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("the workflow");
            let step =
                crate::workflows::step::named_step(&workflow, "classify", "Base for classification").expect("the live step");
            let body = crate::workflows::step::shell(&step)
                .into_iter()
                .skip(1)
                .map(str::trim_start)
                .collect::<Vec<_>>()
                .join("\n");

            let tree = crate::scratch_tree::Tree::of("classify-base", &[]);
            let scratch = tree.root();
            let script = format!(
                "{}\n{body}\ncat \"$GITHUB_OUTPUT\"",
                concat!(
                    "set -eu\n",
                    "git init --quiet --initial-branch=main --template= .\n",
                    "git config user.name Fixture\n",
                    "git config user.email user@example.com\n",
                    "git config commit.gpgsign false\n",
                    "git config core.hooksPath /dev/null\n",
                    "printf root > root.txt\n",
                    "git add root.txt\n",
                    "git commit --quiet -m root\n",
                    "export BEFORE=$(git rev-parse HEAD)\n",
                    "printf pushed > pushed.txt\n",
                    "git add pushed.txt\n",
                    "git commit --quiet -m pushed\n",
                    "export EVENT=push PR_BASE=''\n",
                    "export GITHUB_OUTPUT=\"$PWD/out\"\n",
                ),
            );
            let mut command = Command::new("bash");
            command.args(["--noprofile", "--norc", "-c", &script]).current_dir(scratch);
            // #980 review, the incident this test itself caused: `git init`/`git commit` here ran
            // with the AMBIENT GIT_DIR/GIT_INDEX_FILE still set (inherited from whatever git
            // operation - a hook's own stash included - was running this test), so it committed
            // into the REAL repository rather than the scratch tree, under the identity this
            // script's own `git config user.name Fixture` set. `strip_git_env` is the existing,
            // shared fix for exactly this (`crate::branches::git`'s own `git()` helper already
            // uses it); `GIT_CONFIG_GLOBAL`/`GIT_CONFIG_NOSYSTEM` and `BASH_ENV` are the causality
            // fixture's own belt-and-braces one file up, added here for the same reason.
            crate::repo::strip_git_env(&mut command);
            command
                .env_remove("BASH_ENV")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1");
            let output = command.output().expect("the workflow shell executes");
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let printed = String::from_utf8_lossy(&output.stdout);
            assert!(
                !printed.trim().ends_with("base="),
                "an empty base is the old bug - the push arm read origin/main, which equals HEAD \
                 right after a push: {printed}"
            );
            assert!(
                printed.lines().any(|line| line.starts_with("base=") && line != "base="),
                "expected a non-empty base= line naming the actual previous tip: {printed}"
            );
        }
    }

    /// Two jobs naming the same app, a parked reference above the live one, and the next job
    /// introduced by a comment at a job's own indentation - the three shapes of the real file.
    const WORKFLOW: &str = concat!(
        "jobs:\n",
        "  ci:\n",
        "    steps:\n",
        "      - name: Tests\n",
        "        run: nix build .#checks.x86_64-linux.nextest -L\n",
        "\n",
        "      # was: nix run .#default-feature-tests\n",
        "      - name: The shipped feature set runs its tests\n",
        "        if: steps.classify.outputs.rust == 'true'\n",
        "        run: nix run .#default-feature-tests\n",
        "\n",
        "      - name: After\n",
        "        run: nix run .#crap\n",
        "\n",
        "  # A comment introducing the next job, written at two spaces.\n",
        "  elsewhere:\n",
        "    steps:\n",
        "      - name: A copy nobody requires\n",
        "        continue-on-error: true\n",
        "        run: nix run .#default-feature-tests\n",
    );

    const APP: &str = "default-feature-tests";

    #[test]
    fn a_jobs_block_ends_where_the_next_job_is_introduced() {
        let ci = super::job(WORKFLOW, "ci").expect("the ci job");
        assert!(ci.iter().any(|line| line.contains("name: After")));
        assert!(
            !ci.iter().any(|line| line.contains("A copy nobody requires")),
            "a comment at two spaces introduces the next job and must end this one: {ci:?}"
        );
        assert!(super::job(WORKFLOW, "no-such-job").is_none());
    }

    #[test]
    fn the_step_returned_is_the_one_that_runs_the_app() {
        let step = super::app_step(WORKFLOW, "ci", APP).expect("the step that runs the app");
        let block = step.join("\n");
        assert!(block.contains("name: The shipped feature set runs its tests"), "{block}");
        assert!(block.contains("if: steps.classify.outputs.rust == 'true'"), "{block}");
        // The step ends where the next one begins, or a `continue-on-error:` two steps away would
        // read as this step's own.
        assert!(!block.contains("name: After"), "{block}");
        assert!(!block.contains("name: Tests"), "{block}");
    }

    #[test]
    fn a_parked_reference_is_not_a_step_and_neither_is_one_in_another_job() {
        // The whole reason this module exists: `contains` over the file passes on both of these.
        let parked = WORKFLOW.replace(
            "        run: nix run .#default-feature-tests",
            "      #  run: nix run .#default-feature-tests",
        );
        assert!(
            super::app_step(&parked, "ci", APP).is_none(),
            "a commented-out step invokes nothing"
        );
        let moved = super::app_step(WORKFLOW, "elsewhere", APP).expect("the copy in the other job");
        assert!(
            moved.join("\n").contains("continue-on-error: true"),
            "the other job's copy is what a whole-file scan would have found"
        );
        assert!(super::app_step(WORKFLOW, "ci", "not-an-app").is_none());
    }
}
