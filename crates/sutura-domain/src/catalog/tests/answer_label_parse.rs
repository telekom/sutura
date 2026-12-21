//! `AnswerLabel` parses, refuses the time bucket's label in any case, and reads from a catalog file
//! only through `parse`.

use crate::model::{AnswerLabel, InvalidAnswerLabel, InvalidIdentifier};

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
