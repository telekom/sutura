//! `check-mimalloc-defines`: the allocator's security defines are written in one place, and nothing
//! can build the allocator without them.
//!
//! The C is compiled by two paths - the vendored `libmimalloc-sys/build.rs` (bare cargo, and the
//! nix clippy and nextest checks) and `nix/mimalloc.nix` (the cached archive the shipped binaries
//! link). Each used to carry its own list, and `VENDOR.md` recorded the hazard: `MI_PADDING_CHECK_BYTES`
//! was on one side only until it was found by hand. Now `.cargo/config.toml`'s `[env] MIMALLOC_DEFINES`
//! is the list, both paths read it, and this gate holds the three parts of that arrangement:
//!
//! 1. the entry is a forced table whose value is a valid list containing every define in
//!    [`posture::POSTURE`] at exactly that value and none in [`posture::FORBIDDEN`];
//! 2. `nix/mimalloc.nix` reads `.cargo/config.toml` and writes no posture or forbidden define itself;
//! 3. `build.rs` reads `MIMALLOC_DEFINES` through [`posture`] and writes no posture or forbidden
//!    define itself.
//!
//! [`posture`] is `vendor/mimalloc_rust/libmimalloc-sys/posture.rs`, included by path: the file
//! `build.rs` compiles is the file the tests here run, so the build refusal is tested, not described.
//!
//! LIMITS. The check on 2 and 3 is textual, over code with comments stripped, so a define spelled in
//! a way no posture name appears in is not seen. It shows that the files point at the one list, not
//! that the nix expression expands it: `nix/mimalloc.nix` asserts that itself on every build, and
//! `nix/assert-allocator-posture.sh` reads the linked binary. It does not stop one change from
//! editing the list, [`posture::POSTURE`] and this gate together; that is a review decision.

use std::fmt;
use std::path::Path;

use crate::Verdict;
use crate::repo;

#[path = "../../vendor/mimalloc_rust/libmimalloc-sys/posture.rs"]
mod posture;

const NAME: &str = "xtask check-mimalloc-defines";
const CONFIG: &str = ".cargo/config.toml";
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
    /// A posture or forbidden define written in code, where it can drift from the list.
    HandWritten {
        file: &'static str,
        name: &'static str,
    },
    /// The file does not point at the one list.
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
            Self::HandWritten { file, name } => write!(
                f,
                "{file}: writes `{name}` in code. The list is `{CONFIG}`'s `{VARIABLE}`; a second copy is how the two build paths drift"
            ),
            Self::NotWired { file, needs } => write!(f, "{file}: does not use `{needs}`, so it does not read the one list"),
        }
    }
}

/// `text` without its `marker`-to-end-of-line comments.
fn code_of(text: &str, marker: &str) -> String {
    text.lines()
        .map(|line| line.split_once(marker).map_or(line, |(code, _)| code))
        .collect::<Vec<_>>()
        .join("\n")
}

fn config_list(text: &str) -> Result<Vec<posture::Define>, ConfigFault> {
    let table: toml::Table = text
        .parse()
        .map_err(|error: toml::de::Error| ConfigFault::NotToml(error.message().to_owned()))?;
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
    match read(root, CONFIG) {
        Err(finding) => findings.push(finding),
        Ok(text) => match config_list(&text) {
            Ok(list) => defines = list,
            Err(fault) => findings.push(Finding::Config(fault)),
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
            &["\"MIMALLOC_DEFINES\"", "posture::resolve"],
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
        "{NAME}: ok - `{VARIABLE}` is `{}`, forced in {CONFIG}; {NIX} and {BUILD_RS} read it and write no posture define. \
         Textual over code, so it shows the wiring and not the expansion.",
        list.join(" ")
    );
    Verdict::Pass
}

/// The branches `check-mimalloc-defines` itself cannot reach: `build.rs` hands `posture::resolve` the
/// raw variable, which can be absent. Every other branch is a cell in `tests/mimalloc_defines.rs`,
/// through the built binary.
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
