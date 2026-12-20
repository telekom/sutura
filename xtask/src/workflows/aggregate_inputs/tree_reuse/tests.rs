use super::check;
use crate::workflows::step;

fn committed() -> String {
    let root = crate::repo::root().expect("repository root");
    std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("read ci.yml")
}

/// `ci` with `before` replaced by `after` inside `job`, where it must occur exactly once.
fn mutate(ci: &str, job: &str, before: &str, after: &str) -> String {
    let body = step::job(ci, job).expect("the job exists").join("\n");
    assert_eq!(
        body.matches(before).count(),
        1,
        "{job}: ambiguous or missing mutation {before}"
    );
    ci.replacen(&body, &body.replacen(before, after, 1), 1)
}

fn refused(mutated: &str, expected: &str) {
    let found = check(mutated);
    assert!(
        found.iter().any(|problem| problem.contains(expected)),
        "{expected}: {found:?}"
    );
}

const SWITCHED: &str = "needs.tree-reuse.outputs.reused != 'true'";

#[test]
fn the_committed_tree_reuse_shape_is_clean() {
    assert_eq!(check(&committed()), Vec::<String>::new());
}

#[test]
fn a_missing_lookup_job_is_refused() {
    refused("jobs:\n  classify:\n    runs-on: x\n", "`tree-reuse` is missing");
}

#[test]
fn a_lookup_that_can_write_fail_the_job_or_skip_the_label_is_refused() {
    let ci = committed();
    for (before, after, expected) in [
        (
            "      contents: read",
            "      contents: write",
            "must carry the line `contents: read`",
        ),
        (
            "      actions: read",
            "      actions: write",
            "must carry the line `actions: read`",
        ),
        (
            "        continue-on-error: true\n        env:\n          GH_TOKEN",
            "        env:\n          GH_TOKEN",
            "lookup step must carry the line `continue-on-error: true`",
        ),
        (
            "        if: github.event_name == 'pull_request' && github.event.pull_request.head.repo.full_name == github.repository",
            "        if: github.event_name == 'pull_request'",
            "lookup step must carry the line `if: github.event_name == 'pull_request' && github.event.pull_request.head.repo.full_name == github.repository`",
        ),
        (
            "          FULL: ${{ contains(github.event.pull_request.labels.*.name, 'ci:full') }}",
            "          FULL: false",
            "lookup step must carry the line `FULL:",
        ),
        (
            "        run: bash nix/ci-tree-reuse.sh",
            "        run: echo reused=true >> \"$GITHUB_OUTPUT\"",
            "must carry the line `run: bash nix/ci-tree-reuse.sh`",
        ),
    ] {
        refused(&mutate(&ci, "tree-reuse", before, after), expected);
    }
}

#[test]
fn a_root_that_does_not_wait_or_runs_on_a_looser_condition_is_refused() {
    let ci = committed();
    for root in ["classify", "identity-classify"] {
        for after in [
            "",
            "&& needs.tree-reuse.outputs.reused == 'true'",
            "&& needs.tree-reuse.outputs.reused != 'true' || true",
        ] {
            let mutated = mutate(&ci, root, &format!("&& {SWITCHED}"), after);
            refused(&mutated, &format!("`{root}`'s `if:` must be exactly"));
        }
        refused(
            &mutate(&ci, root, "needs: [tree-reuse]", ""),
            &format!("`{root}` must need exactly `tree-reuse`"),
        );
    }
}

#[test]
fn a_job_other_than_the_roots_that_reads_the_switch_is_refused() {
    let ci = committed();
    let gated = mutate(
        &ci,
        "shipped-features",
        "needs.classify.outputs.rust == 'true'",
        &format!("needs.classify.outputs.rust == 'true' && {SWITCHED}"),
    );
    refused(&gated, "job `shipped-features` reads the tree-reuse switch");
}

#[test]
fn an_aggregate_that_relaxes_more_than_the_four_reads_is_refused() {
    let ci = committed();
    for gate in ["causality", "postgres-linked-driver", "shipped-features"] {
        let variable = match gate {
            "causality" => "CAUS",
            "postgres-linked-driver" => "PGD",
            _ => "SHIP",
        };
        let read = format!("require_when_selected {gate} \"${variable}_RESULT\" \"${variable}_REQUIRED\"");
        let relaxed = format!(r#"require_when_selected {gate} "${variable}_RESULT" "${{FRESH:-true}}""#);
        refused(
            &mutate(&ci, "ci-aggregate", &read, &relaxed),
            "reads FRESH on 1 line(s) beyond the four reads",
        );
    }
}

#[test]
fn an_aggregate_whose_four_reads_or_default_drift_is_refused() {
    const CI_READ: &str = r#"require ci "$CI_RESULT" "${FRESH:-true}""#;
    const QA_READ: &str = r#"require QA "$QA_RESULT" "${FRESH:-true}""#;
    const CI_DRIFTED: &str = r#"require ci "$CI_RESULT" "${FRESH:-false}""#;
    let ci = committed();
    for (before, after, expected) in [
        (CI_READ, CI_DRIFTED, &format!("must carry `{CI_READ}`")),
        (QA_READ, r#"require QA "$QA_RESULT" true"#, &format!("must carry `{QA_READ}`")),
        (
            "FRESH: ${{ needs.tree-reuse.outputs.reused != 'true' }}",
            "FRESH: ${{ needs.tree-reuse.outputs.reused == 'true' }}",
            &String::from("must carry `FRESH: ${{ needs.tree-reuse.outputs.reused != 'true' }}`"),
        ),
        (
            "      tree-reuse,\n",
            "",
            &String::from("`ci-aggregate` must need `tree-reuse`"),
        ),
    ] {
        refused(&mutate(&ci, "ci-aggregate", before, after), expected);
    }
}

#[test]
fn a_receipt_that_stands_in_for_a_verdict_is_refused() {
    let ci = committed();
    for (before, after, expected) in [
        (
            "needs: [tree-reuse, ci-aggregate]",
            "needs: [tree-reuse]",
            "must need `tree-reuse` and `ci-aggregate`",
        ),
        (
            " && needs.ci-aggregate.result == 'success'",
            "",
            "`tree-reuse-receipt`'s `if:` must be exactly",
        ),
        (
            " && needs.tree-reuse.outputs.reused == 'true'",
            "",
            "`tree-reuse-receipt`'s `if:` must be exactly",
        ),
        (
            "name: tree-reuse-receipt from PR run ${{ needs.tree-reuse.outputs.run_id }}",
            "name: tree-reuse-receipt",
            "must carry the run it reused",
        ),
    ] {
        refused(&mutate(&ci, "tree-reuse-receipt", before, after), expected);
    }
}

#[test]
fn a_lookup_job_that_gains_a_write_scope_is_refused() {
    let granted = mutate(
        &committed(),
        "tree-reuse",
        "      actions: read",
        "      actions: read\n      packages: write",
    );
    refused(&granted, "must hold no write scope");
}

#[test]
fn a_second_input_that_reads_the_switch_is_refused() {
    const READ: &str = "FRESH: ${{ needs.tree-reuse.outputs.reused != 'true' }}";
    let extra = format!("{READ}\n          SKIP: ${{{{ needs.tree-reuse.outputs.reused == 'true' }}}}");
    refused(
        &mutate(&committed(), "ci-aggregate", READ, &extra),
        "reads the switch on 2 line(s)",
    );
}
