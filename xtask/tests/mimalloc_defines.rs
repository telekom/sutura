#![forbid(unsafe_code)]
//! `check-mimalloc-defines` through the real, built `xtask` binary. These keep the mechanical
//! red-before-green proof: a tree without the gate answers `unknown task`, so every cell here is red
//! against base with nothing written for it.
//! `tests/vendor_count.rs` is the shape this copies.

#![cfg(test)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const GOOD: &str = "MI_SECURE=4 MI_PADDING_CHECK_BYTES=1";
/// A comment that names a posture define is not a second copy of it.
const NIX: &str = "# MI_SECURE=4 is explained where the list is.\nlist = (builtins.fromTOML (builtins.readFile ../.cargo/config.toml)).env.MIMALLOC_DEFINES.value;\n";
const READ: &str = "let defines = posture::resolve(env::var(\"MIMALLOC_DEFINES\").ok().as_deref(), secure);\n";
const APPLY: &str = "for define in &defines { build.define(define.name(), define.value()); }\n";
const BUILD_RS: &str = "// MI_SECURE lives in the config.\nlet defines = posture::resolve(env::var(\"MIMALLOC_DEFINES\").ok().as_deref(), secure);\nfor define in &defines { build.define(define.name(), define.value()); }\n";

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
    let (code, stderr) = verdict("no-entry", "[env]\n", NIX, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("has no `[env] MIMALLOC_DEFINES` entry"), "{stderr}");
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
    for file in [
        ".cargo/config.toml",
        "vendor/mimalloc_rust/libmimalloc-sys/build.rs",
        "nix/mimalloc.nix",
    ] {
        let root = tree("absent", &config(GOOD), NIX, BUILD_RS);
        std::fs::remove_file(root.join(file)).expect("remove one file");
        let output = run(&root);
        std::fs::remove_dir_all(&root).expect("remove the owned fixture");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{file}: {output:?}");
        assert!(stderr.contains(&format!("{file}: could not be read")), "{file}: {stderr}");
    }
}

#[test]
fn the_real_tree_passes_through_the_real_binary() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the repo root");
    let output = run(root);
    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn a_list_wider_than_the_posture_fails_through_the_real_binary() {
    for define in ["MI_SECURE_ENV=0", "MI_ENCODE_FREELIST=0", "MI_PADDING=0"] {
        let (code, stderr) = verdict("wider", &config(&format!("{GOOD} {define}")), NIX, BUILD_RS);
        let name = define.split('=').next().expect("a name");
        assert_eq!(code, Some(1), "{define}: {stderr}");
        assert!(
            stderr.contains(name) && stderr.contains("not part of the allocator's security posture"),
            "{define}: {stderr}"
        );
    }
}

#[test]
fn an_env_key_beside_the_list_fails_through_the_real_binary() {
    for key in [
        "CFLAGS",
        "CXXFLAGS",
        "CFLAGS_x86_64_unknown_linux_musl",
        "HOST_CFLAGS",
        "TARGET_CXX",
        "NIX_CFLAGS_COMPILE_x86_64_unknown_linux_gnu",
        "OTHER",
    ] {
        let text = format!("{}{key} = \"-UMI_SECURE -DMI_SECURE=0\"\n", config(GOOD));
        let (code, stderr) = verdict("env-key", &text, NIX, BUILD_RS);
        assert_eq!(code, Some(1), "{key}: {stderr}");
        assert!(stderr.contains(&format!("`[env] {key}` is not allowed")), "{key}: {stderr}");
    }
}

#[test]
fn a_build_wrapper_in_the_config_fails_through_the_real_binary() {
    for key in ["rustc-wrapper", "rustc-workspace-wrapper", "rustc"] {
        let text = format!("{}[build]\n{key} = \"sccache\"\n", config(GOOD));
        let (code, stderr) = verdict("build-wrapper", &text, NIX, BUILD_RS);
        assert_eq!(code, Some(1), "{key}: {stderr}");
        assert!(stderr.contains(&format!("`[build] {key}` is not allowed")), "{key}: {stderr}");
    }
}

#[test]
fn an_extensionless_cargo_config_fails_through_the_real_binary() {
    let root = tree("shadow", &config(GOOD), NIX, BUILD_RS);
    std::fs::write(root.join(".cargo/config"), config(GOOD)).expect("the shadowing config");
    let output = run(&root);
    std::fs::remove_dir_all(&root).expect("remove the owned fixture");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(".cargo/config exists"),
        "{output:?}"
    );
}

#[test]
fn a_link_override_in_the_config_fails_through_the_real_binary() {
    let text = format!(
        "{}[target.x86_64-unknown-linux-gnu.mimalloc]\nrustc-link-lib = [\"mimalloc\"]\n",
        config(GOOD)
    );
    let (code, stderr) = verdict("link-override", &text, NIX, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("[target.x86_64-unknown-linux-gnu.mimalloc]"), "{stderr}");
}

#[test]
fn an_unrelated_target_table_and_build_key_pass_through_the_real_binary() {
    let text = format!(
        "{}[build]\njobs = 4\n[target.x86_64-unknown-linux-gnu]\nrustflags = [\"-C\", \"target-feature=+crt-static\"]\n",
        config(GOOD)
    );
    let (code, stderr) = verdict("unrelated", &text, NIX, BUILD_RS);
    assert_eq!(code, Some(0), "{stderr}");
}

#[test]
fn a_build_script_that_reads_the_list_and_never_applies_it_fails_through_the_real_binary() {
    let (code, stderr) = verdict(
        "not-applied",
        &config(GOOD),
        NIX,
        &format!("{READ}for define in defines.iter().take(0) {{ build.define(define.name(), define.value()); }}\n"),
    );
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("build.rs") && stderr.contains("for define in &defines"),
        "{stderr}"
    );
    let (code, stderr) = verdict(
        "not-applied-body",
        &config(GOOD),
        NIX,
        &format!("{READ}for define in &defines {{}}\n"),
    );
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("build.define(define.name(), define.value())"), "{stderr}");
    let (code, stderr) = verdict("applied", &config(GOOD), NIX, &format!("{READ}{APPLY}"));
    assert_eq!(code, Some(0), "{stderr}");
}

#[test]
fn a_comment_marker_inside_a_string_does_not_hide_a_define_through_the_real_binary() {
    let build_rs = format!("{BUILD_RS}let _sep = \"//\"; build.define(\"MI_SECURE\", \"0\");\n");
    let (code, stderr) = verdict("string-marker-rs", &config(GOOD), NIX, &build_rs);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("build.rs") && stderr.contains("MI_SECURE"), "{stderr}");
    let nix = format!("{NIX}sep = \"#\"; flags = [ \"-DMI_SECURE=0\" ];\n");
    let (code, stderr) = verdict("string-marker-nix", &config(GOOD), &nix, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr.contains("nix/mimalloc.nix") && stderr.contains("MI_SECURE"),
        "{stderr}"
    );
}

#[test]
fn a_config_that_is_not_toml_fails_through_the_real_binary() {
    let (code, stderr) = verdict("not-toml", "[env\n", NIX, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("is not valid TOML"), "{stderr}");
}

#[test]
fn an_entry_without_a_string_value_fails_through_the_real_binary() {
    let (code, stderr) = verdict("no-value", "[env]\nMIMALLOC_DEFINES = { force = true }\n", NIX, BUILD_RS);
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("has no string `value`"), "{stderr}");
}
