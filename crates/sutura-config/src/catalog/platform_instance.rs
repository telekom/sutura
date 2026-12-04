//! The platform-instance token a `catalogs[].platform_instances` key is -
//! `github.com/telekom/sutura#2141`.

/// A `DataHub` platform-instance token as `platform_instances:` keys it: the leading segment of a
/// `<instance>.<db>.<schema>.<table>` dataset path.
///
/// Refuses only shapes that cannot be one: empty, carrying a `.` (which would itself be a path
/// separator, so a key written with one could never match a real instance segment), or any
/// character outside the plain, URL- and YAML-safe set a `DataHub` instance name actually uses.
/// Whether any dataset actually carries this instance is not this type's question.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlatformInstanceKey(String);

/// Why a written `platform_instances:` key cannot be a platform-instance token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidPlatformInstanceKey {
    /// Nothing was written, or only whitespace was.
    #[error("it is empty")]
    Empty,
    /// A `.` would itself separate path segments, so a key written with one can never match the
    /// leading segment of a table path.
    #[error("it contains `.`, which separates table-path segments and cannot be part of an instance token")]
    Dot,
    /// Anything outside ASCII letters, digits, `-` and `_` - the set `DataHub` instance names use.
    #[error("it contains a character that is not a letter, digit, `-` or `_`")]
    UnsafeCharacter,
}

impl PlatformInstanceKey {
    /// Parses a written instance token, trimmed.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidPlatformInstanceKey> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            return Err(InvalidPlatformInstanceKey::Empty);
        }
        if trimmed.contains('.') {
            return Err(InvalidPlatformInstanceKey::Dot);
        }
        if !trimmed.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
            return Err(InvalidPlatformInstanceKey::UnsafeCharacter);
        }
        Ok(Self(String::from(trimmed)))
    }

    /// The token as `DataHub` spells it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for PlatformInstanceKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}
