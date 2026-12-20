//! Every code point a column name hides is one `is_invisible` names, except the three it alone
//! refuses, and prose refuses all of those but the Arabic letter mark.

use crate::catalog::{Description, InvalidDescription};
use crate::knowledge::{InvalidNoteBody, NoteBody};
use crate::model::is_hidden_character;
use crate::text::is_invisible;

/// Refused in a column name only: a line or paragraph separator, an unassigned point and the
/// deprecated format controls.
fn column_name_only(character: char) -> bool {
    matches!(character, '\u{2028}'..='\u{2029}' | '\u{2065}' | '\u{206A}'..='\u{206F}')
}

#[test]
fn a_tag_character_or_a_format_mark_in_a_description_is_refused_naming_it() {
    for code in [0x180E_u32, 0xE0000, 0xE0001, 0xE0041, 0xE007F] {
        let character = char::from_u32(code).expect("a listed code point is a character");
        let refused = Description::parse(format!("monthly{character}revenue"));
        assert!(
            matches!(refused, Err(InvalidDescription::InvisibleCharacter { code: reported }) if reported == code),
            "{code:#06x} must be refused in a description, naming it: {refused:?}"
        );
        assert!(!character.is_control(), "{code:#06x} is not a control character");
    }
}

/// The mark beside right-to-left letters and a number, which is what it is written for.
const ARABIC_WITH_MARK: &str = "\u{0627}\u{0644}\u{0645}\u{0628}\u{064A}\u{0639}\u{0627}\u{062A}\u{061C} 2026";

#[test]
fn a_description_and_a_note_body_keep_the_arabic_letter_mark_they_were_written_with() {
    let description = Description::parse(ARABIC_WITH_MARK).expect("Arabic prose is a description");
    assert_eq!(description.as_str(), ARABIC_WITH_MARK);
    let body = NoteBody::parse(ARABIC_WITH_MARK).expect("Arabic prose is a note body");
    assert_eq!(body.as_str(), ARABIC_WITH_MARK);
}

#[test]
fn a_bidirectional_control_beside_the_arabic_letter_mark_is_still_refused_naming_it() {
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

/// Every Unicode scalar through both prose parsers: refused as invisible exactly when
/// [`is_invisible`] names it, except the Arabic letter mark. The walk is what holds "every other
/// code point is still refused", which a list of samples cannot.
#[test]
fn a_description_and_a_note_body_refuse_every_invisible_code_point_but_the_arabic_letter_mark() {
    let mut refused = 0_usize;
    for character in (0..=0x0010_FFFF_u32).filter_map(char::from_u32) {
        let code = u32::from(character);
        let expected = is_invisible(character) && character != '\u{061C}';
        let text = format!("a{character}b");
        let description = matches!(
            Description::parse(&text),
            Err(InvalidDescription::InvisibleCharacter { code: reported }) if reported == code
        );
        let body = matches!(
            NoteBody::parse(&text),
            Err(InvalidNoteBody::InvisibleCharacter { code: reported }) if reported == code
        );
        assert_eq!((description, body), (expected, expected), "{code:#06x}");
        refused = refused.saturating_add(usize::from(expected));
    }
    assert_eq!(refused, 153, "the set is 154 code points and the mark is the one left out");
}

#[test]
fn every_code_point_a_column_name_hides_is_invisible_in_prose_but_the_separators() {
    for character in (0..=0x0010_FFFF_u32).filter_map(char::from_u32) {
        if is_hidden_character(character) && !column_name_only(character) {
            assert!(is_invisible(character), "{:#06x}", u32::from(character));
        }
    }
    for code in [0x061B_u32, 0x061D, 0x180D, 0x180F, 0xE0080] {
        let neighbour = char::from_u32(code).expect("a listed code point is a character");
        assert!(!is_invisible(neighbour), "{code:#06x} is not one of the invisible ones");
    }
}
