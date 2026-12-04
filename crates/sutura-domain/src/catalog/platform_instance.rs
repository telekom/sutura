//! The platform-instance token a `catalogs[].platform_instances` key is - shared by
//! `sutura-config` (settings) and the `sutura-catalog-datahub` adapter, for the same reason
//! [`super::datahub_platform`] is - `github.com/telekom/sutura#2141`/`#2146`.

/// A `DataHub` platform-instance token as `platform_instances:` keys it: the leading segment of a
/// `<instance>.<db>.<schema>.<table>` dataset path.
///
/// Refuses only shapes that cannot be one: empty, carrying a `.` (which would itself be a path
/// separator, so a key written with one could never match a real instance segment), or any
/// character outside `[A-Za-z0-9_-]`. Whether any dataset actually carries this instance is not
/// this type's question.
///
/// **Stated limit**: `[A-Za-z0-9_-]` is not verified against `DataHub`'s own instance-naming
/// rule - it is the plain, URL- and YAML-safe subset this codebase accepts. A deployment whose
/// `DataHub` instance tokens use a wider character set would have a real instance this type
/// refuses to name; nothing here has checked that against a live `DataHub`.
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
