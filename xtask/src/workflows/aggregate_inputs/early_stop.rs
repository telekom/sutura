//! A pull request run stopped after a red fast gate still ends red on that gate.
//!
//! `cancel-on-fast-gate-failure` cancels the run, and `ci-aggregate`'s `!cancelled()` would then skip
//! it: a skipped required job passes, so the stop would turn a red gate into a merge that waits on
//! nothing. Held here, by reading both conditions as predicates rather than as text:
//!
//! * the stop's `if:` is exactly `!cancelled()`, the pull-request, same-repository and
//!   non-Dependabot guards, and a group of `needs.<job>.result == 'failure'` comparisons - so a
//!   `!=`, a looser event test or a trailing `|| ...` is a refusal, not a variant;
//! * the aggregate's `if:` is exactly `always() && (!cancelled() || <the same kind of group>)`;
//! * every gate the stop acts on is in that rescue group, in the aggregate's `needs`, and read by the
//!   aggregate's script before the QA verdict, which reports `cancelled` once the run is stopped.
//!
//! **Limit:** this reads `ci.yml` text. That the API cancel leaves an `always()` job running, and what
//! the required context then shows, is GitHub's behaviour and is only observed in a run.

use crate::workflows::step;

const STOP: &str = "cancel-on-fast-gate-failure";
const AGGREGATE: &str = "ci-aggregate";

/// The conjuncts the stop's `if:` carries before its gate group, in order.
const STOP_GUARDS: [&str; 4] = [
    "!cancelled()",
    "github.event_name == 'pull_request'",
    "github.event.pull_request.head.repo.full_name == github.repository",
    "github.event.pull_request.user.login != 'dependabot[bot]'",
];

/// The aggregate's env input that carries each gate's result.
const RESULT_VARIABLES: [(&str, &str); 5] = [
    ("ci", "CI_RESULT"),
    ("identity-classify", "FAST_RESULT"),
    ("causality", "CAUS_RESULT"),
    ("postgres-linked-driver", "PGD_RESULT"),
    ("shipped-features", "SHIP_RESULT"),
];

/// The `if:` of `job`, joined onto one line.
pub(super) fn condition(text: &str, job: &str) -> Option<String> {
    let lines = step::job(text, job)?;
    let mut rest = lines.into_iter().skip_while(|line| !line.starts_with("    if:"));
    let mut out = String::from(rest.next()?.trim_start_matches("    if:").trim_start());
    for line in rest.take_while(|line| line.starts_with("      ")) {
        out.push(' ');
        out.push_str(line.trim());
    }
    Some(out)
}

/// `expr` between its `${{ ` and ` }}`.
fn unwrap(expr: &str) -> Option<&str> {
    expr.strip_prefix("${{ ")?.strip_suffix(" }}")
}

/// `expr` split on `separator` where no parenthesis is open.
fn split_top<'a>(expr: &'a str, separator: &str) -> Vec<&'a str> {
    let (mut parts, mut depth, mut start) = (Vec::new(), 0_usize, 0_usize);
    for (at, ch) in expr.char_indices() {
        match ch {
            '(' => depth = depth.saturating_add(1),
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 && expr.get(at..).is_some_and(|rest| rest.starts_with(separator)) => {
                parts.extend(expr.get(start..at));
                start = at.saturating_add(separator.len());
            }
            _ => {}
        }
    }
    parts.extend(expr.get(start..));
    parts
}

/// The job of one `needs.<job>.result == 'failure'` comparison, and nothing looser.
fn failed_gate(item: &str) -> Option<&str> {
    let job = item.strip_prefix("needs.")?.strip_suffix(".result == 'failure'")?;
    (!job.is_empty() && job.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')).then_some(job)
}

/// The jobs of `needs.<job>.result == 'failure' || ...`, or `None` for any other shape.
fn failed_gates(items: &str) -> Option<Vec<&str>> {
    split_top(items, " || ").into_iter().map(failed_gate).collect()
}

/// The gates the stop acts on, when its `if:` is exactly the committed shape.
fn stop_gates(condition: &str) -> Option<Vec<&str>> {
    let parts = split_top(unwrap(condition)?, " && ");
    let (group, guards) = parts.split_last()?;
    (guards == STOP_GUARDS).then_some(())?;
    failed_gates(group.strip_prefix('(')?.strip_suffix(')')?)
}

/// The gates the aggregate still runs for after a cancel, when its `if:` is exactly the committed shape.
fn rescued_gates(condition: &str) -> Option<Vec<&str>> {
    let parts = split_top(unwrap(condition)?, " && ");
    let [always, group] = parts.as_slice() else { return None };
    (*always == "always()").then_some(())?;
    let alternatives = split_top(group.strip_prefix('(')?.strip_suffix(')')?, " || ");
    let (cancelled, gates) = alternatives.split_first()?;
    (*cancelled == "!cancelled()" && !gates.is_empty()).then_some(())?;
    gates.iter().copied().map(failed_gate).collect()
}

/// Every line of the aggregate job's text that holds `needle`.
fn lines_with(lines: &[&str], needle: &str) -> Vec<usize> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains(needle))
        .map(|(at, _)| at)
        .collect()
}

/// Is `variable` read before each `require QA`, in the release branch and in the other one? A read
/// counts for the first verdict when it sits anywhere ahead of it, and for the later ones when it sits
/// ahead of the branch or after the `else` that opens theirs.
fn read_before_each_verdict(lines: &[&str], variable: &str) -> bool {
    let verdicts = lines_with(lines, "require QA ");
    let Some(branch) = lines_with(lines, "if [ \"$RELEASE_PUSH\" = true ]").first().copied() else {
        return false;
    };
    let Some(otherwise) = lines
        .iter()
        .enumerate()
        .skip(branch)
        .find_map(|(at, line)| (line.trim() == "else").then_some(at))
    else {
        return false;
    };
    let reads = lines_with(lines, &format!("\"${variable}\""));
    !verdicts.is_empty()
        && verdicts.iter().enumerate().all(|(n, verdict)| {
            reads
                .iter()
                .any(|read| read < verdict && (n == 0 || *read < branch || *read > otherwise))
        })
}

pub(super) fn check(ci: &str) -> Vec<String> {
    let (Some(stop), Some(aggregate)) = (condition(ci, STOP), condition(ci, AGGREGATE)) else {
        return vec![format!(
            "early-stop rule: `{STOP}` and `{AGGREGATE}` must both exist with an `if:` - a red fast gate otherwise leaves the QA suites running"
        )];
    };
    let mut out = Vec::new();
    let Some(gates) = stop_gates(&stop) else {
        out.push(format!(
            "early-stop rule: `{STOP}`'s `if:` must be exactly `{}` and a group of `needs.<job>.result == 'failure'` - \
             pull request only, same repository, not Dependabot, and `failure` alone (a skipped or cancelled gate is no verdict)",
            STOP_GUARDS.join(" && ")
        ));
        return out;
    };
    let Some(rescued) = rescued_gates(&aggregate) else {
        out.push(format!(
            "early-stop rule: `{AGGREGATE}`'s `if:` must be exactly `always() && (!cancelled() || needs.<job>.result == 'failure' ...)` - \
             `!cancelled()` skips it once the run is cancelled, and a skipped required job passes"
        ));
        return out;
    };
    let needed = step::job(ci, AGGREGATE).unwrap_or_default();
    for gate in &gates {
        if !rescued.contains(gate) {
            out.push(format!(
                "early-stop rule: `{STOP}` cancels on `{gate}`, which `{AGGREGATE}`'s `if:` does not run for - the cancel would skip the verdict"
            ));
        }
        for owner in [AGGREGATE, STOP] {
            if !super::job_needs(ci, owner).iter().any(|need| need == gate) {
                out.push(format!("early-stop rule: `{gate}` is not in `{owner}`'s `needs`"));
            }
        }
        let read = RESULT_VARIABLES
            .iter()
            .find(|(job, _)| job == gate)
            .is_some_and(|(_, variable)| read_before_each_verdict(&needed, variable));
        if !read {
            out.push(format!(
                "early-stop rule: `{AGGREGATE}` must read `{gate}`'s result before the QA verdict in both branches, which reports 'cancelled' after the stop"
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{AGGREGATE, STOP, check, condition};

    /// The pull-request branch's read of `ci`; the tree-reuse switch relaxes it, so it reads `FRESH`.
    const PULL_REQUEST_CI_READ: &str = "            require ci \"$CI_RESULT\" \"${FRESH:-true}\"\n";

    fn committed() -> String {
        let root = crate::repo::root().expect("repository root");
        std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("read ci.yml")
    }

    /// `ci` with one line of `job` changed: `before` must occur once in that job.
    fn mutate(ci: &str, job: &str, before: &str, after: &str) -> String {
        let body = crate::workflows::step::job(ci, job).expect("the job exists").join("\n");
        assert_eq!(
            body.matches(before).count(),
            1,
            "{job}: ambiguous or missing mutation {before}"
        );
        ci.replacen(&body, &body.replacen(before, after, 1), 1)
    }

    fn refused(mutated: &str, expected: &str) {
        let found = check(mutated);
        assert!(found.iter().any(|p| p.contains(expected)), "{expected}: {found:?}");
    }

    #[test]
    fn the_committed_shape_is_clean() {
        let ci = committed();
        assert_eq!(check(&ci), Vec::<String>::new());
        assert!(condition(&ci, STOP).is_some_and(|stop| stop.contains("github.event_name == 'pull_request'")));
    }

    #[test]
    fn a_missing_job_is_refused() {
        assert_eq!(check("jobs:\n  ci-aggregate:\n    if: ${{ always() }}\n").len(), 1);
    }

    #[test]
    fn an_aggregate_a_cancel_would_skip_or_that_ignores_a_gate_is_refused() {
        let ci = committed();
        let aggregate = condition(&ci, AGGREGATE).expect("the aggregate has an if");
        for after in [
            String::from("${{ !cancelled() }}"),
            String::from("${{ always() && !cancelled() }}"),
            String::from("${{ always() }}"),
            String::from("${{ always() && (!cancelled()) }}"),
            aggregate.replace("needs.ci.result == 'failure'", "needs.ci.result != 'success'"),
        ] {
            refused(
                &mutate(&ci, AGGREGATE, &aggregate, &after),
                "`ci-aggregate`'s `if:` must be exactly",
            );
        }
    }

    #[test]
    fn a_gate_the_stop_acts_on_but_the_aggregate_does_not_rescue_is_refused() {
        let ci = committed();
        let stop = condition(&ci, STOP).expect("the stop has an if");
        let widened = stop.replace(
            "needs.shipped-features.result == 'failure')",
            "needs.shipped-features.result == 'failure' || needs.fuzz-compile.result == 'failure')",
        );
        refused(
            &mutate(&ci, STOP, &stop, &widened),
            "which `ci-aggregate`'s `if:` does not run for",
        );
    }

    #[test]
    fn a_stop_that_is_looser_than_the_committed_guards_is_refused() {
        let ci = committed();
        let stop = condition(&ci, STOP).expect("the stop has an if");
        let body = stop.strip_suffix(" }}").expect("committed shape");
        for after in [
            stop.replace("needs.ci.result == 'failure'", "needs.ci.result != 'success'"),
            stop.replace("needs.ci.result == 'failure'", "needs.ci.result == 'skipped'"),
            stop.replace(" && github.event.pull_request.head.repo.full_name == github.repository", ""),
            stop.replace(" && github.event.pull_request.user.login != 'dependabot[bot]'", ""),
            stop.replace("github.event_name == 'pull_request'", "github.event_name == 'merge_group'"),
            stop.replace("github.event_name == 'pull_request'", "github.event_name != 'push'"),
            format!("{body} || github.event_name == 'push' }}}}"),
            stop.replace("!cancelled()", "always()"),
        ] {
            refused(&mutate(&ci, STOP, &stop, &after), "must be exactly");
        }
    }

    #[test]
    fn a_gate_read_in_one_branch_only_is_refused() {
        let ci = committed();
        let pull_request_branch = PULL_REQUEST_CI_READ;
        assert_eq!(ci.matches(pull_request_branch).count(), 1);
        refused(
            &ci.replacen(pull_request_branch, "", 1),
            "must read `ci`'s result before the QA verdict in both branches",
        );
        let release_branch = "            require ci \"$CI_RESULT\" false\n";
        assert_eq!(ci.matches(release_branch).count(), 1);
        refused(
            &ci.replacen(release_branch, "", 1),
            "must read `ci`'s result before the QA verdict in both branches",
        );
    }

    #[test]
    fn a_read_after_the_release_verdict_does_not_count_for_the_other_branch() {
        let ci = committed();
        let release_verdict = "            require QA \"$QA_RESULT\" false\n";
        let pull_request_read = PULL_REQUEST_CI_READ;
        assert_eq!(ci.matches(release_verdict).count(), 1);
        let moved = ci.replacen(pull_request_read, "", 1).replacen(
            release_verdict,
            &format!("{release_verdict}            require ci \"$CI_RESULT\" false\n"),
            1,
        );
        refused(&moved, "must read `ci`'s result before the QA verdict in both branches");
    }

    #[test]
    fn a_gate_read_after_the_qa_verdict_is_refused() {
        let ci = committed();
        let read = "          require_when_selected causality \"$CAUS_RESULT\" \"$CAUS_REQUIRED\"\n";
        let later = ci.replacen(read, "", 1).replacen(
            "          require_when_selected fuzz-compile",
            &format!("{read}          require_when_selected fuzz-compile"),
            1,
        );
        assert_ne!(later, ci);
        refused(&later, "must read `causality`'s result before the QA verdict");
    }
}
