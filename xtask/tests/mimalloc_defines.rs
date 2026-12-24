#![forbid(unsafe_code)]
//! `check-mimalloc-defines` through the real, built `xtask` binary. These keep the mechanical
//! red-before-green proof: each cell writes a fixture tree and asserts the verdict and the message, so a
//! gate that stopped refusing one of these turns exactly its cell red.

#![cfg(test)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const GOOD: &str = "MI_SECURE=4 MI_PADDING_CHECK_BYTES=1";
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";
/// A comment that names a posture define is not a second copy of it.
const NIX: &str = "# MI_SECURE=4 is explained where the list is.\nlist = (builtins.fromTOML (builtins.readFile ../.cargo/config.toml)).env.MIMALLOC_DEFINES.value;\n";
const FILES: [&str; 4] = [".cargo/config.toml", "nix/mimalloc.nix", "Cargo.toml", "Cargo.lock"];

fn config(list: &str) -> String {
    format!("[env]\nMIMALLOC_DEFINES = {{ value = \"{list}\", force = true }}\n")
}

fn manifest(entry: &str) -> String {
    format!("[workspace]\nmembers = []\n\n[workspace.dependencies]\nmimalloc = {entry}\n")
}

fn package(name: &str, version: &str, source: Option<&str>, checksum: bool) -> String {
    let source = source.map_or_else(String::new, |source| format!("source = \"{source}\"\n"));
    let checksum = if checksum { "checksum = \"abc\"\n" } else { "" };
    format!("[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n{source}{checksum}\n")
}

/// A lock with the two packages as the gate wants them, and a path package it must not judge.
fn lock_of(mimalloc: &str, sys: &str) -> String {
    format!(
        "version = 4\n\n{}{mimalloc}{sys}",
        package("sutura-cli", "0.1.0", None, false)
    )
}

fn good_lock() -> String {
    lock_of(
        &package("mimalloc", "3.7.3", Some(CRATES_IO), true),
        &package("libmimalloc-sys", "3.7.3", Some(CRATES_IO), true),
    )
}

/// The four files of a clean tree, in the order of [`FILES`].
fn good() -> [String; 4] {
    [
        config(GOOD),
        NIX.to_owned(),
        manifest("{ version = \"=3.7.3\", features = [\"secure\"] }"),
        good_lock(),
    ]
}

/// A fresh fixture tree: the two root markers `repo::root` looks for, and the four files the gate
/// reads, with `changes` written over the clean ones.
fn tree(case: &str, changes: &[(&str, String)]) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mimalloc-defines-{case}-{}", std::process::id()));
    if root.exists() {
        std::fs::remove_dir_all(&root).expect("clearing a stale fixture");
    }
    std::fs::create_dir_all(&root).expect("the fixture root");
    std::fs::write(root.join("flake.nix"), "{ }\n").expect("the root marker");
    for (file, clean) in FILES.into_iter().zip(good()) {
        let text = changes
            .iter()
            .find(|(name, _)| *name == file)
            .map_or(clean, |(_, text)| text.clone());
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
fn verdict(case: &str, changes: &[(&str, String)]) -> (Option<i32>, String) {
    let root = tree(case, changes);
    let output = run(&root);
    std::fs::remove_dir_all(&root).expect("remove the owned fixture");
    (
        output.status.code(),
        String::from_utf8(output.stderr).expect("gate diagnostics"),
    )
}

fn with_config(case: &str, text: String) -> (Option<i32>, String) {
    verdict(case, &[(".cargo/config.toml", text)])
}

fn with_manifest(case: &str, entry: &str) -> (Option<i32>, String) {
    verdict(case, &[("Cargo.toml", manifest(entry))])
}

fn with_lock(case: &str, mimalloc: &str, sys: &str) -> (Option<i32>, String) {
    verdict(case, &[("Cargo.lock", lock_of(mimalloc, sys))])
}

/// A refusal that is exactly the one under test: exit 1, `findings` findings, and `needle` in the
/// message. Counting them keeps a cell from passing on a refusal that has nothing to do with it, as
/// a missing file or a second fault would.
#[track_caller]
fn refused(code: Option<i32>, stderr: &str, findings: usize, needle: &str) {
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains(&format!("FAILED - {findings} finding(s)")), "{stderr}");
    assert!(stderr.contains(needle), "{needle}: {stderr}");
}

#[test]
fn a_tree_with_one_forced_list_and_a_pinned_crate_passes_through_the_real_binary() {
    let (code, stderr) = verdict("clean", &[]);
    assert_eq!(code, Some(0), "{stderr}");
}

#[test]
fn a_dropped_define_fails_through_the_real_binary() {
    let (code, stderr) = with_config("dropped", config("MI_SECURE=4"));
    refused(code, &stderr, 1, "does not define `MI_PADDING_CHECK_BYTES`");
}

#[test]
fn a_changed_value_fails_through_the_real_binary() {
    let list = GOOD.replace("MI_PADDING_CHECK_BYTES=1", "MI_PADDING_CHECK_BYTES=0");
    let (code, stderr) = with_config("changed", config(&list));
    refused(code, &stderr, 1, "sets `MI_PADDING_CHECK_BYTES` to `0`");
}

#[test]
fn a_second_copy_of_a_define_in_nix_fails_through_the_real_binary() {
    let nix = format!("{NIX}flags = [ \"-DMI_SECURE=4\" ];\n");
    let (code, stderr) = verdict("nix-copy", &[("nix/mimalloc.nix", nix)]);
    refused(code, &stderr, 1, "nix/mimalloc.nix: writes `MI_SECURE` in code");
}

#[test]
fn a_weakening_after_a_correct_entry_fails_through_the_real_binary() {
    let (code, stderr) = with_config("weakened-later", config(&format!("{GOOD} MI_SECURE=0")));
    refused(code, &stderr, 1, "sets `MI_SECURE` to `0`");
}

#[test]
fn a_required_define_without_a_value_fails_through_the_real_binary() {
    let list = GOOD.replace("MI_PADDING_CHECK_BYTES=1", "MI_PADDING_CHECK_BYTES");
    let (code, stderr) = with_config("valueless", config(&list));
    refused(code, &stderr, 1, "sets `MI_PADDING_CHECK_BYTES` to no value");
}

#[test]
fn an_item_that_is_not_an_identifier_fails_through_the_real_binary() {
    let (code, stderr) = with_config("not-an-identifier", config(&format!("{GOOD} -UMI_SECURE")));
    refused(code, &stderr, 1, "item `-UMI_SECURE` does not start with a C identifier");
}

#[test]
fn commas_separate_defines_as_they_do_for_upstream() {
    let (code, stderr) = with_config("commas", config(&GOOD.replace(' ', ",")));
    assert_eq!(code, Some(0), "{stderr}");
}

#[test]
fn an_entry_without_force_fails_through_the_real_binary() {
    let bare = format!("[env]\nMIMALLOC_DEFINES = \"{GOOD}\"\n");
    let unforced = format!("[env]\nMIMALLOC_DEFINES = {{ value = \"{GOOD}\" }}\n");
    for (case, text) in [("bare", bare), ("unforced", unforced)] {
        let (code, stderr) = with_config(case, text);
        refused(code, &stderr, 1, "force = true");
    }
}

#[test]
fn a_missing_entry_fails_through_the_real_binary() {
    let (code, stderr) = with_config("no-entry", "[env]\n".to_owned());
    refused(code, &stderr, 1, "has no `[env] MIMALLOC_DEFINES` entry");
}

#[test]
fn a_guarded_define_in_the_list_fails_through_the_real_binary() {
    for name in ["MI_GUARDED", "MI_DEFAULT_GUARDED_SAMPLE_RATE"] {
        let (code, stderr) = with_config(name, config(&format!("{GOOD} {name}=0")));
        refused(
            code,
            &stderr,
            1,
            &format!("lists `{name}`, which the allocator's build no longer carries"),
        );
    }
}

#[test]
fn a_guarded_define_in_nix_fails_through_the_real_binary() {
    let nix = format!("{NIX}flags = [ \"-DMI_GUARDED=1\" ];\n");
    let (code, stderr) = verdict("forbidden-nix", &[("nix/mimalloc.nix", nix)]);
    refused(code, &stderr, 1, "nix/mimalloc.nix: writes `MI_GUARDED` in code");
}

#[test]
fn a_nix_file_that_names_neither_the_config_nor_the_variable_fails_through_the_real_binary() {
    let (code, stderr) = verdict("unwired", &[("nix/mimalloc.nix", "{ }\n".to_owned())]);
    refused(code, &stderr, 2, "does not use `.cargo/config.toml`");
    assert!(stderr.contains("does not use `MIMALLOC_DEFINES`"), "{stderr}");
}

#[test]
fn a_nix_file_that_reads_the_config_but_never_names_the_variable_fails_through_the_real_binary() {
    let nix = "list = builtins.readFile ../.cargo/config.toml;\n".to_owned();
    let (code, stderr) = verdict("no-variable", &[("nix/mimalloc.nix", nix)]);
    refused(code, &stderr, 1, "nix/mimalloc.nix: does not use `MIMALLOC_DEFINES`");
}

#[test]
fn a_nix_file_that_names_the_variable_but_never_reads_the_config_fails_through_the_real_binary() {
    let nix = "env = { MIMALLOC_DEFINES = \"\"; };\n".to_owned();
    let (code, stderr) = verdict("no-config", &[("nix/mimalloc.nix", nix)]);
    refused(code, &stderr, 1, "nix/mimalloc.nix: does not use `.cargo/config.toml`");
}

#[test]
fn an_absent_file_fails_through_the_real_binary() {
    for file in FILES {
        let root = tree("absent", &[]);
        // `Cargo.toml` is also a root marker: without it the binary finds the real repository, so
        // it is made unreadable (not UTF-8) rather than removed.
        if file == "Cargo.toml" {
            std::fs::write(root.join(file), [0xff, 0xfe]).expect("an unreadable manifest");
        } else {
            std::fs::remove_file(root.join(file)).expect("remove one file");
        }
        let output = run(&root);
        std::fs::remove_dir_all(&root).expect("remove the owned fixture");
        refused(
            output.status.code(),
            &String::from_utf8_lossy(&output.stderr),
            1,
            &format!("{file}: could not be read"),
        );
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
        let (code, stderr) = with_config("wider", config(&format!("{GOOD} {define}")));
        let name = define.split('=').next().expect("a name");
        refused(
            code,
            &stderr,
            1,
            &format!("lists `{name}`, which is not part of the allocator's security posture"),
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
        "MIMALLOC_SRC_DIR",
        "OTHER",
    ] {
        let text = format!("{}{key} = \"-UMI_SECURE -DMI_SECURE=0\"\n", config(GOOD));
        let (code, stderr) = with_config("env-key", text);
        refused(code, &stderr, 1, &format!("`[env] {key}` is not allowed"));
    }
}

#[test]
fn a_build_wrapper_in_the_config_fails_through_the_real_binary() {
    for key in ["rustc-wrapper", "rustc-workspace-wrapper", "rustc"] {
        let text = format!("{}[build]\n{key} = \"sccache\"\n", config(GOOD));
        let (code, stderr) = with_config("build-wrapper", text);
        refused(code, &stderr, 1, &format!("`[build] {key}` is not allowed"));
    }
}

#[test]
fn an_extensionless_cargo_config_fails_through_the_real_binary() {
    let root = tree("shadow", &[]);
    std::fs::write(root.join(".cargo/config"), config(GOOD)).expect("the shadowing config");
    let output = run(&root);
    std::fs::remove_dir_all(&root).expect("remove the owned fixture");
    refused(
        output.status.code(),
        &String::from_utf8_lossy(&output.stderr),
        1,
        ".cargo/config exists",
    );
}

#[test]
fn a_link_override_in_the_config_fails_through_the_real_binary() {
    let text = format!(
        "{}[target.x86_64-unknown-linux-gnu.mimalloc]\nrustc-link-lib = [\"mimalloc\"]\n",
        config(GOOD)
    );
    let (code, stderr) = with_config("link-override", text);
    refused(code, &stderr, 1, "[target.x86_64-unknown-linux-gnu.mimalloc]");
}

#[test]
fn a_replaced_source_in_the_config_fails_through_the_real_binary() {
    let text = format!(
        "{}[source.crates-io]\nreplace-with = \"mirror\"\n[source.mirror]\ndirectory = \"vendor\"\n",
        config(GOOD)
    );
    let (code, stderr) = with_config("source", text);
    refused(code, &stderr, 2, "`[source.crates-io]` is not allowed");
    assert!(stderr.contains("`[source.mirror]` is not allowed"), "{stderr}");
}

#[test]
fn a_patch_table_in_the_config_fails_through_the_real_binary() {
    let text = format!("{}[patch.crates-io]\nmimalloc = {{ path = \"elsewhere\" }}\n", config(GOOD));
    let (code, stderr) = with_config("patch", text);
    refused(code, &stderr, 1, "`[patch.crates-io]` is not allowed");
}

#[test]
fn an_unrelated_target_table_and_build_key_pass_through_the_real_binary() {
    let text = format!(
        "{}[build]\njobs = 4\n[target.x86_64-unknown-linux-gnu]\nrustflags = [\"-C\", \"target-feature=+crt-static\"]\n",
        config(GOOD)
    );
    let (code, stderr) = with_config("unrelated", text);
    assert_eq!(code, Some(0), "{stderr}");
}

#[test]
fn a_top_level_key_the_gate_does_not_read_fails_through_the_real_binary() {
    let text = format!("paths = [\"../elsewhere\"]\n{}", config(GOOD));
    let (code, stderr) = with_config("paths", text);
    refused(code, &stderr, 1, "top-level key `paths` is not allowed");
    let text = format!("{}[net]\nretry = 2\n", config(GOOD));
    let (code, stderr) = with_config("net", text);
    refused(code, &stderr, 1, "top-level key `net` is not allowed");
}

#[test]
fn a_comment_marker_inside_a_string_does_not_hide_a_define_through_the_real_binary() {
    let nix = format!("{NIX}sep = \"#\"; flags = [ \"-DMI_SECURE=0\" ];\n");
    let (code, stderr) = verdict("string-marker-nix", &[("nix/mimalloc.nix", nix)]);
    refused(code, &stderr, 1, "nix/mimalloc.nix: writes `MI_SECURE` in code");
}

#[test]
fn a_config_that_is_not_toml_fails_through_the_real_binary() {
    let (code, stderr) = with_config("not-toml", "[env\n".to_owned());
    refused(code, &stderr, 1, ".cargo/config.toml: is not valid TOML");
}

#[test]
fn an_entry_without_a_string_value_fails_through_the_real_binary() {
    let (code, stderr) = with_config("no-value", "[env]\nMIMALLOC_DEFINES = { force = true }\n".to_owned());
    refused(code, &stderr, 1, "has no string `value`");
}

#[test]
fn a_requirement_looser_than_an_exact_release_fails_through_the_real_binary() {
    for requirement in ["3.7.3", "^3.7.3", ">=3.7.3", "=3.7", "=3.7.3-rc.1"] {
        let entry = format!("{{ version = \"{requirement}\", features = [\"secure\"] }}");
        let (code, stderr) = with_manifest("loose", &entry);
        refused(
            code,
            &stderr,
            1,
            &format!("requires `{requirement}`, which is not `=MAJOR.MINOR.PATCH`"),
        );
    }
}

#[test]
fn a_bare_version_string_has_no_features_and_fails_through_the_real_binary() {
    let (code, stderr) = with_manifest("string-pin", "\"=3.7.3\"");
    refused(code, &stderr, 1, "enables features []");
}

#[test]
fn a_feature_set_other_than_secure_fails_through_the_real_binary() {
    for features in [
        "[]",
        "[\"opt_arch\"]",
        "[\"secure\", \"override\"]",
        "[\"secure_basic\"]",
        "[\"secure\", \"secure\"]",
    ] {
        let entry = format!("{{ version = \"=3.7.3\", features = {features} }}");
        let (code, stderr) = with_manifest("features", &entry);
        refused(
            code,
            &stderr,
            1,
            "not exactly [\"secure\"]: other features change the C build",
        );
    }
}

#[test]
fn a_dependency_that_points_elsewhere_than_crates_io_fails_through_the_real_binary() {
    for key in [
        "path = \"vendor/mimalloc\"",
        "git = \"https://example.com/mimalloc\"",
        "registry = \"other\"",
        "package = \"other\"",
    ] {
        let entry = format!("{{ version = \"=3.7.3\", features = [\"secure\"], {key} }}");
        let (code, stderr) = with_manifest("redirected", &entry);
        let name = key.split(' ').next().expect("a key");
        refused(code, &stderr, 1, &format!("sets `{name}`"));
    }
}

#[test]
fn a_dependency_with_no_version_fails_through_the_real_binary() {
    let (code, stderr) = with_manifest("no-version", "{ features = [\"secure\"] }");
    refused(code, &stderr, 1, "has no `version`");
}

#[test]
fn a_manifest_without_the_dependency_fails_through_the_real_binary() {
    let (code, stderr) = verdict("no-pin", &[("Cargo.toml", "[workspace]\nmembers = []\n".to_owned())]);
    refused(code, &stderr, 1, "has no `[workspace.dependencies] mimalloc` entry");
}

#[test]
fn a_manifest_that_is_not_toml_fails_through_the_real_binary() {
    let (code, stderr) = verdict("manifest-not-toml", &[("Cargo.toml", "[workspace\n".to_owned())]);
    refused(code, &stderr, 1, "Cargo.toml: is not valid TOML");
}

#[test]
fn a_package_that_is_not_from_the_registry_fails_through_the_real_binary() {
    let sys = |source| package("libmimalloc-sys", "3.7.3", source, true);
    let published = package("mimalloc", "3.7.3", Some(CRATES_IO), true);
    let (code, stderr) = with_lock("path", &published, &sys(None));
    refused(code, &stderr, 1, "`libmimalloc-sys` has no `source`");
    let (code, stderr) = with_lock("git", &published, &sys(Some("git+https://example.com/mimalloc")));
    refused(
        code,
        &stderr,
        1,
        "`libmimalloc-sys` comes from `git+https://example.com/mimalloc`",
    );
    let patched = package("mimalloc", "3.7.3", None, false);
    let (code, stderr) = with_lock("patched", &patched, &sys(Some(CRATES_IO)));
    refused(code, &stderr, 1, "`mimalloc` has no `source`");
}

#[test]
fn a_package_locked_at_another_version_than_the_pin_fails_through_the_real_binary() {
    let (code, stderr) = with_lock(
        "sys-moved",
        &package("mimalloc", "3.7.3", Some(CRATES_IO), true),
        &package("libmimalloc-sys", "3.7.4", Some(CRATES_IO), true),
    );
    refused(code, &stderr, 1, "`libmimalloc-sys` is locked at `3.7.4`");
    let (code, stderr) = with_lock(
        "mimalloc-moved",
        &package("mimalloc", "3.7.2", Some(CRATES_IO), true),
        &package("libmimalloc-sys", "3.7.3", Some(CRATES_IO), true),
    );
    refused(code, &stderr, 1, "`mimalloc` is locked at `3.7.2`");
}

#[test]
fn a_package_missing_from_the_lock_fails_through_the_real_binary() {
    let published = |name| package(name, "3.7.3", Some(CRATES_IO), true);
    let (code, stderr) = with_lock("no-sys", &published("mimalloc"), "");
    refused(code, &stderr, 1, "`libmimalloc-sys` is not locked");
    let (code, stderr) = with_lock("no-mimalloc", "", &published("libmimalloc-sys"));
    refused(code, &stderr, 1, "`mimalloc` is not locked");
}

#[test]
fn a_package_locked_twice_fails_through_the_real_binary() {
    let again = package("libmimalloc-sys", "3.7.2", Some(CRATES_IO), true);
    let sys = format!("{}{again}", package("libmimalloc-sys", "3.7.3", Some(CRATES_IO), true));
    let (code, stderr) = with_lock("twice", &package("mimalloc", "3.7.3", Some(CRATES_IO), true), &sys);
    refused(code, &stderr, 1, "`libmimalloc-sys` is locked at more than one version");
}

#[test]
fn a_registry_package_without_a_checksum_fails_through_the_real_binary() {
    let (code, stderr) = with_lock(
        "no-checksum",
        &package("mimalloc", "3.7.3", Some(CRATES_IO), false),
        &package("libmimalloc-sys", "3.7.3", Some(CRATES_IO), true),
    );
    refused(code, &stderr, 1, "`mimalloc` has no `checksum`");
}

#[test]
fn a_lock_that_is_not_toml_fails_through_the_real_binary() {
    let (code, stderr) = verdict("lock-not-toml", &[("Cargo.lock", "[[package]\n".to_owned())]);
    refused(code, &stderr, 1, "Cargo.lock: is not valid TOML");
}

/// A lock whose `dependent` package depends on `dependency`, beside the clean pair of packages.
fn lock_with_edge(dependent: &str, dependency: &str) -> String {
    format!(
        "{}[[package]]\nname = \"{dependent}\"\nversion = \"0.1.0\"\ndependencies = [\n \"{dependency}\",\n]\n",
        good_lock()
    )
}

#[test]
fn only_the_allowed_dependents_may_depend_on_the_allocator_crates_through_the_real_binary() {
    let (code, stderr) = verdict(
        "edge-allowed",
        &[("Cargo.lock", lock_with_edge("sutura-cli", "mimalloc 3.7.3"))],
    );
    assert_eq!(code, Some(0), "{stderr}");
    for (dependent, dependency, needle) in [
        (
            "other",
            "libmimalloc-sys 3.7.3",
            "`other` depends on `libmimalloc-sys`, which only `mimalloc` may",
        ),
        (
            "sutura-cli",
            "libmimalloc-sys",
            "`sutura-cli` depends on `libmimalloc-sys`, which only `mimalloc` may",
        ),
        (
            "other",
            "mimalloc",
            "`other` depends on `mimalloc`, which only `sutura-cli` may",
        ),
    ] {
        let (code, stderr) = verdict("edge-refused", &[("Cargo.lock", lock_with_edge(dependent, dependency))]);
        refused(code, &stderr, 1, needle);
    }
}
