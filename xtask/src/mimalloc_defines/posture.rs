//! The allocator's compile-time security posture: the one list of defines it is built with, and the
//! parse of `MIMALLOC_DEFINES` that holds a list to it.
//!
//! The parse rules are those of upstream `libmimalloc-sys` 3.7.3's build script for that variable
//! (split on whitespace or comma, split each item on its first `=`), plus one it does not have: an
//! item whose name is not a C identifier is refused, because it would reach the compiler as a flag.

use std::fmt;
use std::str::FromStr;

/// What `MI_SECURE=4` builds must carry, as `(name, value)`.
///
/// The whole list, and the only one accepted: any other name is refused. `config.h:133` turns
/// `MI_PADDING_CHECK_BYTES` on only at `MI_SECURE>=5` or `MI_DEBUG>=1`, so at level 4 it is set here.
pub(super) const POSTURE: [(&str, &str); 2] = [("MI_SECURE", "4"), ("MI_PADDING_CHECK_BYTES", "1")];

/// Defines no build may carry: guarded-sample mode, which was dropped because it is dormant.
pub(super) const FORBIDDEN: [&str; 2] = ["MI_GUARDED", "MI_DEFAULT_GUARDED_SAMPLE_RATE"];

/// One item of `MIMALLOC_DEFINES`: a C identifier and an optional value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Define {
    name: String,
    value: Option<String>,
}

impl Define {
    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn value(&self) -> Option<&str> {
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

/// Why a list is not the posture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PostureError {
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
fn parse(list: &str) -> Result<Vec<Define>, PostureError> {
    list.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|item| !item.is_empty())
        .map(str::parse)
        .collect()
}

/// Refuse a list that lacks or contradicts any of [`POSTURE`], or carries anything else: a name in
/// [`FORBIDDEN`], or one that is in neither list.
fn require(defines: &[Define]) -> Result<(), PostureError> {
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

/// The defines of a `MIMALLOC_DEFINES` value that is exactly the posture.
pub(super) fn resolve(list: &str) -> Result<Vec<Define>, PostureError> {
    let defines = parse(list)?;
    require(&defines)?;
    Ok(defines)
}
