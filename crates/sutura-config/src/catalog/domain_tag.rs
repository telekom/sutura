//! The `urn:li:domain:...` and `urn:li:tag:...` values `catalogs[].domains`/`.tags` (and their
//! `exclude_*` counterparts) write - `github.com/telekom/sutura#2144`.

/// Characters a Lucene query (which `#2148` builds these urns into) treats as syntax: whitespace
/// would close a clause early, and `+ - && || ! ( ) { } [ ] ^ " ~ * ? : \ /` are Lucene's own
/// special characters. A legitimate `DataHub` urn never contains any of them, so refusing them
/// here is not a restriction on top of the namespace check - it is the same check applied past
/// the prefix instead of stopping at it.
fn contains_lucene_metacharacter(value: &str) -> bool {
    value.chars().any(|ch| {
        ch.is_whitespace()
            || matches!(
                ch,
                '+' | '-' | '&' | '|' | '!' | '(' | ')' | '{' | '}' | '[' | ']' | '^' | '"' | '~' | '*' | '?' | ':' | '\\' | '/'
            )
    })
}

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
    /// Whitespace or a Lucene metacharacter after the `urn:li:domain:` prefix - `#2148` builds
    /// this value into a Lucene query, so a value a plausible urn would never contain anyway
    /// (e.g. `urn:li:domain:a OR platform:x`) is refused rather than silently reinterpreted.
    #[error("it contains whitespace or a character Lucene treats as query syntax")]
    UnsafeCharacter,
}

impl DomainUrn {
    /// Parses a written domain filter value, trimmed.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidDomainUrn> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            return Err(InvalidDomainUrn::Empty);
        }
        let Some(rest) = trimmed.strip_prefix("urn:li:domain:") else {
            return Err(InvalidDomainUrn::WrongNamespace);
        };
        if contains_lucene_metacharacter(rest) {
            return Err(InvalidDomainUrn::UnsafeCharacter);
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
    /// Whitespace or a Lucene metacharacter after the `urn:li:tag:` prefix - see
    /// [`InvalidDomainUrn::UnsafeCharacter`], its exact counterpart.
    #[error("it contains whitespace or a character Lucene treats as query syntax")]
    UnsafeCharacter,
}

impl TagUrn {
    /// Parses a written tag filter value, trimmed.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidTagUrn> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            return Err(InvalidTagUrn::Empty);
        }
        let Some(rest) = trimmed.strip_prefix("urn:li:tag:") else {
            return Err(InvalidTagUrn::WrongNamespace);
        };
        if contains_lucene_metacharacter(rest) {
            return Err(InvalidTagUrn::UnsafeCharacter);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_urn_with_a_lucene_injection_after_the_prefix_is_refused() {
        for bad in [
            "urn:li:domain:a OR platform:x",
            "urn:li:domain:a\"b",
            "urn:li:domain:a*",
            "urn:li:domain:a b",
        ] {
            assert_eq!(DomainUrn::parse(bad), Err(InvalidDomainUrn::UnsafeCharacter), "{bad}");
        }
    }

    #[test]
    fn a_tag_urn_with_a_lucene_injection_after_the_prefix_is_refused() {
        for bad in [
            "urn:li:tag:a OR platform:x",
            "urn:li:tag:a\"b",
            "urn:li:tag:a*",
            "urn:li:tag:a b",
        ] {
            assert_eq!(TagUrn::parse(bad), Err(InvalidTagUrn::UnsafeCharacter), "{bad}");
        }
    }

    #[test]
    fn a_well_formed_domain_and_tag_urn_still_parses() {
        DomainUrn::parse("urn:li:domain:finance").unwrap();
        TagUrn::parse("urn:li:tag:pii").unwrap();
    }
}
