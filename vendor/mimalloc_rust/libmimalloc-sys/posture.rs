//! The allocator's compile-time security posture, and the refusal to build without it.
//!
//! Compiled twice from this one file: `build.rs` declares it as `mod posture;`, and `xtask`'s
//! `check-mimalloc-defines` includes it by path, so the required list exists once as code and the
//! refusal is exercised by real tests. It uses `std` only, because a build script has no other
//! dependency to lean on.
//!
//! The defines themselves live in `.cargo/config.toml` (`[env] MIMALLOC_DEFINES`), read by this
//! crate's `build.rs` and by `nix/mimalloc.nix`. The parse rules below are upstream
//! `libmimalloc-sys` 3.7.3's own for that variable: split on whitespace or comma, split each item
//! on its first `=`.

use std::fmt;
use std::str::FromStr;

/// What `MI_SECURE=4` builds must carry, as `(name, value)`.
///
/// The whole list, and the only one accepted: any other name is refused. `config.h:133` turns
/// `MI_PADDING_CHECK_BYTES` on only at `MI_SECURE>=5` or `MI_DEBUG>=1`, so at level 4 it is set here.
pub(crate) const POSTURE: [(&str, &str); 2] = [("MI_SECURE", "4"), ("MI_PADDING_CHECK_BYTES", "1")];

/// Defines no build may carry: guarded-sample mode, which was dropped because it is dormant.
pub(crate) const FORBIDDEN: [&str; 2] = ["MI_GUARDED", "MI_DEFAULT_GUARDED_SAMPLE_RATE"];

/// One item of `MIMALLOC_DEFINES`: a C identifier and an optional value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Define {
    name: String,
    value: Option<String>,
}

impl Define {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn value(&self) -> Option<&str> {
        self.value.as_deref()
    }
}

impl FromStr for Define {
    type Err = PostureError;

    fn from_str(item: &str) -> Result<Self, PostureError> {
        let (name, value) = match item.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (item, None),
        };
        let mut chars = name.chars();
        let starts_well = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        if !starts_well || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(PostureError::NotAnIdentifier { item: item.to_owned() });
        }
        Ok(Self {
            name: name.to_owned(),
            value,
        })
    }
}

/// Why the defines cannot be built with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PostureError {
    /// `MIMALLOC_DEFINES` is absent, or not UTF-8, for a build that needs the posture.
    Unset,
    /// An item whose name is not a C identifier; it would reach the compiler as a flag.
    NotAnIdentifier { item: String },
    /// A define on [`FORBIDDEN`] is listed.
    Forbidden { name: &'static str },
    /// A name outside [`POSTURE`]. The list is closed: `MI_SECURE_ENV=0`, `MI_ENCODE_FREELIST=0` or
    /// `MI_PADDING=0` would each weaken the build while every required define still reads right.
    Unknown { name: String },
    /// A required define is not listed.
    Missing { name: &'static str },
    /// A required define is listed with another value, or without one. Every occurrence counts:
    /// the compiler takes the last `-D`, so a weakening after a correct entry still wins.
    Weakened {
        name: &'static str,
        want: &'static str,
        got: Option<String>,
    },
}

impl fmt::Display for PostureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unset => write!(
                f,
                "MIMALLOC_DEFINES is not set, so the allocator would be built without its security posture. \
                 It comes from `.cargo/config.toml` (`[env] MIMALLOC_DEFINES = {{ value = \"...\", force = true }}`), \
                 and cargo finds that file from the working directory: build from inside the repository, and \
                 do not override it with `--config` or an environment entry that lacks `force = true`"
            ),
            Self::NotAnIdentifier { item } => write!(f, "MIMALLOC_DEFINES item `{item}` does not start with a C identifier"),
            Self::Forbidden { name } => write!(
                f,
                "MIMALLOC_DEFINES lists `{name}`, which the allocator's build no longer carries"
            ),
            Self::Unknown { name } => write!(
                f,
                "MIMALLOC_DEFINES lists `{name}`, which is not part of the allocator's security posture. The list is exactly `{}`; any other define could weaken it",
                POSTURE.map(|(name, want)| format!("{name}={want}")).join(" ")
            ),
            Self::Missing { name } => write!(
                f,
                "MIMALLOC_DEFINES does not define `{name}`, which the allocator's security posture requires"
            ),
            Self::Weakened { name, want, got } => write!(
                f,
                "MIMALLOC_DEFINES sets `{name}` to {}, and the allocator's security posture requires `{name}={want}`",
                got.as_deref()
                    .map_or_else(|| "no value".to_owned(), |value| format!("`{value}`")),
            ),
        }
    }
}

/// Parse a `MIMALLOC_DEFINES` value.
pub(crate) fn parse(list: &str) -> Result<Vec<Define>, PostureError> {
    list.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|item| !item.is_empty())
        .map(str::parse)
        .collect()
}

/// Refuse a list that lacks or contradicts any of [`POSTURE`], or carries anything else: a name in
/// [`FORBIDDEN`], or one that is in neither list.
pub(crate) fn require(defines: &[Define]) -> Result<(), PostureError> {
    for name in FORBIDDEN {
        if defines.iter().any(|define| define.name == name) {
            return Err(PostureError::Forbidden { name });
        }
    }
    for (name, want) in POSTURE {
        let mut listed = false;
        for define in defines.iter().filter(|define| define.name == name) {
            listed = true;
            if define.value() != Some(want) {
                return Err(PostureError::Weakened {
                    name,
                    want,
                    got: define.value.clone(),
                });
            }
        }
        if !listed {
            return Err(PostureError::Missing { name });
        }
    }
    defines
        .iter()
        .find(|define| POSTURE.iter().all(|(name, _)| *name != define.name))
        .map_or(Ok(()), |define| {
            Err(PostureError::Unknown {
                name: define.name.clone(),
            })
        })
}

/// The defines a build applies, from the raw `MIMALLOC_DEFINES`. A `secure` build with the
/// variable unset, or with a weakened or widened list, is an error.
pub(crate) fn resolve(raw: Option<&str>, secure: bool) -> Result<Vec<Define>, PostureError> {
    let defines = match raw {
        Some(list) => parse(list)?,
        None if secure => return Err(PostureError::Unset),
        None => Vec::new(),
    };
    if secure {
        require(&defines)?;
    }
    Ok(defines)
}
