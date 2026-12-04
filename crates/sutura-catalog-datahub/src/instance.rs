//! The platform-instance token `platform_instances:` maps, mirrored from
//! `sutura_config::catalog::platform_instance` - `github.com/telekom/sutura#2141`.
//!
//! **Why this is not that type**: `sutura-config` is a settings crate outward of every adapter
//! (`cargo xtask check-boundaries`'s "no `sutura-config` in an adapter" rule), so this crate
//! cannot name it. `sutura-cli`, the composition root that depends on both, is the only place a
//! `sutura_config::catalog::PlatformInstanceKey` turns into this type, and it does so with
//! [`PlatformInstanceKey::parse`] over the same already-validated string.

/// A `DataHub` platform-instance token as `platform_instances:` keys it: the leading segment of a
/// `<instance>.<db>.<schema>.<table>` dataset path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlatformInstanceKey(String);

/// Why a written `platform_instances:` key cannot be a platform-instance token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidPlatformInstanceKey {
    /// Nothing was written, or only whitespace was.
    #[error("it is empty")]
    Empty,
    /// A `.` would itself separate path segments.
    #[error("it contains `.`, which separates table-path segments and cannot be part of an instance token")]
    Dot,
    /// Anything outside ASCII letters, digits, `-` and `_`.
    #[error("it contains a character that is not a letter, digit, `-` or `_`")]
    UnsafeCharacter,
}

impl PlatformInstanceKey {
    /// Parses a written instance token, trimmed. Mirrors
    /// `sutura_config::catalog::PlatformInstanceKey::parse` exactly, so a key `sutura-config`
    /// already accepted always parses here too.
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
