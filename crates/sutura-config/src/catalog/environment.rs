//! The urn `<env>` token a `catalogs[].environments`/`.exclude_environments` entry is -
//! `github.com/telekom/sutura#2138` part c.

/// A `DataHub` urn `<env>` (`FabricType`) token, e.g. `PROD`, `DEV`, `CORP`.
///
/// **Stated limit**: the character set (`[A-Z0-9_]+`) is `DataHub`'s documented `FabricType`
/// convention, not a check against every value a live instance could emit - a deployment that
/// filters on a non-conforming token would otherwise see it silently never match rather than
/// being told the written value cannot be one.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct EnvironmentToken(String);

/// Why a written `<env>` token cannot be one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidEnvironmentToken {
    /// Nothing was written, or only whitespace was.
    #[error("it is empty")]
    Empty,
    /// Anything outside ASCII uppercase letters, digits and `_` - `DataHub`'s `FabricType` set.
    #[error("it contains a character that is not an uppercase letter, digit or `_`")]
    UnsafeCharacter,
}

impl EnvironmentToken {
    /// Parses a written `<env>` token, trimmed.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidEnvironmentToken> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            return Err(InvalidEnvironmentToken::Empty);
        }
        if !trimmed
            .chars()
            .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
        {
            return Err(InvalidEnvironmentToken::UnsafeCharacter);
        }
        Ok(Self(String::from(trimmed)))
    }

    /// Wraps a written `<env>` token, trimmed, without checking its character set - `#2149`
    /// carries the type end to end but does not yet enforce it: a value `EnvironmentToken::parse`
    /// would refuse was accepted before this issue, and refusing it now would be a behaviour
    /// change this issue does not own. `#2148` replaces every caller of this with
    /// [`Self::parse`] and lifts the refusal.
    #[must_use]
    pub(crate) fn accept_unvalidated(raw: &str) -> Self {
        Self(String::from(raw.trim()))
    }

    /// The token as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Compares with the written text, so a test reads the same against `&[String]`.
impl PartialEq<String> for EnvironmentToken {
    fn eq(&self, other: &String) -> bool {
        self.0 == *other
    }
}

impl core::fmt::Display for EnvironmentToken {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}
