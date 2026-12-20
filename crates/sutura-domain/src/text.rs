//! The one character-level rule every piece of authored text in this crate is held to.
//!
//! **A module for a single predicate, because the predicate used to be two and the two had already
//! drifted.** The same decision - which code points make the text a reviewer reads differ from the
//! text that runs - was written down once for authored SQL and once for a glossary phrase, and the
//! second copy was missing `U+00AD`, `U+2060..2064` and `U+FFF9..FFFB`. Nothing was wrong with
//! either list on the day it was written; what was wrong was that there were two, so a range added
//! to one was absent from the other and no check anywhere could notice. A load-bearing refusal is
//! not a thing to keep two copies of, and the fix for a duplicated decision is not a comment asking
//! the next author to update both.
//!
//! So this module owns the set and every prose parser in this crate calls [`is_invisible`] - which is
//! now a fact about the code and not an intention. That claim was false for a while: this header made
//! it while [`crate::expression`] still held a private copy of the list, and the concession was
//! written a hundred lines further down where nobody reading the claim would meet it. **The fix was
//! deleting the copy, not softening the sentence**, because the sentence is what a reader of a new
//! parser goes on. The identifier rule in [`crate::model`] is the one exception: it refuses a wider
//! table of its own, which is not derived from this set.
//!
//! The tests at the bottom of this file walk **every** Unicode scalar value to assert that what
//! [`crate::expression::SqlFragment::parse`] refuses is exactly what this predicate names. That is
//! no longer two lists compared - there is one - and what it is instead is stated where the test is.
//!
//! # Why it is not in `model`, where the other text rules are
//!
//! [`crate::model`]'s parser is the *identifier* rule: lower-case, digits, underscore, and a length.
//! It refuses these code points already, by refusing everything that is not one of a few dozen ASCII
//! bytes, and it has nothing to say about the types this module exists for. A phrase, a note body, a
//! version label and an authored SQL fragment each accept a different, much wider character set -
//! spaces, non-ASCII letters, quotes, parentheses, newlines - and the ONE thing all four agree on is
//! this set, with one exception: a note body and a description read it through
//! [`first_invisible_in_prose`], which lets `U+061C` through. That agreement is what the module is:
//! the rule that survives when every other rule about the shape of the text is different.
//!
//! # `pub(crate)`, and why it stops here
//!
//! Every caller is a parser in this crate. The renderer that puts this text into an agent-facing
//! prompt - `sutura_app::prompt` - deliberately does **not** call it: the rule in this repository is
//! *refuse at load, never alter at render*, because a render that quietly dropped a character would
//! make the rendered document differ from the text the definition digest certifies, and would do so
//! invisibly. Publishing this predicate would mainly make that easy to write. A caller outside the
//! crate that thinks it needs this needs a parse boundary instead.

/// A character a terminal, a diff or a browser does not show, or shows in the wrong order.
///
/// Refused wherever authored text is parsed, and the reason is the whole of it: **the text a
/// reviewer reads has to be the text that runs.** None is a control character - they are format
/// characters, apart from the unassigned `U+E0000` and `U+E0002..E001F` - so `char::is_control` is
/// **false** for every one of them, a fact the tests pin at the ends of each range rather than
/// assume, and a control-character check therefore cannot see a single one. That is what makes this
/// a second refusal beside the control-character one in every type that has both, rather than a
/// wider version of it.
///
/// This is Trojan Source, CVE-2021-42574, pointed at reviewed content. A right-to-left override
/// inside a string literal reads in a terminal, in a diff and in a pull request as
/// `status = 'active'` and compiles to a comparison against something else. A soft hyphen inside a
/// phrase draws nothing until a line happens to break there, so `mrr` and `m\u{00AD}rr` are one word
/// to every reader and two keys to every index. A note body carrying either reaches an agent's
/// context under a digest taken over text nobody read.
///
/// Enumerated rather than taken as a whole category: a category test would move with the Unicode
/// table under a dependency bump - which for a load-bearing refusal is a set that changes without a
/// diff. The ranges here are the ones that reorder or erase rendered text:
///
/// - `U+00AD` soft hyphen, and `U+FEFF` byte order mark - invisible, and legal mid-string;
/// - `U+200B..200F` the zero-width set, ending in the two directional marks;
/// - `U+202A..202E` the bidirectional embeddings and overrides - the Trojan Source characters;
/// - `U+2060..2064` word joiner and the invisible operators;
/// - `U+2066..2069` the bidirectional isolates, which do the same job as the overrides;
/// - `U+FFF9..FFFB` interlinear annotation, which hides one run of text behind another;
/// - `U+061C` the Arabic letter mark and `U+180E` the Mongolian vowel separator - format marks
///   that render as nothing;
/// - `U+E0000..E007F` the tag characters, which render as nothing and spell text.
///
/// The cost is stated rather than hidden: `U+200C` and `U+200D` are inside the second range and
/// carry meaning in Persian, in several Indic scripts and inside an emoji sequence, so text needing
/// one cannot be written in a phrase or a note body here. The tag characters are the tail of the
/// England, Scotland and Wales flag emoji, which cannot be written there either, and `U+180E` is
/// found in older Mongolian text. `U+061C` is written in Arabic prose, so a description and a note
/// body read [`first_invisible_in_prose`] instead; every other caller keeps it refused. The set is
/// not the whole of `model`'s column-name table: it leaves out
/// `U+2028..2029`, `U+2065` and `U+206A..206F`. That is the price of a glossary whose two entries
/// cannot look identical to a reader, and it is one line to revisit.
pub(crate) const fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{00AD}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// The first such character in some text, for the refusal that has to name one.
///
/// A function rather than the `chars().find(..)` written out at each parser, so that "which one is
/// reported" - the first in reading order - is one decision rather than three that agree by
/// accident. The character and not a `bool`, because an error saying only that something invisible
/// is in there leaves an author looking at prose that appears correct.
pub(crate) fn first_invisible(text: &str) -> Option<char> {
    text.chars().find(|character| is_invisible(*character))
}

/// The Arabic letter mark, the one invisible code point running prose may carry.
const ARABIC_LETTER_MARK: char = '\u{061C}';

/// [`first_invisible`] for running prose, which may carry `U+061C`.
///
/// Arabic text needs the mark to order a number or a punctuation run beside right-to-left letters,
/// and refusing it made such prose unwritable. Every other code point [`is_invisible`] names is
/// still refused here, including the other bidirectional controls. **The limit:** the mark is
/// itself a bidirectional control, so beside digits or punctuation it can change how a line is
/// drawn. It is accepted by [`crate::catalog::Description::parse`] and
/// [`crate::knowledge::NoteBody::parse`] and by nothing else in this crate, never in an identifier, a
/// phrase, a fragment of SQL or a version label, and it is kept in the text and its digest. **A
/// caller outside the crate that screens a tag or a term through `Description::parse` accepts it
/// too**, and has to screen it itself if that is wrong there. **Limit:** a SQL fragment's refusal
/// of it is held by the walk in this module's tests. That a dimension or anchor value, a column
/// type, a source name, a version and a principal id still refuse it rests on each calling
/// [`first_invisible`] and on review: no cell feeds them `U+061C`. A phrase does not refuse it, it
/// drops it, as it drops every code point [`is_invisible`] names.
pub(crate) fn first_invisible_in_prose(text: &str) -> Option<char> {
    text.chars()
        .find(|character| *character != ARABIC_LETTER_MARK && is_invisible(*character))
}

/// The first control character a renderer would remove, if the text holds one.
///
/// Named for what it is about rather than for what it matches: the set is *the control characters
/// `sutura_app::prompt::quote` does not keep*, which is every one of them but `\n` and `\t`. Written
/// as the complement of the renderer's two exemptions rather than as its own list, so the two cannot
/// drift the way this module's own header describes two copies of one rule drifting - if the
/// renderer ever kept a third character, this refusal would be the thing to widen, and it says so
/// in one place.
///
/// **Here, and not beside the one type it first guarded**, for the reason this module exists at
/// all: [`crate::catalog::Description`] and [`crate::knowledge::NoteBody`] are two prose types held
/// to the same renderer, and a copy of this predicate living next to the first of them is exactly
/// the shape of duplication the module header above records having already cost this crate once.
pub(crate) fn first_altered_control(text: &str) -> Option<char> {
    text.chars()
        .find(|character| character.is_control() && *character != '\n' && *character != '\t')
}

#[cfg(test)]
mod tests {
    use super::{first_altered_control, first_invisible, is_invisible};
    use crate::expression::{InvalidFragment, SqlFragment};

    /// One fragment holding exactly one candidate character, in the middle so that no parser trims
    /// it away.
    fn fragment(character: char) -> String {
        format!("SUM({character}mrr_eur)")
    }

    #[test]
    fn every_range_is_named_at_both_ends_and_no_neighbour_of_one_is() {
        // Both ends of the first seven ranges - the rest are in `catalog::authored::tests::hidden_set` -
        // so a typo in a bound fails here rather than at a review a year from now.
        for code in [
            0x00AD_u32, 0x200B, 0x200F, 0x202A, 0x202E, 0x2060, 0x2064, 0x2066, 0x2069, 0xFEFF, 0xFFF9, 0xFFFB,
        ] {
            let offending = char::from_u32(code).expect("a listed code point is a character");
            assert!(is_invisible(offending), "{code:#06x} is one of the invisible ones");
            // The premise the whole refusal rests on: general category `Cf`, so a control-character
            // check sees none of these. If a future Rust widens `char::is_control` this fails, and
            // that is the right place to find out.
            assert!(!offending.is_control(), "{code:#06x} is not a control character");
        }
        // And the code point on each side of each range is NOT named, so this is the set written
        // down rather than a wider sweep that would reject ordinary text.
        for code in [
            0x00AC_u32, 0x00AE, 0x200A, 0x2010, 0x2029, 0x202F, 0x205F, 0x2065, 0x206A, 0xFEFE, 0xFF00, 0xFFFC,
        ] {
            let benign = char::from_u32(code).expect("a listed code point is a character");
            assert!(!is_invisible(benign), "{code:#06x} is not one of the invisible ones");
        }
    }

    #[test]
    fn the_first_one_in_reading_order_is_the_one_reported() {
        assert_eq!(first_invisible("plain prose"), None);
        assert_eq!(first_invisible("act\u{200B}ive\u{202E}"), Some('\u{200B}'));
        assert_eq!(first_invisible("\u{FEFF}leading"), Some('\u{FEFF}'));
    }

    /// The renderer's two exemptions, and nothing else, are what this predicate lets through - both
    /// directions, so a future exemption widened here without the renderer following would be a
    /// failing test rather than a silent drift.
    #[test]
    fn only_a_newline_and_a_tab_are_not_an_altered_control() {
        assert_eq!(first_altered_control("plain prose"), None);
        assert_eq!(first_altered_control("two\nlines\tapart"), None);
        assert_eq!(first_altered_control("a bell\u{7}mid-sentence"), Some('\u{7}'));
        assert_eq!(first_altered_control("\rcarriage return"), Some('\r'));
    }

    /// What a caller of this predicate refuses is the whole of what this predicate names, and
    /// nothing else.
    ///
    /// **It is not the drift test it started as, and the difference is worth being exact about.**
    /// It was written when [`crate::expression`] held a private second copy of the list, and then it
    /// compared two lists over the whole Unicode range and failed whichever was edited alone. There
    /// is one list now, so that reading of it is gone with the copy.
    ///
    /// What is left is not vacuous, and its two halves now catch different things - which is worth
    /// stating, because with one list they no longer catch the same one.
    ///
    /// The per-scalar comparison walks all 0x110000 scalars through [`SqlFragment::parse`] - a real
    /// parser, with its own emptiness, length and control-character refusals ahead of this one - and
    /// asserts that the answer is the invisible refusal exactly when [`is_invisible`] says so,
    /// **carrying that scalar's own code point**. So it fails on an earlier guard that shadows this
    /// one over part of the range, on a later one that swallows it, and on a refusal that reports a
    /// character other than the one it found. Measured, not assumed: widening the control-character
    /// guard in `SqlFragment::parse` by one code point fails this half.
    ///
    /// The count is what catches an edit to the list itself. A range deleted from the predicate now
    /// moves both sides of the comparison together - that is what having one list means - so it
    /// passes the walk and lands here. Measured too: dropping `U+2060..2064` reports 149 against 154.
    #[test]
    fn a_parser_refuses_exactly_what_this_predicate_names_and_reports_the_character_it_found() {
        let mut refused = 0_usize;
        for code in 0..=0x0010_FFFF_u32 {
            let Some(character) = char::from_u32(code) else {
                continue;
            };
            let named = is_invisible(character);
            let refused_as_invisible = matches!(
                SqlFragment::parse(fragment(character)),
                Err(InvalidFragment::InvisibleCharacter { code: reported }) if reported == code
            );
            assert_eq!(refused_as_invisible, named, "{code:#06x}");
            refused = refused.saturating_add(usize::from(named));
        }
        // The size of the set, so that a range collapsing to nothing - or the walk itself silently
        // skipping - is a failure rather than a test that passes over an empty set.
        assert_eq!(refused, 154);
    }
}
