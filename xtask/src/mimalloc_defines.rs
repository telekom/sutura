//! `check-mimalloc-defines`: the allocator's security defines are listed in `.cargo/config.toml`, held
//! equal to [`posture::POSTURE`], and the files that read the list are held to read it and not restate it.
//!
//! The C is compiled by two paths - the vendored `libmimalloc-sys/build.rs` (bare cargo, and the
//! nix clippy and nextest checks) and `nix/mimalloc.nix` (the cached archive the shipped binaries
//! link). Each used to carry its own list, and `VENDOR.md` recorded the hazard: `MI_PADDING_CHECK_BYTES`
//! was on one side only until it was found by hand. Now `.cargo/config.toml`'s `[env] MIMALLOC_DEFINES`
//! is the list, both paths read it, and this gate holds four parts of that arrangement. It reads
//! `.cargo/config.toml`, `nix/mimalloc.nix` and `build.rs`, and compiles in `posture.rs`, which
//! carries [`posture::POSTURE`]:
//!
//! 1. the entry is a forced table whose value is a valid list that is exactly [`posture::POSTURE`]:
//!    every define at that value, and no other name. The entry and `POSTURE` are two copies by design,
//!    and this check holds them equal;
//! 2. `nix/mimalloc.nix` reads `.cargo/config.toml` and writes no posture or forbidden define itself;
//! 3. `build.rs` reads `MIMALLOC_DEFINES` through [`posture`], applies the result in a loop, and
//!    writes no posture or forbidden define itself;
//! 4. no extensionless `.cargo/config` sits beside `.cargo/config.toml` (cargo would prefer that
//!    file), `.cargo/config.toml`'s `[env]` holds only `MIMALLOC_DEFINES` (any other variable could reach the C compiler,
//!    and the names that do are an open set, so this is an allowlist), `[build]` sets none of
//!    [`BUILD_KEYS`], and there is no `[target.*.mimalloc]` override (cargo would skip `build.rs`).
//!
//! [`posture`] is `vendor/mimalloc_rust/libmimalloc-sys/posture.rs`, included by path: the file
//! `build.rs` compiles is the file the tests here run, so the build refusal is tested, not described.
//!
//! LIMITS. `build.rs`, `VENDOR.md`, `.cargo/config.toml` and the skill point here and restate some.
//!
//! - NOT READ: `Cargo.toml` (the `mimalloc` path dependency), `vendor/mimalloc_rust/Cargo.toml`,
//!   `vendor/mimalloc_rust/libmimalloc-sys/Cargo.toml` (it holds `build` and `links`), any file under `vendor/mimalloc_rust/libmimalloc-sys/c_src` (an `#undef` in one reaches the bare-cargo
//!   build, and no gate compares that tree with upstream), `nix/shipped.nix` (which archive ships), and
//!   the dev-shell environment.
//! - In `.cargo/config.toml` only `[env]`, the [`BUILD_KEYS`] of `[build]` and `[target.*.mimalloc]`
//!   are read. Other `[build]` keys, other `[target.*]` keys (linker, rustflags), other tables, the
//!   shell, other cargo configs and `--config` are not.
//! - The bare-cargo build can have its compile line changed by any compiler or flag variable cc-rs
//!   reads from the environment (`CC*`, `CFLAGS*`, their `HOST_` and `TARGET_` variants) and, on nix,
//!   the cc-wrapper's `NIX_CFLAGS_COMPILE*`. No check here reads that build back at run time. A
//!   prebuilt archive named by `SUTURA_MIMALLOC_LIB_DIR` is not inspected by `build.rs`.
//! - The check on 2 and 3 is textual, over code with whole-line comments stripped, so a define
//!   spelled in a way no posture name appears in (`concat!`, `format!`) is not seen, a block comment
//!   is read as code, and the loop is found by its text, not run. How `build.rs` computes `secure` is
//!   not held. The gate does not compare nix's own parse of the list (`mimallocDefines`) with
//!   `POSTURE`: `expectMacro` in `nix/mimalloc.nix` checks that parse against the preprocessor, not
//!   against `POSTURE`. `nix/assert-allocator-posture.sh` reads the linked binary, in the cross-link job only: it reads a
//!   binary for `x86_64-unknown-linux-musl`, and the `aarch64-unknown-linux-gnu` leg prints NOT RUN.
//! - It does not stop one change from editing the list, [`posture::POSTURE`] and this gate together;
//!   that is a review decision.

use std::fmt;
use std::path::Path;

use crate::Verdict;
use crate::repo;

#[path = "../../vendor/mimalloc_rust/libmimalloc-sys/posture.rs"]
mod posture;

const NAME: &str = "xtask check-mimalloc-defines";
const CONFIG: &str = ".cargo/config.toml";
const SHADOW_CONFIG: &str = ".cargo/config";
const NIX: &str = "nix/mimalloc.nix";
const BUILD_RS: &str = "vendor/mimalloc_rust/libmimalloc-sys/build.rs";
const VARIABLE: &str = "MIMALLOC_DEFINES";

/// Why `.cargo/config.toml` does not carry a usable list.
#[derive(Debug, PartialEq, Eq)]
enum ConfigFault {
    NotToml(String),
    NoEntry,
    /// A bare string, or a table without `force = true`: an ambient variable would replace it.
    NotForced,
    NoValue,
    Posture(posture::PostureError),
}

/// The `[build]` keys that replace or wrap rustc, and why each is refused.
const BUILD_KEYS: [(&str, &str); 3] = [
    (
        "rustc-wrapper",
        "cc-rs reads `RUSTC_WRAPPER` and puts one named `sccache`, `cachepot`, `buildcache` or `kache` in front of the C compiler",
    ),
    ("rustc-workspace-wrapper", "it wraps rustc for the workspace crates"),
    ("rustc", "it replaces rustc for every compile, build scripts included"),
];

impl fmt::Display for ConfigFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotToml(reason) => write!(f, "is not valid TOML: {reason}"),
            Self::NoEntry => write!(f, "has no `[env] {VARIABLE}` entry"),
            Self::NotForced => write!(
                f,
                "`{VARIABLE}` is not a table with `force = true`, so an ambient variable would replace the list"
            ),
            Self::NoValue => write!(f, "`{VARIABLE}` has no string `value`"),
            Self::Posture(error) => write!(f, "{error}"),
        }
    }
}

/// One thing the gate refuses.
#[derive(Debug, PartialEq, Eq)]
enum Finding {
    Unreadable {
        file: &'static str,
        kind: std::io::ErrorKind,
    },
    Config(ConfigFault),
    /// An `[env]` key other than the list: it could reach the C compiler, and the names that do are an open set.
    EnvKey {
        key: String,
    },
    /// A `[build]` key that replaces or wraps rustc.
    BuildKey {
        key: &'static str,
        why: &'static str,
    },
    /// An extensionless `.cargo/config`: cargo uses it instead of `.cargo/config.toml` when both exist.
    ShadowConfig,
    /// A `[target.<triple>.mimalloc]` table: cargo would skip `build.rs` for the `links` crate.
    LinkOverride {
        triple: String,
    },
    /// A posture or forbidden define written in code, where it can drift from the list.
    HandWritten {
        file: &'static str,
        name: &'static str,
    },
    /// The file does not point at the one list, or does not apply it.
    NotWired {
        file: &'static str,
        needs: &'static str,
    },
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { file, kind } => write!(f, "{file}: could not be read ({kind})"),
            Self::Config(fault) => write!(f, "{CONFIG}: {fault}"),
            Self::EnvKey { key } => write!(
                f,
                "{CONFIG}: `[env] {key}` is not allowed: `[env]` holds only `{VARIABLE}`, because the variables that reach the C compiler are an open set"
            ),
            Self::BuildKey { key, why } => write!(f, "{CONFIG}: `[build] {key}` is not allowed: {why}"),
            Self::ShadowConfig => write!(
                f,
                ".cargo/config exists: cargo uses the file without the extension when both exist, so it would replace {CONFIG}"
            ),
            Self::LinkOverride { triple } => write!(
                f,
                "{CONFIG}: `[target.{triple}.mimalloc]` overrides the `links = \"mimalloc\"` build, so cargo would skip `build.rs` and every check in it"
            ),
            Self::HandWritten { file, name } => write!(
                f,
                "{file}: writes `{name}` in code. The list is `{CONFIG}`'s `{VARIABLE}`; a second copy is how the two build paths drift"
            ),
            Self::NotWired { file, needs } => {
                write!(f, "{file}: does not use `{needs}`, so it does not read or apply the one list")
            }
        }
    }
}

/// `text` without the lines that start, once trimmed, with `marker`. A marker inside a string is
/// code, so `let _sep = "//"; build.define(...)` is still read.
fn code_of(text: &str, marker: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with(marker))
        .collect::<Vec<_>>()
        .join("\n")
}

fn parse_config(text: &str) -> Result<toml::Table, ConfigFault> {
    text.parse()
        .map_err(|error: toml::de::Error| ConfigFault::NotToml(error.message().to_owned()))
}

/// What `.cargo/config.toml` holds beside the list: other `[env]` keys, `[build]` keys that replace or wrap rustc, and the
/// `mimalloc` link overrides under `[target]`.
fn config_hazards(table: &toml::Table) -> Vec<Finding> {
    let env = table.get("env").and_then(toml::Value::as_table);
    let keys = env
        .into_iter()
        .flat_map(toml::Table::keys)
        .filter(|key| key.as_str() != VARIABLE)
        .map(|key| Finding::EnvKey { key: key.clone() });
    let build = table.get("build").and_then(toml::Value::as_table);
    let build_keys = BUILD_KEYS
        .into_iter()
        .filter(|(key, _)| build.is_some_and(|build| build.contains_key(*key)))
        .map(|(key, why)| Finding::BuildKey { key, why });
    let targets = table.get("target").and_then(toml::Value::as_table);
    let overrides = targets
        .into_iter()
        .flatten()
        .filter(|(_, target)| target.as_table().is_some_and(|target| target.contains_key("mimalloc")))
        .map(|(triple, _)| Finding::LinkOverride { triple: triple.clone() });
    keys.chain(build_keys).chain(overrides).collect()
}

fn config_list(table: &toml::Table) -> Result<Vec<posture::Define>, ConfigFault> {
    let entry = table
        .get("env")
        .and_then(toml::Value::as_table)
        .and_then(|env| env.get(VARIABLE))
        .ok_or(ConfigFault::NoEntry)?;
    let entry = entry
        .as_table()
        .filter(|entry| entry.get("force").and_then(toml::Value::as_bool) == Some(true));
    let value = entry
        .ok_or(ConfigFault::NotForced)?
        .get("value")
        .and_then(toml::Value::as_str)
        .ok_or(ConfigFault::NoValue)?;
    posture::resolve(Some(value), true).map_err(ConfigFault::Posture)
}

/// Findings for a file that must read the list and not restate it.
fn check_reader(file: &'static str, text: &str, marker: &str, needs: &[&'static str]) -> Vec<Finding> {
    let code = code_of(text, marker);
    let unwired = needs
        .iter()
        .filter(|needed| !code.contains(**needed))
        .map(|needs| Finding::NotWired { file, needs });
    let written = posture::POSTURE
        .iter()
        .map(|(name, _)| name)
        .chain(&posture::FORBIDDEN)
        .filter(|name| code.contains(**name))
        .map(|name| Finding::HandWritten { file, name });
    unwired.chain(written).collect()
}

fn read(root: &Path, file: &'static str) -> Result<String, Finding> {
    std::fs::read_to_string(root.join(file)).map_err(|error| Finding::Unreadable {
        file,
        kind: error.kind(),
    })
}

/// What [`judge`] found: the refusals, and the defines when `.cargo/config.toml` carries a good list.
struct Judgement {
    findings: Vec<Finding>,
    defines: Vec<posture::Define>,
}

fn judge(root: &Path) -> Judgement {
    let mut findings = Vec::new();
    let mut defines = Vec::new();
    if root.join(SHADOW_CONFIG).exists() {
        findings.push(Finding::ShadowConfig);
    }
    match read(root, CONFIG) {
        Err(finding) => findings.push(finding),
        Ok(text) => match parse_config(&text) {
            Err(fault) => findings.push(Finding::Config(fault)),
            Ok(table) => {
                findings.extend(config_hazards(&table));
                match config_list(&table) {
                    Ok(list) => defines = list,
                    Err(fault) => findings.push(Finding::Config(fault)),
                }
            }
        },
    }
    match read(root, NIX) {
        Err(finding) => findings.push(finding),
        Ok(text) => findings.extend(check_reader(NIX, &text, "#", &[".cargo/config.toml", VARIABLE])),
    }
    match read(root, BUILD_RS) {
        Err(finding) => findings.push(finding),
        Ok(text) => findings.extend(check_reader(
            BUILD_RS,
            &text,
            "//",
            &[
                "\"MIMALLOC_DEFINES\"",
                "posture::resolve",
                "for define in &defines",
                "build.define(define.name(), define.value())",
            ],
        )),
    }
    Judgement { findings, defines }
}

pub(crate) fn run(_args: &[String]) -> Verdict {
    let Some(root) = repo::root() else {
        eprintln!("{NAME}: could not determine the repo root");
        return Verdict::Fail;
    };
    let Judgement { findings, defines } = judge(&root);
    if !findings.is_empty() {
        eprintln!("{NAME}: FAILED - {} finding(s)", findings.len());
        for finding in &findings {
            eprintln!("  {finding}");
        }
        return Verdict::Fail;
    }
    let list: Vec<String> = defines
        .iter()
        .map(|define| format!("{}={}", define.name(), define.value().unwrap_or("1")))
        .collect();
    println!(
        "{NAME}: ok - `{VARIABLE}` is `{}`, forced in {CONFIG}, whose `[env]` holds nothing else and which sets no `[build]` rustc key and no link override; \
         {NIX} and {BUILD_RS} read it and write no posture define. Textual over code, so it shows the wiring and not the expansion.",
        list.join(" ")
    );
    Verdict::Pass
}

/// The branches `check-mimalloc-defines` itself cannot reach: `build.rs` hands `posture::resolve` the
/// raw variable, which can be absent. The other branches are cells in `tests/mimalloc_defines.rs`,
/// through the built binary; the case of no repository root is not one.
#[cfg(test)]
mod tests {
    use super::posture::{self, PostureError};

    #[test]
    fn an_unset_list_is_refused_for_a_secure_build() {
        assert_eq!(posture::resolve(None, true), Err(PostureError::Unset));
    }

    #[test]
    fn an_unset_list_asks_nothing_of_a_build_that_is_not_secure() {
        assert_eq!(posture::resolve(None, false), Ok(Vec::new()));
    }
}
