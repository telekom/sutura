//! The real aggregate shell, fed the results a reused run reports.
//!
//! A reuse may skip `classify`, `identity-classify` and `ci` and nothing else: a job that ran must
//! still be green, a selected gate must still run, and an absent verdict is a fresh run.

use crate::workflows::step;

/// Every input the aggregate reads, all quiet: nothing selected, every optional job skipped.
const QUIET: [(&str, &str); 18] = [
    ("CI_RESULT", "success"),
    ("FAST_RESULT", "success"),
    ("PLAN_RESULT", "success"),
    ("QA_RESULT", "success"),
    ("BQ_REQUIRED", "false"),
    ("BQ_RESULT", "skipped"),
    ("DATAHUB_REQUIRED", "false"),
    ("DATAHUB_RESULT", "skipped"),
    ("RELEASE_PUSH", "false"),
    ("RELEASE_RESULT", "skipped"),
    ("CAUS_RESULT", "skipped"),
    ("CAUS_REQUIRED", "false"),
    ("PGD_RESULT", "skipped"),
    ("PGD_REQUIRED", "false"),
    ("SHIP_RESULT", "skipped"),
    ("SHIP_REQUIRED", "false"),
    ("FUZZ_RESULT", "skipped"),
    ("FUZZ_REQUIRED", "false"),
];

/// The aggregate's verdict, and what it printed, with `changes` over [`QUIET`].
fn aggregate(changes: &[(&str, &str)]) -> (bool, String) {
    let root = crate::repo::root().expect("repository root");
    let ci = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("read ci.yml");
    let aggregate = step::named_step(&ci, "ci-aggregate", "Aggregate the required checks").expect("the aggregate step");
    let script = step::shell(&aggregate).into_iter().skip(1).collect::<Vec<_>>().join("\n");
    // A cleared environment: an ambient `FRESH` or result variable would change the verdict.
    let output = std::process::Command::new("bash")
        .args(["--noprofile", "--norc", "-c", &script])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .envs(QUIET)
        .envs(changes.iter().copied())
        .output()
        .expect("the aggregate shell executes");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text)
}

const SKIPPED: [(&str, &str); 3] = [
    ("CI_RESULT", "skipped"),
    ("FAST_RESULT", "skipped"),
    ("PLAN_RESULT", "skipped"),
];

/// A reused run's results: the three roots' dependents skipped, QA skipped with them.
fn reused(extra: &[(&str, &str)]) -> (bool, String) {
    let mut changes = vec![("FRESH", "false"), ("QA_RESULT", "skipped")];
    changes.extend(SKIPPED);
    changes.extend(extra.iter().copied());
    aggregate(&changes)
}

#[test]
fn a_reused_run_may_skip_what_the_reuse_replaces() {
    let (ok, text) = reused(&[]);
    assert!(ok, "{text}");
}

#[test]
fn a_fresh_run_or_an_unset_verdict_may_not_skip_it() {
    for changes in [
        vec![("FRESH", "true"), ("QA_RESULT", "skipped")],
        vec![("QA_RESULT", "skipped")],
        vec![("FRESH", "true"), ("CI_RESULT", "skipped")],
        vec![("FRESH", "true"), ("FAST_RESULT", "skipped")],
        vec![("FRESH", "true"), ("PLAN_RESULT", "skipped")],
    ] {
        let (ok, text) = aggregate(&changes);
        assert!(!ok && text.contains("reported 'skipped'"), "{changes:?}: {text}");
    }
}

#[test]
fn a_reused_run_still_fails_on_a_job_that_ran_and_failed() {
    for (name, result) in [
        ("CI_RESULT", "failure"),
        ("FAST_RESULT", "cancelled"),
        ("QA_RESULT", "failure"),
    ] {
        let (ok, text) = reused(&[(name, result)]);
        assert!(!ok && text.contains(&format!("reported '{result}'")), "{name}: {text}");
    }
}

#[test]
fn a_reuse_does_not_excuse_a_gate_the_run_selected() {
    for (required, result) in [
        ("CAUS_REQUIRED", "CAUS_RESULT"),
        ("PGD_REQUIRED", "PGD_RESULT"),
        ("SHIP_REQUIRED", "SHIP_RESULT"),
    ] {
        let (ok, text) = reused(&[(required, "true"), (result, "skipped")]);
        assert!(!ok && text.contains("must run but reported 'skipped'"), "{required}: {text}");
    }
}
