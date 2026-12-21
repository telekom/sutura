#![forbid(unsafe_code)]
//! The real gate must finish resolved-feature admission before it compiles either shipped root.
//! Fake Cargo owns only the subprocess boundary; no process-global environment or cwd is changed.

// The fixture tree is a [`scratch_tree::Tree`] - the sweep-before-create and the `Drop` sweep the
// module holds are the two halves #938's leftover trap had - rather than the exclusive
// `create_dir` on a pid-keyed path this file carried until #938. The module carries `seal` for
// the in-tree unit tests; this file does not use it, so the include expects `dead_code` on it
// rather than weakening the module for everyone.
#[path = "scratch_tree/mod.rs"]
#[expect(
    dead_code,
    reason = "the module's own tests use `seal` and `Fixture`; this integration test does not"
)]
#[cfg(test)]
mod scratch_tree;

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::fmt::Write as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::{Command, Output};

    use super::scratch_tree::Tree;

    const TARGETS: &[&str] = &[
        "aarch64-unknown-linux-gnu",
        "x86_64-unknown-linux-musl",
        "aarch64-unknown-linux-musl",
        "x86_64-unknown-linux-gnu",
        "x86_64-apple-darwin",
        "aarch64-apple-darwin",
    ];

    const SHIPPED: &str = r#"
let
  crossTargets = [
    "aarch64-unknown-linux-gnu"
    "x86_64-unknown-linux-musl"
    "aarch64-unknown-linux-musl"
  ];
  binaries = [
    { package = "root-one"; }
    { package = "root-two"; }
  ];
  hostRustTarget = {
    "x86_64-linux" = "x86_64-unknown-linux-gnu";
    "aarch64-linux" = "aarch64-unknown-linux-gnu";
    "x86_64-darwin" = "x86_64-apple-darwin";
    "aarch64-darwin" = "aarch64-apple-darwin";
  }.${system} or null;
in {}
"#;

    const CARGO: &str = r#"
set -eu
printf '<%s>' "$@" >>"$SUTURA_FEATURE_LEDGER"
printf '\n' >>"$SUTURA_FEATURE_LEDGER"
case "$1" in
  check|clippy)
    if [ "$SUTURA_FEATURE_CASE" = check-fails ] && [ "$1" = check ] && [ "$4" = root-one ]; then
      exit 23
    fi
    exit 0
    ;;
  tree) ;;
  clean)
    if [ "$SUTURA_FEATURE_CASE" = clean-fails ]; then
      printf 'cargo clean failed: mock disk full\n' >&2
      exit 1
    fi
    printf '     Removed 3 files\n' >&2; exit 0 ;;
  *) exit 42 ;;
esac
package=$5
target=$7
expected="tree --offline --locked --package $package --target $target --edges normal,no-proc-macro --prefix none --format {p}|{f} --color never"
[ "$*" = "$expected" ] || exit 42
last=false
if [ "$package" = root-two ] && [ "$target" = aarch64-apple-darwin ]; then last=true; fi
if "$last"; then
  case "$SUTURA_FEATURE_CASE" in
    empty-output) exit 0 ;;
    invalid-utf8) printf '\377'; exit 0 ;;
    malformed) printf 'sutura-domain not-a-version|\n'; exit 0 ;;
    missing-root) printf 'sutura-domain v0.1.0|\n'; exit 0 ;;
    missing-domain) printf '%s v0.1.0|\n' "$package"; exit 0 ;;
    bad-features) printf '%s v0.1.0|\nsutura-domain v0.1.0|default,,agreement\n' "$package"; exit 0 ;;
  esac
fi
printf '%s v0.1.0 (%s/crates/%s)|\n' "$package" "$PWD" "$package"
printf 'sutura-domain v0.1.0 (%s/crates/sutura-domain)|\n' "$PWD"
printf 'sutura-domain-extra v0.1.0|agreement\n'
printf 'other v1.2.3-alpha.1+build (https://example.com/source#commit)|default\n'
if "$last" && [ "$SUTURA_FEATURE_CASE" = forbidden ]; then
  printf 'sutura-domain v0.1.0 (%s/crates/sutura-domain)|agreement,default\n' "$PWD"
else
  printf 'sutura-domain v0.1.0 (%s/crates/sutura-domain)|agreement-extra,default\n' "$PWD"
fi
if "$last" && [ "$SUTURA_FEATURE_CASE" = nonzero ]; then exit 23; fi
"#;

    #[derive(Debug)]
    struct Observed {
        output: Output,
        ledger: String,
    }

    fn observe(case: &str) -> Observed {
        let shell = Command::new("bash")
            .args(["--noprofile", "--norc", "-c", "command -v bash"])
            .env_remove("BASH_ENV")
            .output()
            .expect("resolve the fixture interpreter before replacing PATH");
        assert!(shell.status.success());
        let shell = String::from_utf8(shell.stdout).expect("the interpreter path is text");
        let tree = Tree::of(
            &format!("default-features-{case}"),
            &[
                ("Cargo.toml", b"[workspace]\n" as &[u8]),
                ("flake.nix", b"{}\n"),
                ("nix/shipped.nix", SHIPPED.as_bytes()),
            ],
        );
        let root = tree.root().to_path_buf();
        let cargo = root.join("bin/cargo");
        std::fs::create_dir_all(cargo.parent().expect("the bin directory")).expect("the fake command directory");
        std::fs::write(&cargo, format!("#!{}\n{CARGO}", shell.trim())).expect("fake Cargo");
        std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755)).expect("executable fake Cargo");
        let ledger = root.join("calls");
        let mut gate = Command::new(env!("CARGO_BIN_EXE_xtask"));
        gate.arg("check-default-features")
            .current_dir(&root)
            .env("PATH", root.join("bin"))
            .env("SUTURA_FEATURE_CASE", case)
            .env("SUTURA_FEATURE_LEDGER", &ledger)
            .env_remove("BASH_ENV");
        if case == "shared-target" || case == "clean-fails" {
            let target = root.join("target");
            std::fs::create_dir_all(&target).expect("the target directory");
            if case == "shared-target" {
                // The warm-start stamp, so the compiles run at the profile the clean removed.
                std::fs::write(target.join(".sutura-warm-start"), "warm").expect("the warm-start stamp");
            }
            gate.env("CARGO_TARGET_DIR", target);
        } else {
            gate.env_remove("CARGO_TARGET_DIR");
        }
        let output = gate.output();
        let calls = std::fs::read_to_string(ledger);
        drop(tree);
        Observed {
            output: output.expect("execute the real xtask binary"),
            ledger: calls.expect("Cargo invocation ledger"),
        }
    }

    fn queries() -> String {
        let mut expected = String::new();
        for package in ["root-one", "root-two"] {
            for target in TARGETS {
                writeln!(expected,
                    "<tree><--offline><--locked><--package><{package}><--target><{target}><--edges><normal,no-proc-macro><--prefix><none><--format><{{p}}|{{f}}><--color><never>"
                ).expect("writing the expected command ledger");
            }
        }
        expected
    }

    const fn expensive() -> &'static str {
        "<check><--all-targets><--package><root-one>\n\
         <clippy><--all-targets><--package><root-one><--><-D><warnings>\n\
         <check><--package><root-one>\n\
         <check><--all-targets><--package><root-two>\n\
         <clippy><--all-targets><--package><root-two><--><-D><warnings>\n\
         <check><--package><root-two>\n"
    }

    /// The expensive passes when the target directory carries the warm-start stamp, so
    /// `profile_for` derives `ci` and every compile carries `--profile ci` matching the clean.
    const fn profiled_expensive() -> &'static str {
        "<check><--all-targets><--profile><ci><--package><root-one>\n\
         <clippy><--all-targets><--profile><ci><--package><root-one><--><-D><warnings>\n\
         <check><--profile><ci><--package><root-one>\n\
         <check><--all-targets><--profile><ci><--package><root-two>\n\
         <clippy><--all-targets><--profile><ci><--package><root-two><--><-D><warnings>\n\
         <check><--profile><ci><--package><root-two>\n"
    }

    #[test]
    fn a_forbidden_feature_at_the_last_root_target_prevents_every_compile() {
        let observed = observe("forbidden");
        assert_eq!(observed.output.status.code(), Some(1), "{observed:?}");
        assert_eq!(
            observed.ledger,
            queries(),
            "no expensive command may precede complete admission"
        );
        let stderr = String::from_utf8(observed.output.stderr).expect("gate diagnostics");
        for detail in ["root-two", "aarch64-apple-darwin", "sutura-domain", "agreement"] {
            assert!(stderr.contains(detail), "the refusal must attribute {detail}: {stderr}");
        }
    }

    #[test]
    fn complete_feature_queries_precede_the_unchanged_compile_and_lint_passes() {
        let mut failures = Vec::new();
        for (case, expected_exit) in [("clean", 0), ("check-fails", 1)] {
            let observed = observe(case);
            let mut expected = queries();
            expected.push_str(expensive());
            if observed.output.status.code() != Some(expected_exit) || observed.ledger != expected {
                failures.push(format!("{case}: {observed:?}"));
            }
        }
        assert!(
            failures.is_empty(),
            "query coverage, ordering, or original passes changed: {failures:#?}"
        );
    }

    #[test]
    fn a_shared_target_directory_is_cleaned_of_first_party_artifacts_before_the_first_compile() {
        let observed = observe("shared-target");
        let mut expected = queries();
        expected.push_str("<clean><--workspace><--profile><ci>\n");
        expected.push_str(profiled_expensive());
        assert_eq!(observed.output.status.code(), Some(0), "{observed:?}");
        assert_eq!(
            observed.ledger, expected,
            "the clean follows admission and precedes every compile, both at profile ci"
        );
        let stdout = String::from_utf8_lossy(&observed.output.stdout);
        assert!(stdout.contains("isolated: removed 3 "), "the count is cargo's own: {stdout}");
    }

    #[test]
    fn a_failed_clean_fails_the_gate_before_any_compile_runs() {
        let observed = observe("clean-fails");
        let mut expected = queries();
        expected.push_str("<clean><--workspace><--profile><ci>\n");
        assert_eq!(
            observed.output.status.code(),
            Some(1),
            "a failed clean must fail the gate: {observed:?}"
        );
        assert_eq!(observed.ledger, expected, "no compile may follow a clean that failed");
        let stderr = String::from_utf8(observed.output.stderr).expect("gate diagnostics");
        assert!(stderr.contains("FAILED"), "the failure must be reported: {stderr}");
    }

    #[test]
    fn an_unreadable_or_incomplete_last_answer_is_not_a_clean_feature_set() {
        let mut failures = Vec::new();
        for case in [
            "empty-output",
            "invalid-utf8",
            "malformed",
            "missing-root",
            "missing-domain",
            "bad-features",
            "nonzero",
        ] {
            let observed = observe(case);
            if observed.output.status.code() != Some(1) || observed.ledger != queries() {
                failures.push(format!("{case}: {observed:?}"));
            }
        }
        assert!(failures.is_empty(), "unmeasured features reached compilation: {failures:#?}");
    }
}
