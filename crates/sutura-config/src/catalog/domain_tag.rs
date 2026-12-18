//! The `urn:li:domain:...` and `urn:li:tag:...` values `catalogs[].domains`/`.tags` (and their
//! `exclude_*` counterparts) write - `github.com/telekom/sutura#2144`.

/// Invisible or direction-changing code points that are neither whitespace nor control characters,
/// so `char::is_whitespace` and `char::is_control` pass them: a urn written with one reads as the
/// visible urn beside it and is a different value. The ranges are those `sutura-domain` refuses in a
/// column name; they are not the whole Unicode `Cf` category.
const INVISIBLE: &[(char, char)] = &[
    ('\u{00AD}', '\u{00AD}'),
    ('\u{061C}', '\u{061C}'),
    ('\u{180E}', '\u{180E}'),
    ('\u{200B}', '\u{200F}'),
    ('\u{2028}', '\u{202E}'),
    ('\u{2060}', '\u{206F}'),
    ('\u{FEFF}', '\u{FEFF}'),
    ('\u{FFF9}', '\u{FFFB}'),
    ('\u{E0000}', '\u{E007F}'),
];

/// Characters that cannot plausibly appear in a written `DataHub` urn segment at all: whitespace
/// (which would close a Lucene clause early once `#2148` builds this value into a query), ASCII
/// control characters and the invisible code points in [`INVISIBLE`]. `DataHub` urns routinely
/// contain `-` (UUIDs), `:` (the urn's own separator) and other punctuation that IS legal here -
/// escaping those for the Lucene query is `#2148`'s `escape_lucene`'s job, not a reason to refuse
/// them at parse time.
fn contains_unsafe_character(value: &str) -> bool {
    value
        .chars()
        .any(|ch| ch.is_whitespace() || ch.is_control() || INVISIBLE.iter().any(|&(first, last)| (first..=last).contains(&ch)))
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
    /// The prefix alone: it names no domain, and `#2148` would build a clause that matches nothing.
    #[error("it names no domain after `urn:li:domain:`")]
    NoIdentifier,
    /// Whitespace, a control character or an invisible character after the `urn:li:domain:` prefix - `#2148` builds this
    /// value into a Lucene query, so a value a plausible urn would never contain anyway (e.g.
    /// `urn:li:domain:a OR platform:x`) is refused rather than silently reinterpreted.
    #[error("it contains whitespace, a control character or an invisible character")]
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
        if rest.is_empty() {
            return Err(InvalidDomainUrn::NoIdentifier);
        }
        if contains_unsafe_character(rest) {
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
    /// The prefix alone: it names no tag, and `#2148` would build a clause that matches nothing.
    #[error("it names no tag after `urn:li:tag:`")]
    NoIdentifier,
    /// Whitespace, a control character or an invisible character after the `urn:li:tag:` prefix - see
    /// [`InvalidDomainUrn::UnsafeCharacter`], its exact counterpart.
    #[error("it contains whitespace, a control character or an invisible character")]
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
        if rest.is_empty() {
            return Err(InvalidTagUrn::NoIdentifier);
        }
        if contains_unsafe_character(rest) {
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
    fn a_domain_urn_with_whitespace_or_a_control_character_after_the_prefix_is_refused() {
        for bad in ["urn:li:domain:a OR platform:x", "urn:li:domain:a\tb", "urn:li:domain:a\nb"] {
            assert_eq!(DomainUrn::parse(bad), Err(InvalidDomainUrn::UnsafeCharacter), "{bad}");
        }
    }

    #[test]
    fn a_tag_urn_with_whitespace_or_a_control_character_after_the_prefix_is_refused() {
        for bad in ["urn:li:tag:a OR platform:x", "urn:li:tag:a\tb", "urn:li:tag:a\nb"] {
            assert_eq!(TagUrn::parse(bad), Err(InvalidTagUrn::UnsafeCharacter), "{bad}");
        }
    }

    #[test]
    fn a_uuid_domain_urn_and_a_hyphenated_tag_are_accepted() {
        DomainUrn::parse("urn:li:domain:3e4b6f2a-1c9d-4a3e-8f3b-2d7c6a5e9b10").unwrap();
        TagUrn::parse("urn:li:tag:pii-sensitive").unwrap();
    }

    #[test]
    fn a_well_formed_domain_and_tag_urn_still_parses() {
        DomainUrn::parse("urn:li:domain:finance").unwrap();
        TagUrn::parse("urn:li:tag:pii").unwrap();
    }
}
