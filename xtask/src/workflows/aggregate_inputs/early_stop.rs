//! A pull request run stopped after a red fast gate still ends red on that gate.
//!
//! `cancel-on-fast-gate-failure` cancels the run, and `ci-aggregate`'s `!cancelled()` would then skip
//! it: a skipped required job passes, so the stop would turn a red gate into a merge that waits on
//! nothing. Held here: the stop is pull-request-only and acts on `failure` alone, and the aggregate
//! is conditioned to run after it.

use crate::workflows::step;

const STOP: &str = "cancel-on-fast-gate-failure";

/// The `if:` of `job`, joined onto one line.
fn condition(text: &str, job: &str) -> Option<String> {
    let lines = step::job(text, job)?;
    let mut rest = lines.into_iter().skip_while(|line| !line.starts_with("    if:"));
    let mut out = String::from(rest.next()?.trim_start_matches("    if:").trim_start());
    for line in rest.take_while(|line| line.starts_with("      ")) {
        out.push(' ');
        out.push_str(line.trim());
    }
    Some(out)
}

pub(super) fn check(ci: &str) -> Vec<String> {
    let Some(stop) = condition(ci, STOP) else {
        return vec![format!(
            "early-stop rule: `{STOP}` must exist with an `if:` - a red fast gate otherwise leaves the QA suites running"
        )];
    };
    let mut out = Vec::new();
    if !stop.contains("github.event_name == 'pull_request'") || stop.contains("merge_group") {
        out.push(format!(
            "early-stop rule: `{STOP}` must act on a pull request only - a queue entry's QA verdict is wanted after a red gate"
        ));
    }
    let results: Vec<&str> = stop.split(".result == ").skip(1).collect();
    if results.is_empty() || results.iter().any(|rest| !rest.starts_with("'failure'")) {
        out.push(format!(
            "early-stop rule: `{STOP}` must compare each gate's result to 'failure' alone - a skipped or cancelled gate is no verdict"
        ));
    }
    if !stop.starts_with("${{ !cancelled() &&") {
        out.push(format!(
            "early-stop rule: `{STOP}` must start `!cancelled()` so an already cancelled run is not cancelled again"
        ));
    }
    if !condition(ci, "ci-aggregate").is_some_and(|aggregate| aggregate.starts_with("${{ always() &&")) {
        out.push(String::from(
            "early-stop rule: `ci-aggregate` must run under `always() && (...)` - `!cancelled()` skips it once the run is cancelled, \
             and a skipped required job passes",
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::check;

    const STOP_IF: &str = "${{ !cancelled() && github.event_name == 'pull_request' && (needs.ci.result == 'failure' || needs.causality.result == 'failure') }}";
    const AGGREGATE_IF: &str = "${{ always() && (!cancelled() || needs.ci.result == 'failure') }}";

    fn workflow(stop_if: &str, aggregate_if: &str) -> String {
        format!(
            "jobs:\n  {}:\n    needs: [ci]\n    if: {stop_if}\n    steps:\n      - run: true\n\n  ci-aggregate:\n    needs: [ci]\n    if: {aggregate_if}\n    steps:\n      - run: true\n",
            super::STOP
        )
    }

    #[test]
    fn the_committed_shape_is_clean() {
        assert_eq!(check(&workflow(STOP_IF, AGGREGATE_IF)), Vec::<String>::new());
    }

    #[test]
    fn a_missing_stop_job_is_refused() {
        assert_eq!(check("jobs:\n  ci-aggregate:\n    if: ${{ always() }}\n").len(), 1);
    }

    #[test]
    fn an_aggregate_a_cancel_would_skip_is_refused() {
        let found = check(&workflow(STOP_IF, "${{ !cancelled() }}"));
        assert!(found.iter().any(|p| p.contains("`ci-aggregate` must run under")), "{found:?}");
    }

    #[test]
    fn a_stop_that_reaches_the_queue_or_acts_on_a_skip_is_refused() {
        for (stop, expected) in [
            (
                STOP_IF.replace("github.event_name == 'pull_request'", "github.event_name != 'push'"),
                "pull request only",
            ),
            (
                STOP_IF.replace("needs.ci.result == 'failure'", "needs.ci.result == 'skipped'"),
                "'failure' alone",
            ),
            (STOP_IF.replace("!cancelled()", "always()"), "must start `!cancelled()`"),
        ] {
            let found = check(&workflow(&stop, AGGREGATE_IF));
            assert!(found.iter().any(|p| p.contains(expected)), "{stop}: {found:?}");
        }
    }
}
