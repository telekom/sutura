//! The Arabic letter mark in running prose, held through the two prose types that accept it.

use crate::catalog::{Description, InvalidDescription};
use crate::knowledge::{InvalidNoteBody, NoteBody};

/// The mark beside right-to-left letters, which is what it is written for.
const ARABIC_WITH_MARK: &str = "\u{0627}\u{0644}\u{0645}\u{0628}\u{064A}\u{0639}\u{0627}\u{062A}\u{061C} 2026";

#[test]
fn a_note_body_may_carry_the_arabic_letter_mark_and_keeps_it() {
    let body = NoteBody::parse(ARABIC_WITH_MARK).expect("Arabic prose is a body");
    assert_eq!(body.as_str(), ARABIC_WITH_MARK);
}

#[test]
fn the_mark_does_not_widen_the_refusal_of_the_other_bidirectional_controls() {
    for code in [0x200E_u32, 0x200F, 0x202A, 0x202E, 0x2066, 0x2069] {
        let control = char::from_u32(code).expect("a listed code point is a character");
        let beside_the_mark = format!("{ARABIC_WITH_MARK}{control} total");
        assert_eq!(
            NoteBody::parse(&beside_the_mark),
            Err(InvalidNoteBody::InvisibleCharacter { code }),
            "{code:#06x}"
        );
        assert_eq!(
            Description::parse(&beside_the_mark),
            Err(InvalidDescription::InvisibleCharacter { code }),
            "{code:#06x}"
        );
    }
}
