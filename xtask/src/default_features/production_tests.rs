//! The `check-production` pass refuses what the `--all-targets` passes let through.

use std::path::Path;
use std::process::Command;

use super::{PASSES, invocation};

/// `outer` calls an item of `inner` that only `inner`'s `fake` feature declares, and asks for that
/// feature in its dev-dependencies alone.
fn scratch(root: &Path) {
    for (dir, manifest, source) in [
        (
            "inner",
            "[package]\nname = \"inner\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\nfake = []\n",
            "#[cfg(feature = \"fake\")]\npub fn faked() {}\n",
        ),
        (
            "outer",
            "[package]\nname = \"outer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ninner = { path = \"../inner\" }\n\n\
             [dev-dependencies]\ninner = { path = \"../inner\", features = [\"fake\"] }\n",
            "pub fn production() {\n    inner::faked();\n}\n",
        ),
    ] {
        std::fs::create_dir_all(root.join(dir).join("src")).expect("a scratch member");
        std::fs::write(root.join(dir).join("Cargo.toml"), manifest).expect("a member manifest");
        std::fs::write(root.join(dir).join("src/lib.rs"), source).expect("a source file");
    }
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = [\"inner\", \"outer\"]\n",
    )
    .expect("a workspace manifest");
}

fn compiles(root: &Path, what: &str) -> Option<bool> {
    let pass = PASSES
        .iter()
        .find(|pass| pass.what == what)
        .unwrap_or_else(|| panic!("a `{what}` pass is declared"));
    Command::new("cargo")
        .current_dir(root)
        .env("CARGO_TARGET_DIR", root.join("target"))
        .args(invocation(pass, "outer", None))
        .arg("--quiet")
        .output()
        .ok()
        .map(|out| out.status.success())
}

#[test]
fn a_production_call_of_an_item_only_a_dev_dependency_feature_declares_is_refused_by_the_third_pass_alone() {
    let root = std::env::temp_dir().join(format!("sutura-production-pass-{}", std::process::id()));
    let _swept = std::fs::remove_dir_all(&root);
    scratch(&root);
    // A host with no usable cargo is not this assertion's subject, as in `causality::isolation`.
    // The `--all-targets` pass accepting the scratch workspace is what makes the refusal below mean
    // something: it shows the dev-dependency's feature is on there and cargo ran.
    let seen = compiles(&root, "check").is_some_and(|accepted| accepted);
    let refused = compiles(&root, "check-production").is_some_and(|accepted| !accepted);
    let _swept = std::fs::remove_dir_all(&root);
    assert!(
        !seen || refused,
        "the library target alone has no `fake` feature, so the call must be refused"
    );
}

#[test]
fn the_production_pass_names_no_target_that_builds_dev_dependencies() {
    let pass = PASSES
        .iter()
        .find(|pass| pass.what == "check-production")
        .expect("a `check-production` pass is declared");
    let words = invocation(pass, "sutura-cli", None);
    for forbidden in [
        "--all-targets",
        "--tests",
        "--all-features",
        "--examples",
        "--benches",
        "--workspace",
    ] {
        assert!(
            !words.contains(&forbidden),
            "`{forbidden}` would turn a dev-dependency's features on: {words:?}"
        );
    }
}
