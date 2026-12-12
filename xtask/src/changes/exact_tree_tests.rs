use std::path::Path;
use std::process::Command;

use super::ci_suites;

fn git(dir: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    crate::repo::strip_git_env(&mut command);
    let output = command.current_dir(dir).args(args).output().expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("git output is UTF-8")
        .trim()
        .to_owned()
}

#[test]
fn exact_tree_with_shared_changes_accounts_for_every_suite() {
    const CHILD: &str = "SUTURA_RECEIPT_FIXTURE";
    if let Some(dir) = std::env::var_os(CHILD) {
        let base = std::env::var("SUTURA_RECEIPT_BASE").expect("base");
        let tested = std::env::var("SUTURA_RECEIPT_TESTED").expect("tested");
        let expected_reuse = std::env::var("SUTURA_RECEIPT_REUSE").expect("expectation") == "yes";
        std::env::set_current_dir(dir).expect("fixture cwd");
        let result = ci_suites::run(&[String::from("--queue"), base, tested]);
        assert!(matches!(result, crate::Verdict::Pass));
        let output = std::fs::read_to_string("output").expect("suite plan output");
        let plan: serde_json::Value =
            serde_json::from_str(output.trim().strip_prefix("suite-plan=").expect("plan prefix")).expect("plan JSON");
        let selected = plan["selected"].as_array().expect("selected IDs");
        let reused = plan["reused"].as_array().expect("reused IDs");
        let target = serde_json::json!("k3s-autoscaling");
        assert_eq!(reused.contains(&target), expected_reuse);
        assert_eq!(selected.contains(&target), !expected_reuse);
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read("devco/ci-suites.json").expect("manifest")).expect("manifest JSON");
        assert_eq!(selected.len() + reused.len(), manifest.as_array().expect("suites").len());
        return;
    }
    assert!(std::env::var_os("NEXTEST").is_some());
    let manifest = crate::repo::root().expect("repository root");
    let dir = std::env::temp_dir().join(format!("sutura-receipts-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).expect("fixture directory");
    std::fs::create_dir_all(dir.join("devco")).expect("manifest directory");
    std::fs::copy(manifest.join("devco/ci-suites.json"), dir.join("devco/ci-suites.json")).expect("suite manifest");
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("manifest");
    std::fs::write(
        dir.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"fixture\"\nversion = \"0.1.0\"\n",
    )
    .expect("lock");
    std::fs::write(dir.join("src/lib.rs"), "").expect("crate");
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.name", "fixture"]);
    git(&dir, &["config", "user.email", "user@example.com"]);
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-qm", "base"]);
    let base = git(&dir, &["rev-parse", "HEAD"]);
    std::fs::write(dir.join("flake.nix"), "{}\n").expect("shared change");
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-qm", "shared change"]);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    for (tested, green, reused) in [
        (&head, r#"["qa / suite (k3s-autoscaling)"]"#, "yes"),
        (&head, "[]", "no"),
        (&head, r#"["qa / suite (other)"]"#, "no"),
        (&base, r#"["qa / suite (k3s-autoscaling)"]"#, "no"),
    ] {
        std::fs::write(dir.join("output"), "").expect("output file");
        let mut command = Command::new(std::env::current_exe().expect("test executable"));
        crate::repo::strip_git_env(&mut command);
        let output = command
            .args([
                "--exact",
                "changes::exact_tree_tests::exact_tree_with_shared_changes_accounts_for_every_suite",
                "--nocapture",
            ])
            .env(CHILD, &dir)
            .env("SUTURA_RECEIPT_BASE", &base)
            .env("SUTURA_RECEIPT_TESTED", tested)
            .env("SUTURA_RECEIPT_REUSE", reused)
            .env("GREEN_JOBS", green)
            .env("GITHUB_OUTPUT", dir.join("output"))
            .output()
            .expect("child test runs");
        assert!(
            output.status.success(),
            "child failed: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "child must run its assertion"
        );
    }
    std::fs::remove_dir_all(dir).expect("remove fixture");
}
