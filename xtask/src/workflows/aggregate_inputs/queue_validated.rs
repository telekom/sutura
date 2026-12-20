//! Keep PR verdict collection on the queue event and pin which callers consume it.

use std::path::Path;

use super::job_needs;
use crate::workflows::step;

pub(super) fn check(root: &Path, ci: &str) -> Vec<String> {
    let release = std::fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap_or_default();
    let mut out = Vec::new();
    let lookup = step::named_step(ci, "classify", "Find reusable PR verdicts");
    let lookup_valid = lookup.is_some_and(|lines| {
        lines.contains(&"        id: pr-verdict")
            && lines.contains(&"        if: github.event_name == 'merge_group'")
            && lines.contains(&"        continue-on-error: true")
            && lines.contains(&"        run: bash nix/ci-pr-verdict.sh")
    });
    if !lookup_valid {
        out.push(String::from(
            "queue-validated rule: the lookup must use the checked queue event and fall back on failure",
        ));
    }
    let ci_ready = ["classify"];
    let release_ready = ["qa-plan"];
    let qa_valid = step::job(ci, "classify").is_some_and(|lines| {
        lines.contains(&"      suite-plan: ${{ steps.select.outputs.suite-plan }}")
            && !lines.iter().any(|line| line.contains("sutura-prs.cachix.org"))
    }) && step::named_step(ci, "classify", "Select integration suites").is_some_and(|lines| {
        lines.contains(&"        id: select")
            && lines.contains(&"          TESTED_COMMIT: ${{ steps.pr-verdict.outputs.tested_commit }}")
            && lines.contains(&"          GREEN_JOBS: ${{ steps.pr-verdict.outputs.green_jobs }}")
            && lines.contains(&"          MAIN_SUITE_RECEIPTS: ${{ steps.main-verdict.outputs.suite_receipts }}")
            && lines.contains(&"        run: bash nix/ci-suite-plan.sh")
    }) && qa_uses_plan(ci, "classify")
        && live_jobs_use_plan(ci, &ci_ready);
    if !qa_valid {
        out.push(String::from(
            "queue-validated rule: ordinary QA must use the classifier's evidence and share the plan with the direct live jobs",
        ));
    }
    if !job_needs(ci, "queue-suite-receipt")
        .iter()
        .map(String::as_str)
        .eq(["classify", "qa"])
        || !job_needs(ci, "ci-aggregate").iter().any(|job| job == "queue-suite-receipt")
        || !step::job(ci, "queue-suite-receipt").is_some_and(|lines| {
            lines.contains(
                &"    name: queue-suite-receipt (${{ matrix.suite }}) from PR run ${{ needs.classify.outputs.tested_run_id }}",
            ) && lines.contains(
                &"    if: ${{ !cancelled() && github.event_name == 'merge_group' && needs.qa.result == 'success' && fromJSON(needs.classify.outputs.suite-plan || '{\"reused\":[]}').reused[0] != null }}",
            )
                && lines.contains(&"        suite: ${{ fromJSON(needs.classify.outputs.suite-plan || '{\"reused\":[]}').reused }}")
        })
    {
        out.push(String::from(
            "queue-validated rule: queue receipts must name inherited suites before the aggregate completes",
        ));
    }
    // `gates` runs beside the builds and the plan, and publication is where it is required. Every
    // job that holds a credential or compiles waits for the tag check instead.
    let release_valid = tag_check_holds(&release)
        && job_needs(&release, "qa-plan") == ["tag-on-main"]
        && job_needs(&release, "build") == ["tag-on-main"]
        && job_needs(&release, "gates") == ["tag-on-main"]
        && step::job(&release, "qa-plan").is_some_and(|lines| {
            lines.contains(&"    uses: $/.github/workflows/qa.yml")
                && lines.contains(&"      plan-only: true")
                && lines.contains(&"      run-all-checks: true")
                && lines.contains(&"      fast-checked: true")
                && !lines
                    .iter()
                    .any(|line| line.contains("green-jobs:") || line.contains("tested-commit:"))
        })
        && qa_uses_plan(&release, "qa-plan")
        && step::job(&release, "qa").is_some_and(|lines| lines.contains(&"      run-all-checks: true"))
        && live_jobs_use_plan(&release, &release_ready)
        && ["build", "gates", "qa-plan", "qa", "bigquery-conformance", "e2e-datahub-adbc"]
            .iter()
            .all(|required| job_needs(&release, "publish").iter().any(|need| need == *required));
    if !release_valid {
        out.push(String::from(
            "queue-validated rule: release publication must require full QA and both direct live jobs without PR verdicts",
        ));
    }
    if !step::job(ci, "qa-receipt").is_some_and(|lines| {
        lines.contains(&"    name: QA checkout (${{ github.sha }})")
            && lines.contains(
                &"    if: ${{ !cancelled() && github.event_name == 'pull_request' && needs.ci-aggregate.result == 'success' }}",
            )
    }) || !job_needs(ci, "qa-receipt").iter().any(|need| need == "ci-aggregate")
    {
        out.push(String::from(
            "queue-validated rule: checkout receipts must attest the PR checkout after the required checks",
        ));
    }
    if !job_needs(ci, "causality-receipt").iter().any(|need| need == "causality")
        || !step::job(ci, "causality-receipt").is_some_and(|lines| {
            lines.contains(&"    if: github.event_name == 'pull_request' && needs.causality.outputs.reusable == 'true'")
        })
    {
        out.push(String::from(
            "queue-validated rule: a PR causality receipt requires the causality job's reusable verdict",
        ));
    }
    out
}

/// The tag check runs and can fail the release, and no job past it runs when it did not.
///
/// Limit: this reads the text of `release.yml`. It refuses a status function on a job's own `if:`, a
/// `continue-on-error`, any `if:` on the check's job or step, and a `|| true`, `|| :` or `|| exit 0`
/// after a command in it. The check itself is read as code, comments stripped, and must be the line
/// `git merge-base --is-ancestor "$SHA" origin/main || {` whose block ends in `exit 1`; another
/// spelling of the same bypass is not seen.
fn tag_check_holds(release: &str) -> bool {
    // A status function makes the job run, or run past a failed `needs`, whatever came first.
    let runs_regardless = |line: &str| {
        line.starts_with("    if:")
            && ["always()", "cancelled()", "failure()"]
                .iter()
                .any(|function| line.contains(function))
    };
    let waits = [
        "gates",
        "build",
        "qa-plan",
        "qa",
        "bigquery-conformance",
        "e2e-datahub-adbc",
        "publish",
    ]
    .iter()
    .all(|job| step::job(release, job).is_some_and(|lines| !lines.iter().any(|line| runs_regardless(line))));
    let swallowed = |line: &str| {
        let code = line.split('#').next().unwrap_or_default();
        let trimmed = code.trim_start();
        trimmed.starts_with("if:")
            || trimmed.starts_with("- if:")
            || code.contains("continue-on-error")
            || ["|| true", "|| :", "|| exit 0"].iter().any(|escape| code.contains(escape))
    };
    waits
        && step::job(release, "tag-on-main").is_some_and(|lines| {
            let code: Vec<&str> = lines
                .iter()
                .map(|line| line.split(" #").next().unwrap_or_default().trim())
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .collect();
            let refuses = code
                .iter()
                .copied()
                .skip_while(|line| *line != "git merge-base --is-ancestor \"$SHA\" origin/main || {")
                .skip(1)
                .take_while(|line| *line != "}")
                .last()
                == Some("exit 1");
            refuses && !code.iter().any(|line| swallowed(line))
        })
}

fn qa_uses_plan(workflow: &str, planner: &str) -> bool {
    job_needs(workflow, "qa") == [planner]
        && step::job(workflow, "qa").is_some_and(|lines| {
            lines.contains(&"    uses: $/.github/workflows/qa.yml")
                && lines
                    .iter()
                    .any(|line| *line == format!("      suite-plan: ${{{{ needs.{planner}.outputs.suite-plan }}}}"))
                && !lines
                    .iter()
                    .any(|line| line.contains("green-jobs:") || line.contains("tested-commit:"))
        })
}

fn live_jobs_use_plan(workflow: &str, ready: &[&str]) -> bool {
    ["bigquery-conformance", "e2e-datahub-adbc"].iter().all(|job| {
        job_needs(workflow, job).iter().map(String::as_str).eq(ready.iter().copied())
            && step::job(workflow, job).is_some_and(|lines| lines.contains(&"    environment: bq-test"))
            && step::named_step(workflow, job, "Run live suite").is_some_and(|lines| {
                lines.contains(&"          SUTURA_BQ_KEY: ${{ secrets.svc_suturua_bq_ci }}")
                    && lines
                        .iter()
                        .any(|line| *line == format!("        run: bash nix/ci-live-qa.sh {job}"))
            })
    })
}

#[cfg(test)]
mod reuse_aggregate;
#[cfg(test)]
mod reuse_queue;
#[cfg(test)]
mod tests {
    use super::check;

    /// A minimal, release-shaped `.github/workflows/release.yml`, with the `qa-plan` job's
    /// `with:` block swapped in by the caller - this is the one axis the test below varies.
    fn release_fixture(qa_plan_with: &str) -> String {
        format!(
            "jobs:\n\
             \x20 tag-on-main:\n\
             \x20   runs-on: ubuntu-latest\n\
             \x20   steps:\n\
             \x20     - run: |\n\
             \x20         git merge-base --is-ancestor \"$SHA\" origin/main || {{\n\
             \x20           echo \"::error::not on main\"\n\
             \x20           exit 1\n\
             \x20         }}\n\
             \n\
             \x20 gates:\n\
             \x20   needs: [tag-on-main]\n\
             \x20   steps:\n\
             \x20     - run: echo gates\n\
             \n\
             \x20 build:\n\
             \x20   needs: [tag-on-main]\n\
             \x20   steps:\n\
             \x20     - run: echo build\n\
             \n\
             \x20 qa-plan:\n\
             \x20   needs: [tag-on-main]\n\
             \x20   uses: $/.github/workflows/qa.yml\n\
             \x20   with:\n\
             {qa_plan_with}\
             \n\
             \x20 qa:\n\
             \x20   needs: [qa-plan]\n\
             \x20   uses: $/.github/workflows/qa.yml\n\
             \x20   with:\n\
             \x20     run-all-checks: true\n\
             \x20     suite-plan: ${{{{ needs.qa-plan.outputs.suite-plan }}}}\n\
             \n\
             \x20 e2e-datahub-adbc:\n\
             \x20   needs: [qa-plan]\n\
             \x20   environment: bq-test\n\
             \x20   steps:\n\
             \x20     - name: Run live suite\n\
             \x20       env:\n\
             \x20         SUTURA_BQ_KEY: ${{{{ secrets.svc_suturua_bq_ci }}}}\n\
             \x20       run: bash nix/ci-live-qa.sh e2e-datahub-adbc\n\
             \n\
             \x20 bigquery-conformance:\n\
             \x20   needs: [qa-plan]\n\
             \x20   environment: bq-test\n\
             \x20   steps:\n\
             \x20     - name: Run live suite\n\
             \x20       env:\n\
             \x20         SUTURA_BQ_KEY: ${{{{ secrets.svc_suturua_bq_ci }}}}\n\
             \x20       run: bash nix/ci-live-qa.sh bigquery-conformance\n\
             \n\
             \x20 publish:\n\
             \x20   needs: [build, gates, qa-plan, qa, bigquery-conformance, e2e-datahub-adbc]\n\
             \x20   steps:\n\
             \x20     - run: echo publish\n"
        )
    }

    /// A scratch directory removed on drop, so a panic between creation and cleanup does not
    /// leak it - unlike a bare `remove_dir_all` at the end of the function, which a failed
    /// assertion skips entirely.
    struct ScratchDir(std::path::PathBuf);

    impl Drop for ScratchDir {
        fn drop(&mut self) {
            if let Err(err) = std::fs::remove_dir_all(&self.0) {
                eprintln!("scratch dir cleanup failed for {}: {err}", self.0.display());
            }
        }
    }

    /// Writes `release` to a scratch `.github/workflows/release.yml` and returns `check`'s
    /// verdict over it - `check` reads `release.yml` off disk, so this is the cheapest fixture
    /// that reaches it without a second, filesystem-free entry point.
    fn release_problems(release: &str) -> Vec<String> {
        let dir = ScratchDir(std::env::temp_dir().join(format!(
            "queue-validated-fixture-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        )));
        let workflows = dir.0.join(".github/workflows");
        std::fs::create_dir_all(&workflows).expect("scratch workflows dir");
        std::fs::write(workflows.join("release.yml"), release).expect("write release.yml fixture");
        check(&dir.0, "jobs:\n")
    }

    const RELEASE_RULE: &str =
        "queue-validated rule: release publication must require full QA and both direct live jobs without PR verdicts";

    #[test]
    fn release_qa_plan_without_fast_checked_is_red() {
        let release = release_fixture("\x20     plan-only: true\n\x20     run-all-checks: true\n");
        let problems = release_problems(&release);
        assert!(
            problems.iter().any(|p| p == RELEASE_RULE),
            "missing fast-checked must redden the release rule: {problems:?}"
        );
    }

    #[test]
    fn release_qa_plan_with_fast_checked_is_green() {
        let release = release_fixture("\x20     plan-only: true\n\x20     fast-checked: true\n\x20     run-all-checks: true\n");
        let problems = release_problems(&release);
        assert!(
            !problems.iter().any(|p| p == RELEASE_RULE),
            "a compliant release fixture must not trip the release rule: {problems:?}"
        );
    }

    /// Publication stays behind `gates`, and the credentialed jobs behind the tag check, whatever
    /// else runs beside them.
    #[test]
    fn a_release_that_publishes_without_gates_or_plans_before_the_tag_check_is_red() {
        let green = release_fixture("\x20     plan-only: true\n\x20     fast-checked: true\n\x20     run-all-checks: true\n");
        assert!(!release_problems(&green).iter().any(|p| p == RELEASE_RULE));
        for (before, after) in [
            (
                "needs: [build, gates, qa-plan, qa, bigquery-conformance, e2e-datahub-adbc]",
                "needs: [build, qa-plan, qa, bigquery-conformance, e2e-datahub-adbc]",
            ),
            ("  qa-plan:\n    needs: [tag-on-main]", "  qa-plan:\n    needs: []"),
            ("  build:\n    needs: [tag-on-main]", "  build:\n    needs: [gates]"),
            ("  gates:\n    needs: [tag-on-main]", "  gates:\n    needs: []"),
            (
                "  qa-plan:\n    needs: [tag-on-main]",
                "  qa-plan:\n    needs: [tag-on-main]\n    if: always()",
            ),
            (
                "  build:\n    needs: [tag-on-main]",
                "  build:\n    needs: [tag-on-main]\n    if: ${{ !cancelled() }}",
            ),
            (
                "  bigquery-conformance:\n    needs: [qa-plan]",
                "  bigquery-conformance:\n    needs: [qa-plan]\n    if: ${{ !cancelled() }}",
            ),
            (
                "  e2e-datahub-adbc:\n    needs: [qa-plan]",
                "  e2e-datahub-adbc:\n    needs: [qa-plan]\n    if: always()",
            ),
            (
                "  tag-on-main:\n    runs-on: ubuntu-latest",
                "  tag-on-main:\n    runs-on: ubuntu-latest\n    continue-on-error: true",
            ),
            ("git merge-base --is-ancestor", "git rev-parse"),
            (
                "  publish:\n    needs: [build, gates,",
                "  publish:\n    if: always() && startsWith(github.ref, 'refs/tags/v')\n    needs: [build, gates,",
            ),
            (
                "  qa-plan:\n    needs: [tag-on-main]",
                "  qa-plan:\n    needs: [tag-on-main]\n    if: ${{ failure() }}",
            ),
            ("      - run: |\n        ", "      - if: false\n        run: |\n        "),
            (
                "            exit 1\n          }\n",
                "            exit 1\n          } || true\n",
            ),
            ("            exit 1\n", "            exit 0\n"),
            (
                "          git merge-base --is-ancestor \"$SHA\" origin/main || {\n            echo \"::error::not on main\"\n            exit 1\n          }\n",
                "          # git merge-base --is-ancestor \"$SHA\" origin/main || {\n          #   echo \"::error::not on main\"\n          #   exit 1\n          # }\n          true\n",
            ),
            ("origin/main || {\n", "origin/main && {\n"),
            (
                "  tag-on-main:\n    runs-on: ubuntu-latest",
                "  tag-on-main:\n    runs-on: ubuntu-latest\n    if: github.ref != ''",
            ),
        ] {
            assert_eq!(green.matches(before).count(), 1, "{before}");
            let problems = release_problems(&green.replacen(before, after, 1));
            assert!(problems.iter().any(|p| p == RELEASE_RULE), "{before}: {problems:?}");
        }
    }
}
