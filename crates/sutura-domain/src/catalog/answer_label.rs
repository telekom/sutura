//! The label an answer column carries when it is not the name the entry is asked for by.

use super::TIME_BUCKET_LABEL;
use crate::model::{IdentifierCase, InvalidIdentifier, parse_identifier};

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
/// The grammar is the one every identifier newtype here has, so a label never spells an internal
/// label, and the one extra refusal is a label that folds to [`TIME_BUCKET_LABEL`] under
/// [`IdentifierCase::COARSEST`]. A label is read from a catalog file, so `Deserialize` goes through
/// [`Self::parse`] and no other way in exists.
///
/// It lives in `catalog` beside [`TIME_BUCKET_LABEL`], which it is checked against, so the module
/// that names the bucket's label is the one that depends on it.
///
/// **The limit:** whether a label collides with another entry of one metric, or one dimension has
/// the same label across metrics, is not a fact about one label. `Definitions::assemble` and
/// `Metric::new` decide that.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_that_folds_to_the_time_bucket_is_refused_in_any_case() {
        for raw in ["period", "Period", "PERIOD", "  period "] {
            assert_eq!(AnswerLabel::parse(raw), Err(InvalidAnswerLabel::ShadowsTimeBucket), "{raw:?}");
        }
        for raw in ["period_value", "periodic", "p"] {
            assert_eq!(AnswerLabel::parse(raw).expect("a longer spelling loads").as_str(), raw);
        }
    }

    #[test]
    fn a_label_that_is_not_an_identifier_is_refused_with_the_identifier_cause() {
        assert_eq!(
            AnswerLabel::parse(""),
            Err(InvalidAnswerLabel::Identifier(InvalidIdentifier::Empty))
        );
        assert_eq!(
            AnswerLabel::parse("1st"),
            Err(InvalidAnswerLabel::Identifier(InvalidIdentifier::BadFirstCharacter {
                first: '1'
            }))
        );
        assert!(matches!(
            AnswerLabel::parse("a".repeat(64)),
            Err(InvalidAnswerLabel::Identifier(InvalidIdentifier::TooLong {
                len: 64,
                limit: 63
            }))
        ));
        assert_eq!(
            AnswerLabel::parse("a".repeat(63))
                .expect("the longest legal label loads")
                .as_str()
                .len(),
            63
        );
    }

    #[test]
    fn a_label_read_from_a_document_goes_through_parse() {
        let refused = serde_json::from_str::<AnswerLabel>("\"Period\"").expect_err("the bucket's label must not deserialize");
        assert!(refused.to_string().contains("time bucket"), "{refused}");
        drop(serde_json::from_str::<AnswerLabel>("\"1st\"").expect_err("a leading digit must not deserialize"));
        let read: AnswerLabel = serde_json::from_str("\"area\"").expect("a legal label deserializes");
        assert_eq!(serde_json::to_string(&read).expect("a label serializes"), "\"area\"");
        assert_eq!(read.to_string(), "area");
    }

    #[test]
    fn an_answer_label_round_trips_across_the_serialization_corpus() {
        crate::serialized_form_tests::answer_label_survives_the_serialization_corpus();
    }
}
