//! The structured properties a catalog attaches to a dataset, and the policy that bounds them.
//!
//! Shared by `sutura-config` (which parses the policy a deployment writes) and the catalog adapter
//! (which applies it while reading), since neither may depend on the other.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// The longest property name accepted, in bytes.
pub const MAX_STRUCTURED_PROPERTY_NAME_BYTES: usize = 256;

/// A structured property's qualified or display name: one non-empty line of at most
/// [`MAX_STRUCTURED_PROPERTY_NAME_BYTES`] bytes with no control character.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct StructuredPropertyName(String);

/// Why a written property name is not a [`StructuredPropertyName`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidStructuredPropertyName {
    #[error("it is empty")]
    Empty,
    #[error("it is longer than {MAX_STRUCTURED_PROPERTY_NAME_BYTES} bytes")]
    TooLong,
    #[error("it contains a control character")]
    ControlCharacter,
}

impl StructuredPropertyName {
    /// Parses a name, trimmed.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidStructuredPropertyName> {
        let trimmed = raw.as_ref().trim();
        if trimmed.is_empty() {
            return Err(InvalidStructuredPropertyName::Empty);
        }
        if trimmed.len() > MAX_STRUCTURED_PROPERTY_NAME_BYTES {
            return Err(InvalidStructuredPropertyName::TooLong);
        }
        if trimmed.chars().any(char::is_control) {
            return Err(InvalidStructuredPropertyName::ControlCharacter);
        }
        Ok(Self(String::from(trimmed)))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for StructuredPropertyName {
    type Error = InvalidStructuredPropertyName;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(raw)
    }
}

impl core::fmt::Display for StructuredPropertyName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// One structured property on a model: its name and its values, as bounded display text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredProperty {
    name: StructuredPropertyName,
    values: Vec<String>,
}

impl StructuredProperty {
    #[must_use]
    pub const fn new(name: StructuredPropertyName, values: Vec<String>) -> Self {
        Self { name, values }
    }

    #[must_use]
    pub const fn name(&self) -> &StructuredPropertyName {
        &self.name
    }

    #[must_use]
    pub fn values(&self) -> &[String] {
        &self.values
    }
}

/// Which structured properties a catalog serves, and how many bytes of them.
///
/// `deny` removes a property entirely and wins over `allow`; a non-empty `allow` serves only the
/// properties it names. Both are matched against names the catalog reports, so a deployment lists
/// the qualified names it registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuredPropertyPolicy {
    allow: BTreeSet<StructuredPropertyName>,
    deny: BTreeSet<StructuredPropertyName>,
    max_value_bytes: usize,
    max_model_bytes: usize,
}

/// Why a [`StructuredPropertyPolicy`] cannot be built from the written bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidStructuredPropertyPolicy {
    #[error(
        "the per-value cap {written} is outside {}..={}",
        StructuredPropertyPolicy::MIN_VALUE_BYTES,
        StructuredPropertyPolicy::MAX_BYTES
    )]
    Value { written: usize },
    #[error(
        "the per-model cap {written} is below the per-value cap {value_cap} or above {}",
        StructuredPropertyPolicy::MAX_BYTES
    )]
    Model { written: usize, value_cap: usize },
}

impl StructuredPropertyPolicy {
    /// Large enough to hold the truncation marker and some text; a smaller cap would serve only the marker.
    pub const MIN_VALUE_BYTES: usize = 64;
    pub const MAX_BYTES: usize = 1 << 20;
    pub const DEFAULT_MAX_VALUE_BYTES: usize = 4096;
    pub const DEFAULT_MAX_MODEL_BYTES: usize = 16 * 1024;

    pub fn new(
        allow: impl IntoIterator<Item = StructuredPropertyName>,
        deny: impl IntoIterator<Item = StructuredPropertyName>,
        max_value_bytes: usize,
        max_model_bytes: usize,
    ) -> Result<Self, InvalidStructuredPropertyPolicy> {
        if !(Self::MIN_VALUE_BYTES..=Self::MAX_BYTES).contains(&max_value_bytes) {
            return Err(InvalidStructuredPropertyPolicy::Value {
                written: max_value_bytes,
            });
        }
        if !(max_value_bytes..=Self::MAX_BYTES).contains(&max_model_bytes) {
            return Err(InvalidStructuredPropertyPolicy::Model {
                written: max_model_bytes,
                value_cap: max_value_bytes,
            });
        }
        Ok(Self {
            allow: allow.into_iter().collect(),
            deny: deny.into_iter().collect(),
            max_value_bytes,
            max_model_bytes,
        })
    }

    /// Whether any name list narrows what is served.
    #[must_use]
    pub fn is_narrowed(&self) -> bool {
        !self.allow.is_empty() || !self.deny.is_empty()
    }

    #[must_use]
    pub fn denies(&self, name: &str) -> bool {
        self.deny.iter().any(|denied| denied.as_str() == name)
    }

    #[must_use]
    pub fn allows(&self, name: &str) -> bool {
        self.allow.is_empty() || self.allow.iter().any(|allowed| allowed.as_str() == name)
    }

    #[must_use]
    pub const fn max_value_bytes(&self) -> usize {
        self.max_value_bytes
    }

    #[must_use]
    pub const fn max_model_bytes(&self) -> usize {
        self.max_model_bytes
    }
}

impl Default for StructuredPropertyPolicy {
    fn default() -> Self {
        Self {
            allow: BTreeSet::new(),
            deny: BTreeSet::new(),
            max_value_bytes: Self::DEFAULT_MAX_VALUE_BYTES,
            max_model_bytes: Self::DEFAULT_MAX_MODEL_BYTES,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        InvalidStructuredPropertyName, InvalidStructuredPropertyPolicy, MAX_STRUCTURED_PROPERTY_NAME_BYTES,
        StructuredPropertyName, StructuredPropertyPolicy,
    };

    fn name(written: &str) -> StructuredPropertyName {
        StructuredPropertyName::parse(written).expect("a test name parses")
    }

    #[test]
    fn a_name_is_trimmed_and_refused_when_empty_long_or_carrying_a_control_character() {
        assert_eq!(name("  io.contract.status ").as_str(), "io.contract.status");
        assert_eq!(
            StructuredPropertyName::parse(" \t"),
            Err(InvalidStructuredPropertyName::Empty)
        );
        assert_eq!(
            StructuredPropertyName::parse("a".repeat(MAX_STRUCTURED_PROPERTY_NAME_BYTES + 1)),
            Err(InvalidStructuredPropertyName::TooLong)
        );
        assert_eq!(
            StructuredPropertyName::parse("a\nb"),
            Err(InvalidStructuredPropertyName::ControlCharacter)
        );
        serde_json::from_str::<StructuredPropertyName>("\"a\\u0000b\"")
            .expect_err("a control character is refused on deserialisation");
    }

    #[test]
    fn a_structured_property_name_serializes_as_written_and_reparses_unchanged() {
        for written in [
            "io.contract.status",
            "  padded  ",
            "Contract (markdown)",
            "caf\u{e9} \u{6F22}",
        ] {
            let parsed = name(written);
            let text = serde_json::to_string(&parsed).expect("a name serializes");
            assert_eq!(
                text,
                serde_json::to_string(written.trim()).expect("text quotes"),
                "{written:?} serializes as its trimmed text"
            );
            let reread: StructuredPropertyName = serde_json::from_str(&text).expect("a name deserializes");
            assert_eq!(reread, parsed, "{written:?}");
            assert_eq!(
                serde_json::to_string(&reread).expect("a name serializes"),
                text,
                "{written:?}"
            );
        }
    }

    #[test]
    fn caps_outside_their_bounds_are_refused() {
        let build = |value, model| StructuredPropertyPolicy::new([], [], value, model);
        assert_eq!(
            build(StructuredPropertyPolicy::MIN_VALUE_BYTES - 1, 4096),
            Err(InvalidStructuredPropertyPolicy::Value {
                written: StructuredPropertyPolicy::MIN_VALUE_BYTES - 1
            })
        );
        assert_eq!(
            build(4096, 4095),
            Err(InvalidStructuredPropertyPolicy::Model {
                written: 4095,
                value_cap: 4096
            })
        );
        build(4096, StructuredPropertyPolicy::MAX_BYTES + 1).expect_err("a model cap past the ceiling is refused");
        build(4096, 4096).expect("equal caps are usable");
    }

    #[test]
    fn a_deny_is_exact_and_an_empty_allow_serves_every_name() {
        let policy = StructuredPropertyPolicy::new([name("a.b")], [name("c.d")], 4096, 4096).expect("a test policy is usable");
        assert!(policy.denies("c.d") && !policy.denies("c.d.e"));
        assert!(policy.allows("a.b") && !policy.allows("x.y"));
        assert!(StructuredPropertyPolicy::default().allows("x.y"));
        assert!(policy.is_narrowed() && !StructuredPropertyPolicy::default().is_narrowed());
    }
}
