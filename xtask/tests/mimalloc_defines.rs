#![forbid(unsafe_code)]
//! `check-mimalloc-defines` through the real, built `xtask` binary. The unit cells in the gate's own
//! module prove each branch; these keep the mechanical red-before-green proof: a tree without the
//! gate answers `unknown task`, so every cell here is red against base with nothing written for it.
//! `tests/vendor_count.rs` is the shape this copies.

#![cfg(test)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const GOOD: &str = "MI_SECURE=4 MI_PADDING_CHECK_BYTES=1";
/// A comment that names a posture define is not a second copy of it.
const NIX: &str = "# MI_SECURE=4 is explained where the list is.\nlist = (builtins.fromTOML (builtins.readFile ../.cargo/config.toml)).env.MIMALLOC_DEFINES.value;\n";
const BUILD_RS: &str =
    "// MI_SECURE lives in the config.\nlet d = posture::resolve(env::var(\"MIMALLOC_DEFINES\").ok().as_deref(), secure);\n";

fn config(list: &str) -> String {
    format!("[env]\nMIMALLOC_DEFINES = {{ value = \"{list}\", force = true }}\n")
}

/// A fresh fixture tree: the two root markers `repo::root` looks for, and the three files the gate
/// reads.
fn tree(case: &str, config: &str, nix: &str, build_rs: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mimalloc-defines-{case}-{}", std::process::id()));
    if root.exists() {
        std::fs::remove_dir_all(&root).expect("clearing a stale fixture");
    }
    std::fs::create_dir_all(&root).expect("the fixture root");
    std::fs::write(root.join("flake.nix"), "{ }\n").expect("the first root marker");
    std::fs::write(root.join("Cargo.toml"), "[workspace]\nmembers = []\n").expect("the second root marker");
    for (file, text) in [
        (".cargo/config.toml", config),
        ("nix/mimalloc.nix", nix),
        ("vendor/mimalloc_rust/libmimalloc-sys/build.rs", build_rs),
    ] {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
        std::fs::write(path, text).expect("a fixture file");
    }
    root
}

fn run(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("check-mimalloc-defines")
        .current_dir(root)
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .expect("execute the real xtask binary")
}

/// Run over a fixture, remove it, and return `(exit code, stderr)`.
fn verdict(case: &str, config: &str, nix: &str, build_rs: &str) -> (Option<i32>, String) {
    let root = tree(case, config, nix, build_rs);
    let output = run(&root);
    std::fs::remove_dir_all(&root).expect("remove the owned fixture");
    (
        output.status.code(),
        String::from_utf8(output.stderr).expect("gate diagnostics"),
    )
}

#[test]
fn a_tree_with_one_forced_list_passes_through_the_real_binary() {
    let (code, stderr) = verdict("clean", &config(GOOD), NIX, BUILD_RS);
    assert_eq!(code, Some(0), "{stderr}");
}

#[test]
fn a_dropped_define_fails_through_the_real_binary() {
    let (code, stderr) = verdict("dropped", &config("MI_SECURE=4"), NIX, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("MI_PADDING_CHECK_BYTES"), "{stderr}");
}

#[test]
fn a_changed_value_fails_through_the_real_binary() {
    let list = GOOD.replace("MI_PADDING_CHECK_BYTES=1", "MI_PADDING_CHECK_BYTES=0");
    let (code, stderr) = verdict("changed", &config(&list), NIX, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("MI_PADDING_CHECK_BYTES") && stderr.contains("requires"),
        "{stderr}"
    );
}

#[test]
fn a_second_copy_of_a_define_in_nix_fails_through_the_real_binary() {
    let nix = format!("{NIX}flags = [ \"-DMI_SECURE=4\" ];\n");
    let (code, stderr) = verdict("nix-copy", &config(GOOD), &nix, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("nix/mimalloc.nix") && stderr.contains("MI_SECURE"),
        "{stderr}"
    );
}

#[test]
fn a_weakening_after_a_correct_entry_fails_through_the_real_binary() {
    let (code, stderr) = verdict("weakened-later", &config(&format!("{GOOD} MI_SECURE=0")), NIX, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("MI_SECURE"), "{stderr}");
}

#[test]
fn a_required_define_without_a_value_fails_through_the_real_binary() {
    let list = GOOD.replace("MI_PADDING_CHECK_BYTES=1", "MI_PADDING_CHECK_BYTES");
    let (code, stderr) = verdict("valueless", &config(&list), NIX, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("MI_PADDING_CHECK_BYTES"), "{stderr}");
}

#[test]
fn an_item_that_is_not_an_identifier_fails_through_the_real_binary() {
    let (code, stderr) = verdict("not-an-identifier", &config(&format!("{GOOD} -UMI_SECURE")), NIX, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("-UMI_SECURE"), "{stderr}");
}

#[test]
fn commas_separate_defines_as_they_do_for_upstream() {
    let (code, stderr) = verdict("commas", &config(&GOOD.replace(' ', ",")), NIX, BUILD_RS);
    assert_eq!(code, Some(0), "{stderr}");
}

#[test]
fn an_entry_without_force_fails_through_the_real_binary() {
    let bare = format!("[env]\nMIMALLOC_DEFINES = \"{GOOD}\"\n");
    let unforced = format!("[env]\nMIMALLOC_DEFINES = {{ value = \"{GOOD}\" }}\n");
    for (case, text) in [("bare", bare), ("unforced", unforced)] {
        let (code, stderr) = verdict(case, &text, NIX, BUILD_RS);
        assert_eq!(code, Some(1), "{case}: {stderr}");
        assert!(stderr.contains("force = true"), "{case}: {stderr}");
    }
}

#[test]
fn a_missing_entry_fails_through_the_real_binary() {
    let (code, stderr) = verdict("no-entry", "[env]\nOTHER = \"1\"\n", NIX, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("MIMALLOC_DEFINES"), "{stderr}");
}

#[test]
fn a_second_copy_of_a_define_in_build_rs_fails_through_the_real_binary() {
    let build_rs = format!("{BUILD_RS}build.define(\"MI_PADDING_CHECK_BYTES\", \"1\");\n");
    let (code, stderr) = verdict("rs-copy", &config(GOOD), NIX, &build_rs);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("build.rs") && stderr.contains("MI_PADDING_CHECK_BYTES"),
        "{stderr}"
    );
}

#[test]
fn a_dropped_guarded_define_in_the_list_fails_through_the_real_binary() {
    for name in ["MI_GUARDED", "MI_DEFAULT_GUARDED_SAMPLE_RATE"] {
        let (code, stderr) = verdict(name, &config(&format!("{GOOD} {name}=0")), NIX, BUILD_RS);
        assert_eq!(code, Some(1), "{name}: {stderr}");
        assert!(
            stderr.contains(name) && stderr.contains("no longer carries"),
            "{name}: {stderr}"
        );
    }
}

#[test]
fn a_dropped_guarded_define_in_nix_or_build_rs_fails_through_the_real_binary() {
    let nix = format!("{NIX}flags = [ \"-DMI_GUARDED=1\" ];\n");
    let build_rs = format!("{BUILD_RS}build.define(\"MI_DEFAULT_GUARDED_SAMPLE_RATE\", \"0\");\n");
    let (code, stderr) = verdict("forbidden-nix", &config(GOOD), &nix, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("nix/mimalloc.nix") && stderr.contains("MI_GUARDED"),
        "{stderr}"
    );
    let (code, stderr) = verdict("forbidden-rs", &config(GOOD), NIX, &build_rs);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("build.rs") && stderr.contains("MI_DEFAULT_GUARDED_SAMPLE_RATE"),
        "{stderr}"
    );
}

#[test]
fn a_reader_that_stopped_reading_the_list_fails_through_the_real_binary() {
    let (code, stderr) = verdict("unwired", &config(GOOD), "{ }\n", "fn main() {}\n");
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("nix/mimalloc.nix") && stderr.contains("build.rs"), "{stderr}");
}

#[test]
fn an_absent_file_fails_through_the_real_binary() {
    let root = tree("absent", &config(GOOD), NIX, BUILD_RS);
    std::fs::remove_file(root.join("nix/mimalloc.nix")).expect("remove one reader");
    let output = run(&root);
    std::fs::remove_dir_all(&root).expect("remove the owned fixture");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("nix/mimalloc.nix"),
        "{output:?}"
    );
}

#[test]
fn the_real_tree_passes_through_the_real_binary() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the repo root");
    let output = run(root);
    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
}
