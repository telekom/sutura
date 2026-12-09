#![forbid(unsafe_code)]

//! Exercise the real main-push selector with a fixed checkout and no direct queue suite verdicts.

#![cfg(test)]
#![cfg(unix)]

#[cfg(test)]
#[path = "scratch_tree/mod.rs"]
#[expect(dead_code, reason = "this fixture only needs Tree::of and its root")]
mod scratch_tree;

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Command;

    use super::scratch_tree::Tree;

    #[test]
    fn main_skips_only_suites_with_current_inherited_receipts() {
        const TESTED: &str = "1111111111111111111111111111111111111111";
        let tree = Tree::of(
        "queue-suite-receipts",
        &[
            (
                "devco/ci-suites.json",
                br#"[{"id":"warehouse","venue":"standard","timeout":5,"always":true,"categories":[],"paths":[],"crates":[]}]"#,
            ),
            ("bin/git", b"#!/bin/sh\n[ \"$1\" = rev-parse ] && printf '%s\\n' fixed-tree\n"),
        ],
    );
        let bin = tree.root().join("bin");
        std::fs::set_permissions(bin.join("git"), std::fs::Permissions::from_mode(0o755)).expect("make fake Git executable");
        for (sha, attempt, selected) in [
            ("2222222222222222222222222222222222222222", 1, r#"["warehouse"]"#),
            (TESTED, 0, r#"["warehouse"]"#),
            (TESTED, 1, "[]"),
        ] {
            let receipt = serde_json::json!({ "sha": sha, "run_id": 25, "attempt": attempt, "suite_ids": ["warehouse"] });
            let result = Command::new(env!("CARGO_BIN_EXE_xtask"))
                .args(["ci-suites", "--main-queue", TESTED])
                .current_dir(tree.root())
                .env("PATH", &bin)
                .env("GREEN_JOBS", "[]")
                .env("MAIN_QUEUE_SUITE_RECEIPTS", receipt.to_string())
                .env_remove("GITHUB_OUTPUT")
                .output()
                .expect("execute the real selector");
            assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
            let stdout = String::from_utf8(result.stdout).expect("the plan is text");
            assert!(
                stdout
                    .lines()
                    .any(|line| line.strip_prefix("ci-suites: selected ") == Some(selected)),
                "receipt for {sha} at attempt {attempt}: {stdout}"
            );
        }
    }
}
