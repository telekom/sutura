#![forbid(unsafe_code)]
//! `check-version-bump` refuses a `--bumped-version` whose failure is swallowed and a
//! `contents: write` grant, in the `bump` job or among the workflow's own keys above `jobs:`,
//! through the real binary.
//!
//! A dedicated `tests/` target, so `just causality` can run it against the base tree: the base gate
//! exits 0 over each fixture below, and these cells are red there by assertion.

#![cfg(test)]

use std::path::{Path, PathBuf};
use std::process::Output;

const WORKFLOW: &str = ".github/workflows/version-bump.yml";
const CLIFF: &str = "cliff.toml";

fn repo_file(rel: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the workspace root");
    std::fs::read_to_string(root.join(rel)).expect("a file of the real tree")
}

/// A fresh fixture tree: the two root markers `repo::root` looks for, the given workflow and the
/// real `cliff.toml`.
fn tree(case: &str, workflow: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("version-bump-swallowed-{case}-{}", std::process::id()));
    if root.exists() {
        std::fs::remove_dir_all(&root).expect("clearing a stale fixture");
    }
    std::fs::create_dir_all(root.join(".github/workflows")).expect("the fixture workflow directory");
    for (rel, text) in [
        ("flake.nix", "{ }\n".to_owned()),
        ("Cargo.toml", "[workspace]\nmembers = []\n".to_owned()),
        (WORKFLOW, workflow.to_owned()),
        (CLIFF, repo_file(CLIFF)),
    ] {
        std::fs::write(root.join(rel), text).expect("a fixture file");
    }
    root
}

fn check_version_bump(root: &Path) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("check-version-bump")
        .current_dir(root)
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .expect("execute the real xtask binary")
}

fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn a_bumped_version_whose_failure_is_swallowed_is_refused() {
    let real = repo_file(WORKFLOW);
    let clean = check_version_bump(&tree("real-8", &real));
    assert!(clean.status.success(), "{}", said(&clean));

    for (case, line) in [
        ("both", "--bumped-version 2>/dev/null || true"),
        ("or-true", "--bumped-version || true"),
        ("stderr", "--bumped-version 2>/dev/null"),
        ("colon", "--bumped-version || :"),
        ("tight", "--bumped-version||true"),
        ("spaced-redirect", "--bumped-version 2> /dev/null"),
        ("both-streams", "--bumped-version &>/dev/null"),
    ] {
        let workflow = format!("{real}          next_raw=\"$(nix run .#git-cliff -- {line})\"\n");
        let output = check_version_bump(&tree(case, &workflow));
        let text = said(&output);
        assert_eq!(output.status.code(), Some(1), "{case}: {text}");
        assert!(text.contains("--bumped-version"), "{case}: {text}");
    }
}

#[test]
fn a_bump_job_that_grants_contents_write_is_refused() {
    let real = repo_file(WORKFLOW);
    let clean = check_version_bump(&tree("real-9", &real));
    assert!(clean.status.success(), "{}", said(&clean));

    let anchor = "    environment: release\n";
    assert!(real.contains(anchor), "the fixture anchor moved: {anchor}");
    let workflow = real.replacen(anchor, &format!("{anchor}    permissions:\n      contents: write\n"), 1);
    let output = check_version_bump(&tree("granted", &workflow));
    let text = said(&output);
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(text.contains("contents: write"), "{text}");
}

#[test]
fn a_write_grant_with_a_trailing_comment_or_at_workflow_level_is_refused() {
    let real = repo_file(WORKFLOW);
    let job_anchor = "    environment: release\n";
    let workflow_anchor = "permissions:\n  contents: read\n";
    assert!(real.contains(job_anchor), "the fixture anchor moved: {job_anchor}");
    assert!(real.contains(workflow_anchor), "the fixture anchor moved: {workflow_anchor}");

    for (case, workflow) in [
        (
            "job-commented",
            real.replacen(
                job_anchor,
                &format!("{job_anchor}    permissions:\n      contents: write # reason\n"),
                1,
            ),
        ),
        (
            "workflow",
            real.replacen(workflow_anchor, "permissions:\n  contents: write\n", 1),
        ),
        (
            "workflow-commented",
            real.replacen(workflow_anchor, "permissions:\n  contents: write # reason\n", 1),
        ),
        (
            "workflow-quoted",
            real.replacen(workflow_anchor, "permissions:\n  contents: 'write'\n", 1),
        ),
        ("workflow-all", real.replacen(workflow_anchor, "permissions: write-all\n", 1)),
    ] {
        let output = check_version_bump(&tree(case, &workflow));
        let text = said(&output);
        assert_eq!(output.status.code(), Some(1), "{case}: {text}");
        assert!(text.contains("contents: write"), "{case}: {text}");
    }
}
