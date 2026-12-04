//! The `urn:li:domain:...` and `urn:li:tag:...` values `catalogs[].domains`/`.tags` (and their
//! `exclude_*` counterparts) write - `github.com/telekom/sutura#2144`.

/// A `urn:li:domain:...` value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DomainUrn(String);

/// Why a written domain filter value cannot be a domain urn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidDomainUrn {
    /// Nothing was written, or only whitespace was.
    #[error("it is empty")]
    Empty,
    /// `DataHub` domain urns are always `urn:li:domain:...` - anything else cannot be one.
    #[error("it does not start with `urn:li:domain:`")]
    WrongNamespace,
}

impl DomainUrn {
    /// Parses a written domain filter value, trimmed.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidDomainUrn> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            return Err(InvalidDomainUrn::Empty);
        }
        if !trimmed.starts_with("urn:li:domain:") {
            return Err(InvalidDomainUrn::WrongNamespace);
        }
        Ok(Self(String::from(trimmed)))
    }

    /// The urn as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for DomainUrn {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A `urn:li:tag:...` value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TagUrn(String);

/// Why a written tag filter value cannot be a tag urn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidTagUrn {
    /// Nothing was written, or only whitespace was.
    #[error("it is empty")]
    Empty,
    /// `DataHub` tag urns are always `urn:li:tag:...` - anything else cannot be one.
    #[error("it does not start with `urn:li:tag:`")]
    WrongNamespace,
}

impl TagUrn {
    /// Parses a written tag filter value, trimmed.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidTagUrn> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            return Err(InvalidTagUrn::Empty);
        }
        if !trimmed.starts_with("urn:li:tag:") {
            return Err(InvalidTagUrn::WrongNamespace);
        }
        Ok(Self(String::from(trimmed)))
    }

    /// The urn as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for TagUrn {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}
