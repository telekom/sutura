//! The label an answer column carries when it is not the name the entry is asked for by.

use super::{IdentifierCase, InvalidIdentifier, parse_identifier};
use crate::catalog::TIME_BUCKET_LABEL;

/// Why a candidate answer label was refused.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidAnswerLabel {
    #[error(transparent)]
    Identifier(#[from] InvalidIdentifier),
    /// Every answer projects its time bucket under [`TIME_BUCKET_LABEL`], so a second column of
    /// that label could not be read by name.
    #[error("an answer label must not be {TIME_BUCKET_LABEL}, which is the label the time bucket is projected under")]
    ShadowsTimeBucket,
}

/// The label a metric or a dimension is projected under in an answer, when it differs from the name
/// a caller asks for it by.
///
/// The grammar is [`parse_identifier`]'s, so a label never spells an internal label, and the one
/// extra refusal is a label that folds to [`TIME_BUCKET_LABEL`] under [`IdentifierCase::COARSEST`].
/// A label is read from a catalog file, so `Deserialize` goes through [`Self::parse`] and no other
/// way in exists.
///
/// **The limit:** whether a label collides with another entry of one metric, or one dimension has
/// the same label across metrics, is not a fact about one label. `Definitions::assemble` and
/// `Metric::new` decide that.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct AnswerLabel(String);

impl AnswerLabel {
    /// Parses a label, rejecting anything that is not an identifier or that shadows the time bucket.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidAnswerLabel> {
        let label = parse_identifier(raw.as_ref())?;
        if IdentifierCase::COARSEST.names_one_thing(&label, TIME_BUCKET_LABEL) {
            return Err(InvalidAnswerLabel::ShadowsTimeBucket);
        }
        Ok(Self(label))
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for AnswerLabel {
    type Error = InvalidAnswerLabel;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(raw)
    }
}

impl core::fmt::Display for AnswerLabel {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}
