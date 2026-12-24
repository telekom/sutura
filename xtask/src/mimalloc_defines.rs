//! `check-mimalloc-defines`: the allocator comes from crates.io at one pinned version, its security
//! defines are one forced list in `.cargo/config.toml`, and nix copies that list instead of restating it.
//!
//! The C is compiled by the build script of the registry crate `libmimalloc-sys`. That script reads
//! `MIMALLOC_DEFINES` from its environment, and a define listed there replaces the one the crate's
//! `secure` feature sets. Cargo supplies the variable from `.cargo/config.toml`'s `[env]` for a build
//! run inside the repository, and `nix/mimalloc.nix` copies the same entry into the environment of the
//! crane derivations. This gate holds five parts of that arrangement. It reads `.cargo/config.toml`,
//! `nix/mimalloc.nix`, the root `Cargo.toml` and `Cargo.lock`:
//!
//! 1. the entry is a forced table whose value is a valid list that is exactly [`posture::POSTURE`]:
//!    every define at that value, and no other name. The entry and `POSTURE` are two copies by design,
//!    and this check holds them equal;
//! 2. `nix/mimalloc.nix` reads `.cargo/config.toml` and writes no posture or forbidden define itself;
//! 3. the root `Cargo.toml` declares `mimalloc` with an exact `=MAJOR.MINOR.PATCH` requirement, no
//!    `path`, `git`, `registry` or `package` key, and `features = ["secure"]` and nothing else
//!    (`opt_arch`, `pac`, `mte`, `override`, `debug`, `debug_in_debug`, `local_dynamic_tls`,
//!    `no_thp` and the other features each change the C build);
//! 4. `Cargo.lock` holds one `mimalloc` and one `libmimalloc-sys`, each at that version, from the
//!    crates.io index, with a checksum. A path, a git source or a `[patch]` entry leaves a package
//!    without that source, so this is what refuses them. Only `mimalloc` may depend on
//!    `libmimalloc-sys` and only `sutura-cli` on `mimalloc`, which keeps another crate in the graph from
//!    enabling features of either (the root manifest's `features` check does not see those);
//! 5. no extensionless `.cargo/config` sits beside `.cargo/config.toml` (cargo would prefer that
//!    file), `.cargo/config.toml`'s `[env]` holds only `MIMALLOC_DEFINES` (any other variable could reach the C compiler,
//!    and the names that do are an open set, so this is an allowlist), `[build]` sets none of
//!    [`BUILD_KEYS`], and the file has no `[source]` table (a replaced source serves other crate
//!    bytes than crates.io's), no `[patch]` table (it substitutes the crate) and no
//!    `[target.*.mimalloc]` override (a `links` override makes cargo skip the crate's build script). The
//!    file's top-level keys are an allowlist: `target`, `env`, `build`, `source` and `patch` are
//!    read, and any other (`paths`, which overrides dependencies with local directories, `net`,
//!    `alias`) is refused.
//!
//! LIMITS. `.cargo/config.toml`, `Cargo.toml`, `VENDOR.md` and the skill point here and restate some.
//!
//! - A registry build script is not gated. `libmimalloc-sys`'s reads `MIMALLOC_DEFINES`, and also
//!   `MIMALLOC_SRC_DIR` (another C tree), `MIMALLOC_ENV_PREFIX` and `MIMALLOC_ATOMIC_LIB` from the
//!   environment of whoever runs cargo, and the `cc` crate reads the compiler and flag variables
//!   (`CC*`, `CFLAGS*`, their `HOST_` and `TARGET_` variants) and, on nix, the cc-wrapper reads
//!   `NIX_CFLAGS_COMPILE*`. `force = true` makes cargo's own `[env]` entry win over the process
//!   environment; the gate does not read another cargo config or `--config`, and no check here reads a
//!   built allocator back at run time outside the cross-link job. A first-party `build.rs` could read
//!   the same variable and refuse a weak list; none was built.
//! - Other ways to change what is built need no environment variable and are not read: a
//!   `[target.<triple>] linker` or `rustflags` entry (the linker is a program that runs), and the
//!   same keys in any other cargo config.
//! - The C inside the crate is not compared with the upstream tag. The crates.io checksum in
//!   `Cargo.lock`, which cargo verifies when it downloads the crate, shows that the download is the
//!   published crate; it does not show that the published crate is the tag. This gate checks that a
//!   checksum is present, not that it is the published one. The crate's own `Cargo.toml` is not
//!   read, and neither is a `mimalloc` entry in a member manifest or a `[target.*.dependencies]`
//!   table, which can add features to the workspace entry; the lock-edge check does not close that, since
//!   `sutura-cli` is the allowed dependent. Two more ways to turn on features are not closed
//!   either: a `[features]` entry such as `x = ["mimalloc/override"]` in `sutura-cli`'s manifest, and
//!   `--features mimalloc/<feature>` on the command line. A direct `libmimalloc-sys` dependency of any crate other
//!   than `mimalloc` is refused through the lock. `mimalloc` requires `libmimalloc-sys` at its own exact
//!   version, so cargo holds the second crate to the pin as well; the gate checks the lock entry of
//!   both.
//! - In `.cargo/config.toml` only `[env]`, the [`BUILD_KEYS`] of `[build]`, `[source]`, `[patch]`,
//!   `[target.*.mimalloc]` and the names of the top-level keys are read. Other `[build]` keys
//!   (`build.rustflags` among them), other `[target.*]` keys (linker, rustflags), the shell, other cargo
//!   configs and `--config` are not.
//! - The check on 2 is textual, over code with whole-line `#` comments stripped, so a define spelled in
//!   a way no posture name appears in (string concatenation) is not seen, a multi-line `''` string
//!   is read as code, and a define that is neither required nor guarded is not refused. That
//!   `flake.nix` and `nix/shipped.nix` pass what `nix/mimalloc.nix` returns to the derivations, and the
//!   per-target `CFLAGS_<triple>` values themselves, are not read. The nix path is shown only by
//!   `nix/assert-allocator-posture.sh` in the cross-link job: it reads a linked binary for
//!   `x86_64-unknown-linux-musl`, the `aarch64-unknown-linux-gnu` leg prints NOT RUN, and no pull
//!   request builds `aarch64-unknown-linux-musl`. Its three lines do not show `MI_PADDING_CHECK_BYTES`.
//! - It does not stop one change from editing the list, [`posture::POSTURE`] and this gate together;
//!   that is a review decision.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use crate::Verdict;
use crate::repo;

mod posture;
#[cfg(test)]
mod tests;

const NAME: &str = "xtask check-mimalloc-defines";
const CONFIG: &str = ".cargo/config.toml";
const SHADOW_CONFIG: &str = ".cargo/config";
const NIX: &str = "nix/mimalloc.nix";
const MANIFEST: &str = "Cargo.toml";
const LOCK: &str = "Cargo.lock";
const VARIABLE: &str = "MIMALLOC_DEFINES";
/// The dependency the root manifest pins.
const PINNED: &str = "mimalloc";
/// The packages whose C is compiled, both held to the pin.
const LOCKED: [&str; 2] = [PINNED, "libmimalloc-sys"];
/// Each locked crate and the one package that may depend on it. A second dependent could enable features
/// of the crate that the root manifest's `features` check does not see.
const DEPENDENTS: [(&str, &str); 2] = [("libmimalloc-sys", PINNED), (PINNED, "sutura-cli")];
/// The top-level tables of `.cargo/config.toml` that are read: `target` and `env` are allowed as they
/// are checked below, `build` for its [`BUILD_KEYS`], and `source` and `patch` are refused whole.
const CONFIG_TABLES: [&str; 5] = ["target", "env", "build", "source", "patch"];
/// How `Cargo.lock` spells the crates.io index.
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";
/// The features of the `mimalloc` entry: the one the posture is argued for in `crates/sutura-cli/src/main.rs`.
const FEATURES: [&str; 1] = ["secure"];
/// Keys of a dependency table that point the name somewhere other than crates.io's crate of that name.
const REDIRECTS: [&str; 4] = ["path", "git", "registry", "package"];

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

/// A requirement that names one release: `=MAJOR.MINOR.PATCH`, numbers only.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ExactVersion(String);

impl ExactVersion {
    fn as_str(&self) -> &str {
        &self.0
    }
}

/// A requirement that is not [`ExactVersion`]'s shape: a range, a caret default, a prefix or a
/// pre-release.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NotExact {
    requirement: String,
}

impl FromStr for ExactVersion {
    type Err = NotExact;

    fn from_str(requirement: &str) -> Result<Self, NotExact> {
        let version = requirement.strip_prefix('=').map(str::trim_start);
        let numbers = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        match version {
            Some(version) if version.split('.').count() == 3 && version.split('.').all(numbers) => Ok(Self(version.to_owned())),
            _ => Err(NotExact {
                requirement: requirement.to_owned(),
            }),
        }
    }
}

/// Why the root `Cargo.toml` does not pin the allocator.
#[derive(Debug, PartialEq, Eq)]
enum ManifestFault {
    NotToml(String),
    NoEntry,
    /// The entry is a table with a key that points elsewhere than crates.io's crate of that name.
    Redirected {
        key: &'static str,
    },
    /// No `version`, or one that is not [`ExactVersion`]'s shape.
    NotPinned(Option<NotExact>),
    /// `features` is not exactly [`FEATURES`]; the entry lists these (none for a bare version string).
    Features(Vec<String>),
}

impl fmt::Display for ManifestFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotToml(reason) => write!(f, "is not valid TOML: {reason}"),
            Self::NoEntry => write!(f, "has no `[workspace.dependencies] {PINNED}` entry"),
            Self::Redirected { key } => write!(
                f,
                "`{PINNED}` sets `{key}`, so it is not crates.io's `{PINNED}`; the C would not be the published crate's"
            ),
            Self::NotPinned(None) => write!(f, "`{PINNED}` has no `version`, so nothing pins the C"),
            Self::NotPinned(Some(NotExact { requirement })) => write!(
                f,
                "`{PINNED}` requires `{requirement}`, which is not `=MAJOR.MINOR.PATCH`: a looser requirement lets a lock update move the C"
            ),
            Self::Features(found) => write!(
                f,
                "`{PINNED}` enables features {found:?}, not exactly {FEATURES:?}: other features change the C build"
            ),
        }
    }
}

/// Why `Cargo.lock` does not hold one of [`LOCKED`] as the pin says.
#[derive(Debug, PartialEq, Eq)]
enum LockFault {
    NotToml(String),
    Absent,
    Repeated,
    /// No `source`, or one that is not the crates.io index: a path, a git remote or a `[patch]`.
    NotRegistry(Option<String>),
    NoChecksum,
    Moved {
        locked: String,
    },
}

impl fmt::Display for LockFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotToml(reason) => write!(f, "is not valid TOML: {reason}"),
            Self::Absent => write!(f, "is not locked"),
            Self::Repeated => write!(f, "is locked at more than one version"),
            Self::NotRegistry(None) => write!(
                f,
                "has no `source`, so it is a path or a patched crate and not the published one"
            ),
            Self::NotRegistry(Some(source)) => write!(f, "comes from `{source}`, not from `{CRATES_IO}`"),
            Self::NoChecksum => write!(f, "has no `checksum`, so cargo has nothing to verify the download against"),
            Self::Moved { locked } => write!(f, "is locked at `{locked}`, not at the version `{PINNED}` is pinned to"),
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
    Manifest(ManifestFault),
    Lock {
        package: &'static str,
        fault: LockFault,
    },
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
    /// A `[target.<triple>.mimalloc]` table: cargo would skip the build script of the `links` crate.
    LinkOverride {
        triple: String,
    },
    /// A `[source.<name>]` table: it can replace crates.io with another source of crate bytes.
    Source {
        name: String,
    },
    /// A `[patch.<registry>]` table: it can substitute the crate with another.
    Patch {
        registry: String,
    },
    /// A top-level key of `.cargo/config.toml` that is not read here, such as `paths`, which overrides
    /// dependencies with local directories.
    ConfigKey {
        key: String,
    },
    /// A package other than the one allowed depends on a locked crate.
    LockEdge {
        package: String,
        dependency: &'static str,
    },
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
            Self::Manifest(fault) => write!(f, "{MANIFEST}: {fault}"),
            Self::Lock { package, fault } => match fault {
                LockFault::NotToml(_) => write!(f, "{LOCK}: {fault}"),
                _ => write!(f, "{LOCK}: `{package}` {fault}"),
            },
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
                "{CONFIG}: `[target.{triple}.mimalloc]` overrides the `links = \"mimalloc\"` build, so cargo would skip the crate's build script"
            ),
            Self::Source { name } => write!(
                f,
                "{CONFIG}: `[source.{name}]` is not allowed: a replaced source serves other crate bytes than crates.io's, and the lock checksum is then of those"
            ),
            Self::Patch { registry } => write!(
                f,
                "{CONFIG}: `[patch.{registry}]` is not allowed: it substitutes a crate the lock names"
            ),
            Self::ConfigKey { key } => write!(
                f,
                "{CONFIG}: top-level key `{key}` is not allowed: this gate reads only `target`, `env`, `build`, `source` and `patch`, and `paths` overrides dependencies with local directories"
            ),
            Self::LockEdge { package, dependency } => write!(
                f,
                "{LOCK}: `{package}` depends on `{dependency}`, which only `{}` may: another dependent can enable features the root `{MANIFEST}` check does not see",
                DEPENDENTS
                    .iter()
                    .find(|(locked, _)| locked == dependency)
                    .map_or("", |(_, allowed)| allowed)
            ),
            Self::HandWritten { file, name } => write!(
                f,
                "{file}: writes `{name}` in code. The list is `{CONFIG}`'s `{VARIABLE}`; a second copy is how the two build paths drift"
            ),
            Self::NotWired { file, needs } => {
                write!(f, "{file}: does not use `{needs}`, so it does not read the one list")
            }
        }
    }
}

/// `text` without the lines that start, once trimmed, with `marker`. A marker inside a string is
/// code, so `sep = "#"; flags = [ "-DMI_SECURE=0" ];` is still read.
fn code_of(text: &str, marker: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with(marker))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What `.cargo/config.toml` holds beside the list: other `[env]` keys, `[build]` keys that replace or wrap rustc, the
/// `mimalloc` link overrides under `[target]`, and any `[source]` or `[patch]` table.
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
    let tables_of = |name: &str| {
        table
            .get(name)
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(toml::Table::keys)
            .cloned()
            .collect::<Vec<_>>()
    };
    let sources = tables_of("source").into_iter().map(|name| Finding::Source { name });
    let patches = tables_of("patch").into_iter().map(|registry| Finding::Patch { registry });
    let unread = table
        .keys()
        .filter(|key| !CONFIG_TABLES.contains(&key.as_str()))
        .map(|key| Finding::ConfigKey { key: key.clone() });
    keys.chain(build_keys)
        .chain(unread)
        .chain(overrides)
        .chain(sources)
        .chain(patches)
        .collect()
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
    posture::resolve(value).map_err(ConfigFault::Posture)
}

/// What the root manifest says about `mimalloc`: the pin when it is one, and every fault.
struct Manifest {
    pin: Option<ExactVersion>,
    faults: Vec<ManifestFault>,
}

fn manifest_of(table: &toml::Table) -> Manifest {
    let entry = table
        .get("workspace")
        .and_then(toml::Value::as_table)
        .and_then(|workspace| workspace.get("dependencies"))
        .and_then(toml::Value::as_table)
        .and_then(|dependencies| dependencies.get(PINNED));
    let Some(entry) = entry else {
        return Manifest {
            pin: None,
            faults: vec![ManifestFault::NoEntry],
        };
    };
    let mut faults = Vec::new();
    let (requirement, features) = match entry {
        toml::Value::String(requirement) => (Some(requirement.as_str()), Vec::new()),
        toml::Value::Table(entry) => {
            faults.extend(
                REDIRECTS
                    .into_iter()
                    .filter(|key| entry.contains_key(*key))
                    .map(|key| ManifestFault::Redirected { key }),
            );
            let features = entry
                .get("features")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .map(|feature| feature.as_str().unwrap_or_default().to_owned())
                .collect();
            (entry.get("version").and_then(toml::Value::as_str), features)
        }
        _ => (None, Vec::new()),
    };
    if features != FEATURES {
        faults.push(ManifestFault::Features(features));
    }
    let pin = match requirement.map(str::parse::<ExactVersion>) {
        Some(Ok(pin)) => Some(pin),
        Some(Err(error)) => {
            faults.push(ManifestFault::NotPinned(Some(error)));
            None
        }
        None => {
            faults.push(ManifestFault::NotPinned(None));
            None
        }
    };
    Manifest { pin, faults }
}

/// Whether the lock entry of one package is the published crate, at the pin when there is one.
fn lock_entry(packages: &[&toml::Table], name: &str, pin: Option<&ExactVersion>) -> Result<(), LockFault> {
    let mut entries = packages
        .iter()
        .filter(|package| package.get("name").and_then(toml::Value::as_str) == Some(name));
    let entry = entries.next().ok_or(LockFault::Absent)?;
    if entries.next().is_some() {
        return Err(LockFault::Repeated);
    }
    let text = |key: &str| entry.get(key).and_then(toml::Value::as_str);
    if text("source") != Some(CRATES_IO) {
        return Err(LockFault::NotRegistry(text("source").map(str::to_owned)));
    }
    if text("checksum").is_none() {
        return Err(LockFault::NoChecksum);
    }
    let locked = text("version").unwrap_or_default();
    match pin {
        Some(pin) if pin.as_str() != locked => Err(LockFault::Moved {
            locked: locked.to_owned(),
        }),
        _ => Ok(()),
    }
}

/// Findings for the packages of [`LOCKED`] in the lock text.
fn lock_findings(text: &str, pin: Option<&ExactVersion>) -> Vec<Finding> {
    let table: toml::Table = match text.parse() {
        Ok(table) => table,
        Err(error) => {
            return vec![Finding::Lock {
                package: PINNED,
                fault: LockFault::NotToml(error.message().to_owned()),
            }];
        }
    };
    let packages: Vec<&toml::Table> = table
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
        .collect();
    let entries = LOCKED.into_iter().filter_map(|package| {
        lock_entry(&packages, package, pin)
            .err()
            .map(|fault| Finding::Lock { package, fault })
    });
    entries.chain(lock_edges(&packages)).collect()
}

/// Findings for a package that depends on a locked crate and is not the one allowed to. A lock
/// dependency reads `name`, `name version` or `name version (source)`.
fn lock_edges(packages: &[&toml::Table]) -> Vec<Finding> {
    packages
        .iter()
        .flat_map(|package| {
            let name = package.get("name").and_then(toml::Value::as_str).unwrap_or_default();
            let dependencies = package
                .get("dependencies")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
                .filter_map(|dependency| dependency.split_whitespace().next());
            DEPENDENTS
                .into_iter()
                .filter(move |(locked, allowed)| *allowed != name && dependencies.clone().any(|d| d == *locked))
                .map(move |(locked, _)| Finding::LockEdge {
                    package: name.to_owned(),
                    dependency: locked,
                })
        })
        .collect()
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

/// What [`judge`] found: the refusals, and what the files that passed carry.
struct Judgement {
    findings: Vec<Finding>,
    defines: Vec<posture::Define>,
    pin: Option<ExactVersion>,
}

fn judge(root: &Path) -> Judgement {
    let mut findings = Vec::new();
    let mut defines = Vec::new();
    let mut pin = None;
    if root.join(SHADOW_CONFIG).exists() {
        findings.push(Finding::ShadowConfig);
    }
    match read(root, CONFIG) {
        Err(finding) => findings.push(finding),
        Ok(text) => match text.parse::<toml::Table>() {
            Err(error) => findings.push(Finding::Config(ConfigFault::NotToml(error.message().to_owned()))),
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
        Ok(text) => findings.extend(check_reader(NIX, &text, "#", &[CONFIG, VARIABLE])),
    }
    match read(root, MANIFEST) {
        Err(finding) => findings.push(finding),
        Ok(text) => match text.parse::<toml::Table>() {
            Err(error) => findings.push(Finding::Manifest(ManifestFault::NotToml(error.message().to_owned()))),
            Ok(table) => {
                let manifest = manifest_of(&table);
                pin = manifest.pin;
                findings.extend(manifest.faults.into_iter().map(Finding::Manifest));
            }
        },
    }
    match read(root, LOCK) {
        Err(finding) => findings.push(finding),
        Ok(text) => findings.extend(lock_findings(&text, pin.as_ref())),
    }
    Judgement { findings, defines, pin }
}

pub(crate) fn run(_args: &[String]) -> Verdict {
    let Some(root) = repo::root() else {
        eprintln!("{NAME}: could not determine the repo root");
        return Verdict::Fail;
    };
    let Judgement { findings, defines, pin } = judge(&root);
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
        "{NAME}: ok - `{VARIABLE}` is `{}`, forced in {CONFIG}, whose `[env]` holds nothing else and which sets no `[build]` rustc key, no link override, no `[source]` and no `[patch]`; \
         {NIX} reads it and writes no posture define; {MANIFEST} pins `{PINNED}` to `={}` with the one feature and {LOCK} holds both packages at that version from crates.io with a checksum. \
         Textual over code, so it shows the wiring and not the expansion, and not what the crate's build script is given outside cargo's config.",
        list.join(" "),
        pin.as_ref().map_or("", ExactVersion::as_str)
    );
    Verdict::Pass
}
