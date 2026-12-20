//! The code points a column name hides are invisible in prose too, except the three it alone refuses.

use crate::catalog::{Description, InvalidDescription};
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
            "{code:#06x}: {refused:?}"
        );
        assert!(!character.is_control(), "{code:#06x} is not a control character");
    }
}

#[test]
fn the_arabic_letter_mark_is_the_one_invisible_code_point_a_description_may_hold() {
    let kept = Description::parse("\u{0627}\u{0644}\u{0645}\u{0628}\u{064A}\u{0639}\u{0627}\u{062A}\u{061C} 2026");
    assert!(kept.is_ok(), "{kept:?}");
    assert!(is_invisible('\u{061C}'), "every other caller still refuses it");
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
