fn ci() -> String {
    let root = crate::repo::root().expect("repository root");
    std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("read CI")
}

fn weakened(before: &str, after: &str) -> Vec<String> {
    let root = crate::repo::root().expect("repository root");
    let ci = ci();
    let release = std::fs::read_to_string(root.join(".github/workflows/release.yml")).expect("read release");
    let tree = crate::scratch_tree::Tree::of(
        "supplemental-queue-validity",
        &[
            (".github/workflows/ci.yml", ci.replacen(before, after, 1).as_bytes()),
            (".github/workflows/release.yml", release.as_bytes()),
        ],
    );
    super::super::aggregate_inputs::problems(tree.root())
}

#[test]
fn supplemental_secrets_runs_on_push() {
    let found = super::check(&ci());
    assert!(!found.iter().any(|line| line.contains("`Secrets`")), "{found:?}");
}

#[test]
fn supplemental_tested_commit_cannot_be_rewired() {
    let found = weakened(
        "          TESTED_COMMIT: ${{ steps.pr-verdict.outputs.tested_commit }}",
        "          TESTED_COMMIT: ${{ steps.pr-verdict.outputs.green_jobs }}",
    );
    assert!(found.iter().any(|line| line.contains("queue-validated rule")), "{found:?}");
}

#[test]
fn supplemental_green_jobs_cannot_be_rewired() {
    let found = weakened(
        "          GREEN_JOBS: ${{ steps.pr-verdict.outputs.green_jobs }}",
        "          GREEN_JOBS: ${{ steps.pr-verdict.outputs.tested_commit }}",
    );
    assert!(found.iter().any(|line| line.contains("queue-validated rule")), "{found:?}");
}

#[test]
fn supplemental_suite_plan_script_cannot_be_skipped() {
    let found = weakened("        run: bash nix/ci-suite-plan.sh", "        run: true");
    assert!(found.iter().any(|line| line.contains("queue-validated rule")), "{found:?}");
}
