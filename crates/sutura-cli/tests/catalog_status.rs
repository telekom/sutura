#![forbid(unsafe_code)]
//! `sutura catalog-status` - `github.com/telekom/sutura#2138` part d, on the composed BINARY rather
//! than the in-crate unit suite: the command reads `catalogs:` through the exact opener `sutura
//! serve`/`sutura mcp` share (`crate::catalog::open_catalog`/`load`), not a directory argument, so
//! this is the one place that proves a declared tree - not a path on the command line - drives it.
//!
//! A spawned binary and not an in-process call, for the reason `crates/sutura-cli/tests/served.rs`
//! and `crates/sutura-cli/tests/declared_source.rs` both give at their own heads: this edition
//! forbids `unsafe_code` and `std::env::set_var` is `unsafe`, so what a test can decide about the
//! process-wide environment the command reads is what a CHILD sees.
//!
//! **One case, deliberately.** `sutura-catalog-local`'s markdown adapter never overrides
//! [`sutura_domain::pinned::SemanticCatalog::load_status`], so every path through it reports clean -
//! the non-empty branch (one or more dropped elements, broken down by reason) is a property of
//! `CatalogLoadStatus::merge` and `crate::catalog::load_status`'s own per-variant match, already
//! covered where those live (`crates/sutura-cli/src/catalog.rs`'s unit tests and
//! `crates/sutura-mcp/src/wire/status.rs`'s `CatalogStatusContent::of`). What ISN'T covered there is
//! the wiring from a declared `catalogs:` tree to this command's own stdout, which is what this test
//! is for.

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// The example this suite reads its catalog from - `examples/single-player`, the same fixture
    /// `declared_source.rs` and `mcp.rs`'s own settings tests both certify against.
    fn example() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/single-player")
    }

    /// A scratch directory of this test's own, inside `target/` - never the repository, never a
    /// shared system temp directory another check could collide in.
    fn scratch(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).expect("a scratch directory is creatable");
        dir
    }

    /// A configuration directory declaring the example's own catalog as `catalogs:` - the shape
    /// `crate::catalog::open_catalog` opens, mirrored off `sutura-cli/src/mcp.rs`'s
    /// `example_composition` fixture rather than written fresh.
    fn config_declaring_catalog(into: &Path) -> PathBuf {
        let dir = into.join("conf");
        std::fs::create_dir_all(&dir).expect("a configuration directory is creatable");
        let catalog_dir = example()
            .join("catalog")
            .canonicalize()
            .expect("the example catalog is there");
        let data_dir = example().join("data").canonicalize().expect("the example data is there");
        std::fs::write(
            dir.join("base.yaml"),
            format!(
                "security:\n  identity: single-user\n  single_user_because: \"one developer, one \
                 laptop, one declared catalog\"\n\
                 catalogs:\n  \
                   - name: \"model\"\n    \
                     kind: \"markdown\"\n    \
                     dir: \"{}\"\n    \
                     data_dir: \"{}\"\n    \
                     version: \"local-working-tree\"\n",
                catalog_dir.display(),
                data_dir.display(),
            ),
        )
        .expect("a settings file is writable");
        dir
    }

    /// The command, with this shell's own `SUTURA_*` variables removed - the same reason
    /// `declared_source.rs`'s own `command` helper gives: a developer environment leaking in would
    /// fail this test over a setting nobody wrote here.
    fn command(config_dir: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sutura"));
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("SUTURA") {
                command.env_remove(key);
            }
        }
        command.env(sutura_config::ENVIRONMENT_VARIABLE, "development");
        command.env(sutura_config::CONFIG_DIR_VARIABLE, config_dir);
        command
    }

    #[test]
    fn catalog_status_reports_clean_for_the_example_catalog() {
        // The example catalog's anchors are certified, so a load of it drops nothing - and the
        // markdown adapter behind `kind: markdown` never overrides `load_status`, so this is the one
        // output it can ever print. What this test actually proves is narrower and is the point:
        // that `catalog-status` opened the DECLARED tree (no directory argument exists on this
        // command) and reached `load`/`load_status` rather than refusing before either ran.
        let dir = scratch("catalog-status-clean");
        let conf = config_declaring_catalog(&dir);

        let output = command(&conf)
            .arg("catalog-status")
            .output()
            .expect("the composed binary runs");
        assert!(
            output.status.success(),
            "code {:?}\n--- stdout ---\n{}\n--- stderr ---\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "clean - this load dropped nothing (5 model(s) kept)\n",
            "stderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
