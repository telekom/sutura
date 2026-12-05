//! A root-relative path inside an object-store-backed files source.
//!
//! # Why this is not a seventh use of [`TableName`](crate::model::TableName), and not a
//! `QualifiedTable`.
//!
//! [`super::qualified`]'s module doc explains why `TableName` must never admit a `.`: the
//! golden-corpus quote-stripping invariant behind `AGENTS.md`'s *no identifier reaches the
//! statement unquoted* is sound only because no name can contain `"`, `'`, `` ` `` or a
//! structurally meaningful `.`. An object key is a `/`-and-`.`-bearing path by nature (a file
//! extension, a nested prefix) - admitting that into `TableName` would be exactly the relaxation
//! that doc forbids, and a boundary guard at the handful of `sutura-sql::generate` call sites could
//! not restore the invariant globally, because `TableName` is shared via `identifier_newtype!`
//! across every adapter, not reconstructed per call site.
//!
//! `ObjectKey` is deliberately a sibling of [`super::qualified::ProjectName`] in spirit
//! (hand-written, its own parser) rather than a `QualifiedTable` or an `identifier_newtype!`
//! instance: it never reaches `sutura-sql::generate`, and nothing here reuses
//! [`crate::model::parse_identifier`] or [`super::qualified::QualifiedTable::parse`].
//!
//! # What it refuses
//!
//! - A leading `/` (not root-relative).
//! - A `..` segment (would escape the files source's root - checked here as well as, in
//!   defense in depth, where the key is joined onto a real directory).
//! - An empty segment (`a//b`, a leading or trailing `/`).
//! - A control character in any segment.
//! - A backslash or drive prefix, which a local filesystem may interpret as path syntax.
//!
//! What it does NOT refuse: a `.` anywhere, including multiple dots per segment (a file
//! extension), because admitting exactly that is the reason this type exists.

use core::fmt;

/// Why a candidate object key was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidObjectKey {
    /// The key was empty.
    #[error("an object key must name at least one segment")]
    Empty,
    /// The key started with `/`, which would make it absolute rather than root-relative.
    #[error("object key `{value}` must be root-relative, not start with `/`")]
    Absolute { value: String },
    /// A segment was empty - a leading, trailing or doubled `/`.
    #[error("object key `{value}` has an empty segment")]
    EmptySegment { value: String },
    /// A segment was exactly `..`, which would escape the files source's root.
    #[error("object key `{value}` contains a `..` segment")]
    ParentSegment { value: String },
    /// A segment held a control character.
    #[error("object key `{value}` contains a control character")]
    ControlCharacter { value: String },
    /// The key contains a backslash or Windows drive prefix.
    #[error("object key `{value}` contains filesystem path syntax")]
    FilesystemSyntax { value: String },
}

/// A root-relative path inside an object-store-backed files source - see the module doc for why
/// this is not `TableName`/`QualifiedTable`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectKey(String);

impl ObjectKey {
    /// Parses an object key, rejecting anything that could escape a files source's root or carry
    /// an unreadable byte.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidObjectKey> {
        let raw = raw.as_ref();
        if raw.is_empty() {
            return Err(InvalidObjectKey::Empty);
        }
        if raw.starts_with('/') {
            return Err(InvalidObjectKey::Absolute { value: raw.to_owned() });
        }
        let drive_prefix = raw.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && raw.as_bytes().get(1) == Some(&b':');
        if raw.contains('\\') || drive_prefix {
            return Err(InvalidObjectKey::FilesystemSyntax { value: raw.to_owned() });
        }
        for segment in raw.split('/') {
            if segment.is_empty() {
                return Err(InvalidObjectKey::EmptySegment { value: raw.to_owned() });
            }
            if segment == ".." {
                return Err(InvalidObjectKey::ParentSegment { value: raw.to_owned() });
            }
            if segment.chars().any(char::is_control) {
                return Err(InvalidObjectKey::ControlCharacter { value: raw.to_owned() });
            }
        }
        Ok(Self(raw.to_owned()))
    }

    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The key's `/`-separated segments, in order - what a caller joins onto a files source's
    /// root directory one path component at a time, rather than onto the raw string.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

impl TryFrom<String> for ObjectKey {
    type Error = InvalidObjectKey;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(raw)
    }
}

impl fmt::Display for ObjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Hand-written, same reason as `QualifiedTable`'s own: a derived `Serialize` beside
/// `#[serde(try_from = "String")]` would write a struct whose field is private, and the definition
/// digest is taken over the serialized form - so it must be the text, not the layout.
impl serde::Serialize for ObjectKey {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for ObjectKey {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = <String as serde::Deserialize<'de>>::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_path_with_dots_and_slashes() {
        let key = ObjectKey::parse("foo/tests/bar.avro").expect("valid object key");
        assert_eq!(key.as_str(), "foo/tests/bar.avro");
        assert_eq!(key.segments().collect::<Vec<_>>(), ["foo", "tests", "bar.avro"]);
    }

    #[test]
    fn an_object_key_round_trips_across_the_serialization_corpus() {
        let all = crate::serialized_form_tests::candidates();
        let checked = crate::serialized_form_tests::survives("ObjectKey", |raw| ObjectKey::parse(raw).ok(), &all);
        assert_eq!(all.len(), 4_676, "the generated space has changed");
        assert_eq!(checked, 3_409, "the object-key accept set has changed");
    }

    #[test]
    fn refuses_empty() {
        assert_eq!(ObjectKey::parse(""), Err(InvalidObjectKey::Empty));
    }

    #[test]
    fn refuses_absolute() {
        assert!(matches!(
            ObjectKey::parse("/etc/passwd"),
            Err(InvalidObjectKey::Absolute { .. })
        ));
    }

    #[test]
    fn refuses_parent_segment() {
        assert!(matches!(
            ObjectKey::parse("foo/../bar"),
            Err(InvalidObjectKey::ParentSegment { .. })
        ));
        assert!(matches!(ObjectKey::parse(".."), Err(InvalidObjectKey::ParentSegment { .. })));
    }

    #[test]
    fn refuses_empty_segment() {
        assert!(matches!(
            ObjectKey::parse("foo//bar"),
            Err(InvalidObjectKey::EmptySegment { .. })
        ));
        assert!(matches!(ObjectKey::parse("foo/"), Err(InvalidObjectKey::EmptySegment { .. })));
    }

    #[test]
    fn refuses_control_character() {
        assert!(matches!(
            ObjectKey::parse("foo/\n/bar"),
            Err(InvalidObjectKey::ControlCharacter { .. })
        ));
    }

    #[test]
    fn refuses_platform_specific_path_syntax() {
        assert!(matches!(
            ObjectKey::parse(r"folder\..\outside.parquet"),
            Err(InvalidObjectKey::FilesystemSyntax { .. })
        ));
        assert!(matches!(
            ObjectKey::parse("C:outside.parquet"),
            Err(InvalidObjectKey::FilesystemSyntax { .. })
        ));
    }
}
