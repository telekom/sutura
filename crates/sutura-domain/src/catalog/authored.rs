//! The authored prose a catalog carries that no identifier parser covers: a declared value, an
//! anchor value, and a description.
//!
//! Everything else a catalog author writes into a definition is an identifier - a
//! [`ModelName`](crate::model::ModelName), a [`ColumnName`](crate::model::ColumnName), a
//! [`Grain`](crate::model::Grain) - and [`crate::model`]'s parser refuses everything that is not one
//! of a few dozen ASCII bytes. These three types are not identifiers, and for a long time they were
//! not anything: a declared dimension value and a description were `String`, straight from a YAML
//! document, and the only thing between a catalog file and an agent's context was that somebody had
//! reviewed the file.
//!
//! **All of them reach a person or an agent, so all of them are parsed here.** A declared value is
//! interpolated into the dimension list `sutura_app::prompt` renders and into the scope line of a
//! caveat; a description is quoted into the same document; an anchor value is printed by
//! `sutura-cli`'s `catalog` command and interpolated into the mismatch a bundle is refused with.
//! None went through a parse, so none was held to the one rule every other piece of authored text in
//! this crate is held to - the rule [`crate::text`] owns, that the text a reviewer reads has to be
//! the text that runs.
//!
//! **Four types, five fields**, and the count is worth stating because it has been wrong here
//! twice already. The header used to say "the two authored strings" while a
//! [`RequiredFilter`](crate::measure::RequiredFilter)'s value was a third one with no parse on it;
//! then it said "two types, three fields" while an
//! [`Anchor`](super::Anchor)'s value was a fourth, `pub const fn new(range, value: String)` straight
//! from both adapters. A field counted as covered by the type it does not use is the failure mode a
//! header sentence has, and the remedy is that the types are what is enumerated here. The fourth
//! type, [`ColumnType`], is [`super::Column::data_type`].
//!
//! **One character rule, and [`ColumnType`] is deliberately NOT the third caller of it.**
//! `authored_scalar` is what [`DimensionValue::parse`] and [`AnchorValue::parse`] both call, and a
//! third field sharing it was tried and found wrong in review: a type is not a value a caller
//! filters on or compares byte for byte against a data system, so the rule that bounds it - how
//! long, and whether a line break is content or formatting - is not the same rule. [`ColumnType`]
//! has its own bound and its own refusal for that reason, and it is the one place in this file that
//! normalises rather than only refuses. A second copy of the SHARED rule is still how two copies
//! come to disagree, which is the shape of the defect [`super::Metric`] carried in the other
//! direction, one content read into two different [`Definitions`](super::Definitions) - so
//! `DimensionValue` and `AnchorValue` still share one function rather than a paragraph asking the
//! next author to keep two parsers in step.
//!
//! # Why a separate file
//!
//! `cargo xtask max-lines` fails at a thousand lines under `crates/` and cannot be exempted, and
//! [`super`] plus these types with their refusals is over it. The seam is a real one rather than
//! a place the file happened to be cut: [`super`] is what a catalog SAYS, `super::consistency` is
//! whether it holds together, and this is the character-level parse of the fields in it that are
//! prose rather than structure. The names stay where they were - a caller still writes
//! `sutura_domain::catalog::DimensionValue` - because the module is the unit of API and the files are
//! not. Same arrangement as [`crate::knowledge`]'s `note` and `bundle`.

use crate::text::{first_altered_control, first_invisible, first_invisible_in_prose};

/// The longest declared dimension value, in characters.
///
/// **Measured before it was chosen.** The longest value anywhere in this repository's example catalog
/// is `fixed_internet`, at 14 characters, and every other one is a single word: `business`,
/// `wholesale`, `convergent`, `north`. So 64 is four and a half times the longest thing authored here
/// and still covers the shapes real columns hold - a UUID is 36 characters, an ISO-8601 timestamp is
/// 25, a product name like `Tariff L Business` is 17.
///
/// **The number that matters is the product of this and [`super::MAX_VALUES_PER_DIMENSION`]**, not
/// either alone, because the rendered prompt lists every declared value of a dimension on one line:
/// 64 values of 64 characters is 4 KiB, which is the same order as
/// [`crate::knowledge::MAX_NOTE_BODY_BYTES`] - one dimension's value list is bounded by about what
/// one note body is. Choosing the two together is the whole point of bounding either.
///
/// Counted in characters rather than bytes, for the reason
/// [`crate::knowledge`]'s phrase limit gives: a value may be German or Greek text, and a limit in
/// bytes would make one value legal in one language and not in another.
pub const MAX_DIMENSION_VALUE_CHARS: usize = 64;

/// One value a dimension declares, and one value a caller may filter on.
///
/// **The same type on both sides, deliberately, and that is a decision worth arguing rather than
/// assuming.** A caller sends a value and a catalog declares one, and the two are compared for
/// equality: a caller-sent value that could not have been declared can never match an allowlist, so
/// parsing it at the boundary refuses nothing a request could have got an answer for. The precedent
/// is already in this crate and predates this type - a caller's `metric` and `dimension` arrive as
/// text and are parsed by [`crate::model::MetricName`] and
/// [`crate::model::DimensionName`], the same types the catalog loader uses. A second, laxer type for
/// the request side would be a second character rule that nothing compares against the first.
///
/// What it refuses is what makes a value unusable as one:
///
/// * nothing at all - a filter on the empty string is a filter nobody wrote;
/// * a control character, a newline included - a value is one line, and the prompt renders it inline
///   inside a comma-separated list, so a newline in one writes a line of that document;
/// * an invisible or direction-changing code point, the set [`crate::text::is_invisible`] names -
///   this is the same refusal [`crate::expression::SqlFragment`] and
///   [`crate::knowledge::NoteBody`] make, at a channel that did not have it;
/// * spacing a reader cannot see: whitespace at either end, whitespace that is not a plain space,
///   and a run of two or more spaces. Two values that read as one word must not both be declarable,
///   which is [`crate::knowledge::Phrase`]'s argument - and the cost is stated rather than hidden: a
///   column whose values genuinely carry a tab, a no-break space or a double space cannot be
///   filtered on here;
/// * more than [`MAX_DIMENSION_VALUE_CHARS`] characters.
///
/// **It normalises nothing**, and that is the difference from [`crate::knowledge::Phrase`], which
/// collapses runs of whitespace and drops the invisible code points. A phrase is a key a reader
/// types; a value is compared byte for byte against what a data system holds and is bound as a
/// parameter, so a stored value that differed from the authored text would make the digest certify
/// something other than what the statement compares against. Where a phrase folds, this refuses.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
// Without this the derived `Deserialize` writes straight into the private field, and the one path
// that carries a catalog file - `values: [..]` in a metric document - bypasses every check in
// `parse`.
#[serde(try_from = "String")]
pub struct DimensionValue(String);

/// Why a value was rejected.
///
/// **The refusal of the shared `authored_scalar` rule, so it is also [`AnchorValue`]'s.** It keeps this name
/// because the rule is this type's rule and every adapter that matches on it already spells it;
/// renaming it for the second caller would be churn across the workspace for a word. Whoever names
/// the field says which field - the anchor value's own callers carry this as a `source`.
///
/// Every variant but [`Empty`](InvalidDimensionValue::Empty) carries the offending text, unlike
/// [`InvalidDescription`], and the asymmetry is the one [`crate::knowledge::InvalidPhrase`] and
/// [`crate::knowledge::InvalidNoteBody`] already make: a value is at most
/// [`MAX_DIMENSION_VALUE_CHARS`] characters, so naming it is what sends an author to
/// the line in the file, while naming four kilobytes of prose would not.
///
/// **Nothing on the request path may render one of these.** `sutura_http::wire` parses a caller's
/// filter value and reports the field and the index without the cause, for the reason
/// [`crate::query::RefusalReason`] gives: reflecting a caller's text into a message that reaches a
/// log, a UI and an agent's context is how a rejected value becomes somebody else's input. The text
/// is here for the author of a catalog, which is read by a person and loaded by an operator.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidDimensionValue {
    /// Empty. A dimension that declares the empty string permits a filter nobody wrote.
    #[error("a dimension value must not be empty")]
    Empty,
    /// Holds a control character, a newline included.
    ///
    /// Checked before the spacing rule below, even though a newline is also whitespace that is not a
    /// plain space: "this value is not one line" is the more accurate thing to tell its author than
    /// "this value has odd spacing".
    #[error("a dimension value must be one line and must not contain control characters: {value:?}")]
    ControlCharacter { value: String },
    /// One of the code points [`crate::text::is_invisible`] names.
    ///
    /// A second refusal beside the control-character one rather than a widening of it, for the reason
    /// [`crate::expression::InvalidFragment::InvisibleCharacter`] gives: `char::is_control` is false
    /// for every one of these - general category `Cf`, not `Cc` - so nothing that tests for a control
    /// character sees one. The code is reported alongside the text because an author cannot find the
    /// character by looking at the file.
    #[error("a dimension value may not contain the invisible or direction-changing character {code:#06x}: {value:?}")]
    InvisibleCharacter { value: String, code: u32 },
    /// Whitespace at either end, whitespace that is not `U+0020`, or a run of two or more spaces.
    ///
    /// One variant for the three because they are one fault: spacing a reader cannot see. `north ` and
    /// `north`, `north east` and `north\u{00A0}east`, `north east` and `north  east` are each one
    /// value to everybody who reads the rendered catalog and two entries in an allowlist.
    #[error("a dimension value must not have leading, trailing, doubled or non-plain spacing: {value:?}")]
    Spacing { value: String },
    #[error("a dimension value may be at most {limit} characters, {value:?} has {len}")]
    TooLong { value: String, len: usize, limit: usize },
}

impl DimensionValue {
    /// Parses a value, refusing anything that is not one. Normalises nothing.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidDimensionValue> {
        let raw = raw.as_ref();
        authored_scalar(raw)?;
        Ok(Self(String::from(raw)))
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The character rule an authored scalar is held to, with nothing about which field holds it.
/// The messages of the [`InvalidDimensionValue`] it returns still say "a dimension value", so the
/// rule is field-neutral and its wording is not.
///
/// The order of the checks is the order the messages should arrive in, and it is deliberate rather
/// than incidental: emptiness first because it is the most accurate thing to say about nothing, then
/// the two character sets - control before invisible, so a newline is reported as a newline - then
/// spacing, then the length. Reversing any pair would report a true fault under a less useful name.
///
/// It returns `()` and not a value, so a caller keeps its own storage and neither type wraps the
/// other. That is what lets [`AnchorValue`] share the rule without sharing the name, and it is what
/// keeps both of them the newtype-over-`String` shape `cargo xtask check-serde-parse` can see
/// through: a newtype around another newtype reads one shape and writes another as far as a scan is
/// concerned, and a gate that has to be argued with is a gate somebody disables.
fn authored_scalar(raw: &str) -> Result<(), InvalidDimensionValue> {
    if raw.is_empty() {
        return Err(InvalidDimensionValue::Empty);
    }
    if raw.chars().any(char::is_control) {
        return Err(InvalidDimensionValue::ControlCharacter {
            value: String::from(raw),
        });
    }
    if let Some(offending) = first_invisible(raw) {
        return Err(InvalidDimensionValue::InvisibleCharacter {
            value: String::from(raw),
            code: u32::from(offending),
        });
    }
    if has_unreadable_spacing(raw) {
        return Err(InvalidDimensionValue::Spacing {
            value: String::from(raw),
        });
    }
    let len = raw.chars().count();
    if len > MAX_DIMENSION_VALUE_CHARS {
        return Err(InvalidDimensionValue::TooLong {
            value: String::from(raw),
            len,
            limit: MAX_DIMENSION_VALUE_CHARS,
        });
    }
    Ok(())
}

/// The number a metric is expected to produce, as the text that number is compared as.
///
/// **The last authored scalar that entered this crate unparsed.** An
/// [`Anchor`](super::Anchor)'s value was a `String` behind `pub const fn new`, written by both
/// catalog adapters and read back by `sutura-cli`'s `catalog` command and by
/// [`NotValidated::AnchorMismatch`](crate::pinned::NotValidated::AnchorMismatch) - a line an
/// operator reads to decide whether a bundle still means what it claimed. So it is the same channel
/// [`DimensionValue`] closed for a declared value and a definitional filter, arriving at a fourth
/// field: a right-to-left override or a no-break space inside the certified number made the printed
/// line and the compared text two different things, with nothing downstream able to tell.
///
/// **Held to [`DimensionValue`]'s rule by calling it, not by restating it**, and that includes the
/// length: the cap is [`MAX_DIMENSION_VALUE_CHARS`] rather than a number of this type's own, for the
/// reason [`MAX_DESCRIPTION_BYTES`] gives about two constants derived from one measurement. 64
/// characters is more than three times the longest decimal an `i64` can render, so no number a data
/// system can return is refused by the length alone. **A long enough STRING scalar would be** - the type does
/// not require the text to read as a number, see below - and 64 characters is where an anchor over
/// prose stops being certifiable. That bound is the declared value's and is deliberately not
/// widened for this caller.
///
/// **The refusal is [`InvalidDimensionValue`] and not a type of its own**, because it would be a
/// second name for the same five faults and would say nothing the shared rule does not. The *anchor*
/// framing belongs to whoever names the field - `sutura_catalog_local`'s
/// `InvalidMetricDocument::AnchorValue` names the metric and carries this as its `source`, which is
/// the arrangement `NotValidated::AnchorNotExecuted` already uses.
///
/// **What it is deliberately NOT:** a number. The value is text because it is compared against the
/// canonical rendering of what the data system returned, and a float would make the comparison
/// depend on how two languages happen to print the same bits - the argument
/// [`Anchor`](super::Anchor) already carried and this type does not weaken. Nothing here checks that
/// the text reads as a number, and a check that did would be this type refusing an anchor over a
/// string measure.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
// Same reason as `DimensionValue`'s: without this the derived `Deserialize` writes straight into the
// private field. `sutura_catalog_datahub`'s `SuturaAnchor` deserializes this type directly, so the
// route is live; the markdown adapter parses one step after its own decode, for the `untagged`
// reason stated there.
#[serde(try_from = "String")]
pub struct AnchorValue(String);

impl AnchorValue {
    /// Parses an anchor value, refusing text a reader could not check a number against.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidDimensionValue> {
        let raw = raw.as_ref();
        authored_scalar(raw)?;
        Ok(Self(String::from(raw)))
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Delegates to [`AnchorValue::parse`], for the reason [`DimensionValue`]'s own `TryFrom` gives.
impl TryFrom<String> for AnchorValue {
    type Error = InvalidDimensionValue;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(raw)
    }
}

/// The longest declared column type, in characters, once collapsed to one line.
///
/// **Generous, and NOT tied to [`MAX_DIMENSION_VALUE_CHARS`] - that sharing was this type's own
/// defect, found in review.** A real composite type - a `STRUCT` or `ARRAY` with several nested
/// fields - routinely runs past a dimension value's 64 characters: a `DataHub` field measured in
/// review, `STRUCT<street STRING, city STRING, postal_code STRING, country STRING>`, is 70. Reusing
/// the dimension bound meant that one legal type spelling refused the WHOLE catalog load, for text
/// the load itself never branches on. 512 is deliberately far past the 70 observed rather than tight
/// around it: unlike a dimension value, no document a person or an agent reads carries a column
/// type except one refusal, a federated join across kinds, which quotes it as
/// `QuotedColumnType` - so generosity here costs store-and-forget bytes and, in that one refusal, text
/// of at most this many characters BEFORE escaping (the quoted form is longer by its escapes).
pub const MAX_COLUMN_TYPE_CHARS: usize = 512;

/// A [`super::Column`]'s data type, as a source's own dictionary spells it: `"STRING"`,
/// `"character varying"`, `"NUMERIC(38,9)"`.
///
/// **Descriptive text, never a cast BY ANYTHING THAT EXISTS TODAY.** The one branch on it is
/// `LinkKind::declared`, which reads it to REFUSE a federated join or a pair of shared calendars across kinds and nothing else,
/// and `sutura_sql` has its own closed vocabulary for what a statement may execute - but that is an
/// absence rather than a mechanism: nothing stops a future reader of `Column::data_type` from
/// treating it as one, and review is what holds this claim, not a type-level guarantee. Stated
/// rather than asserted, per this repository's own rule that an overstated control is itself the
/// defect.
///
/// **Normalised, unlike [`DimensionValue`] or [`AnchorValue`], and that is a deliberate departure.**
/// A run of whitespace - including a newline, however the source pretty-printed a nested type -
/// collapses to one plain space before anything else is checked. Two spellings that differ only in
/// that whitespace are the same type, and a source's own formatting choice must not move the digest.
/// This is safe here specifically because no rendering surface reads anything but the stored text:
/// [`Description`]'s "refuse at load, never alter at render" rule exists because a renderer and a
/// digest could see two different texts, and the one refusal that quotes a type reads this
/// normalised text itself, so the two cannot differ.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct ColumnType(String);

/// Why a column type could not be read.
///
/// Its own type rather than [`InvalidDimensionValue`] - the earlier choice, which left every
/// message reading "a dimension value" for a field that is not one, confusing an operator reading a
/// refusal about a type. No `Spacing` variant: normalisation is what [`ColumnType::parse`] does
/// with unreadable spacing instead of refusing it.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidColumnType {
    #[error("a column type must not be empty")]
    Empty,
    #[error("a column type may not contain the control character {code:#06x}: {value:?}")]
    ControlCharacter { value: String, code: u32 },
    #[error("a column type may not contain the invisible or direction-changing character {code:#06x}: {value:?}")]
    InvisibleCharacter { value: String, code: u32 },
    #[error("a column type may be at most {limit} characters, {value:?} has {len}")]
    TooLong { value: String, len: usize, limit: usize },
}

impl ColumnType {
    /// Parses a column type: normalises its whitespace to single spaces on one line, then refuses
    /// what is left over - nothing, a control character, an invisible one, or too much of it.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidColumnType> {
        let normalized = normalize_to_one_line(raw.as_ref());
        if normalized.is_empty() {
            return Err(InvalidColumnType::Empty);
        }
        if let Some(offending) = normalized.chars().find(|character| character.is_control()) {
            return Err(InvalidColumnType::ControlCharacter {
                value: normalized,
                code: u32::from(offending),
            });
        }
        if let Some(offending) = first_invisible(&normalized) {
            return Err(InvalidColumnType::InvisibleCharacter {
                value: normalized,
                code: u32::from(offending),
            });
        }
        let len = normalized.chars().count();
        if len > MAX_COLUMN_TYPE_CHARS {
            return Err(InvalidColumnType::TooLong {
                value: normalized,
                len,
                limit: MAX_COLUMN_TYPE_CHARS,
            });
        }
        Ok(Self(normalized))
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Collapses every run of whitespace - a newline included - to one plain space, and trims the
/// ends. What [`ColumnType::parse`] normalises before checking anything else.
fn normalize_to_one_line(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl TryFrom<String> for ColumnType {
    type Error = InvalidColumnType;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(raw)
    }
}

impl core::fmt::Display for ColumnType {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Spacing a reader of the rendered catalog cannot tell from other spacing.
///
/// Three shapes, one answer, because the remedy is the same for all three: write the value the way
/// the column holds it, with single plain spaces between words and none at either end.
fn has_unreadable_spacing(raw: &str) -> bool {
    if raw.starts_with(char::is_whitespace) || raw.ends_with(char::is_whitespace) {
        return true;
    }
    // Only `U+0020` is a space a reader can account for. A no-break space, a narrow no-break space
    // and an ideographic space all draw as one and are not one.
    if raw.chars().any(|character| character.is_whitespace() && character != ' ') {
        return true;
    }
    raw.contains("  ")
}

/// Delegates to [`DimensionValue::parse`]: one constructor is the source of truth, and
/// `serde(try_from)` above is what makes this the deserialization path.
impl TryFrom<String> for DimensionValue {
    type Error = InvalidDimensionValue;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(raw)
    }
}

impl core::fmt::Display for DimensionValue {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The longest description, in bytes.
///
/// **The same number as [`crate::knowledge::MAX_NOTE_BODY_BYTES`], because it is the same
/// measurement.** The longest prose body in this repository's example catalog is 3513 bytes over 51
/// lines, and that document is a metric description - `revenue_per_churned_subscription.md` - so the
/// note-body cap was already chosen against the longest description anybody here has written. Two
/// numbers derived from one measurement would be two numbers that drift, and [`crate::text`] exists
/// because exactly that happened once already to a load-bearing refusal.
///
/// They are two constants rather than one because [`crate::knowledge`] depends on [`super`] and not
/// the other way round: a description is part of what a catalog DEFINES, and the knowledge layer is
/// checked against it. So the check that they agree is a test rather than a comment asking the next
/// author to update both - `super::tests` asserts the equality, and it fails whichever is edited
/// alone.
pub const MAX_DESCRIPTION_BYTES: usize = 4 * 1024;

/// The most lines one description may have.
///
/// Beside the byte cap rather than instead of it, for the reason
/// [`crate::knowledge::MAX_NOTE_LINES`] gives: four thousand newlines are four thousand lines of a
/// rendered prompt and well inside the byte budget. 200 is about four times the 51 lines of the
/// longest description written here.
pub const MAX_DESCRIPTION_LINES: usize = 200;

/// The prose that travels with a definition: what a model, a metric or a dimension means.
///
/// **The channel this type was added for was the last one whose rendering could differ from its
/// content.** A metric description is quoted into the agent-facing prompt by
/// `sutura_app::prompt::quote`, and the rule in this repository is *refuse at load, never alter at
/// render*, because a render that quietly removed a character would make the document differ from the
/// text the definition digest certifies, and would do so with nothing downstream able to tell. Every
/// other body reaching that renderer is a [`crate::knowledge::NoteBody`], which refuses at parse.
/// This one was a `String` built with `String::from` from a markdown document, with no character
/// check, no length check and no emptiness check anywhere on the path - so a description reading
/// `status = 'active'` in every terminal and every diff, saying something else, was reachable.
/// CVE-2021-42574 with the fragment replaced by a paragraph.
///
/// **The rule cuts both ways, which is what the first version of this type got half right.** It
/// refused the code points [`crate::text::is_invisible`] names, which the renderer keeps, and said
/// nothing about the control characters the renderer DROPS - so `refuse at load, never alter at
/// render` held in one direction here and not the other, and the alteration in the other direction
/// was reachable from a CRLF working tree. Both sets are refused now:
/// [`InvalidDescription::ControlCharacter`] names the renderer's set, minus the newline and the tab it
/// keeps, and [`InvalidDescription::InvisibleCharacter`] names [`crate::text`]'s, less the Arabic letter mark. The renderer's own
/// filter stays where it is, because a [`crate::knowledge::NoteBody`] still reaches it and still
/// permits a control character mid-prose.
///
/// **Empty is legal, and that is the current shape rather than a concession.** A definition document
/// with no prose under its frontmatter is a definition with no description; `sutura_app::prompt`
/// renders no quoted block for one and `sutura-cli`'s `metric` command prints no paragraph. Making
/// emptiness a refusal would fail catalogs that load today, for a field whose absence is already
/// handled at every reader. That is the one place this differs from
/// [`crate::knowledge::NoteBody`], where a body is the reason a note exists at all and nothing is a
/// heading over blank space.
///
/// Multi-line, also unlike a [`crate::knowledge::Phrase`]: a description is a markdown block and its
/// paragraph breaks are the author's, so the caps are bytes and lines the way a note body's are.
/// Leading and trailing whitespace is trimmed, because a document body arrives with the newline that
/// followed its frontmatter and the one before end of file, and neither is content.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct Description(String);

/// Why a description was rejected.
///
/// **No `Empty` variant**, for the reason [`Description`] gives: a definition with no prose is a
/// definition this repository already ships and every reader already handles.
///
/// The lengths are reported without the offending text, which is [`InvalidNoteBody`]'s decision and
/// its argument applies unchanged: four kilobytes of prose named in an error message is not a
/// message. The invisible-character variant reports the code alone for the same reason - the path
/// and the code are what a `grep` needs, and `sutura_catalog_local` supplies the path.
///
/// [`InvalidNoteBody`]: crate::knowledge::InvalidNoteBody
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidDescription {
    /// A control character other than a newline or a tab, anywhere in the prose.
    ///
    /// **The half of the promise that was missing.** `sutura_app::prompt::quote` DROPS every control
    /// character except those two, so a description carrying one rendered into the agent-facing
    /// prompt as something other than the text on disk - the alteration at render this module's rule
    /// exists to forbid, at the one field that had no character check reaching that renderer. A
    /// newline and a tab are content in a markdown block and are what the renderer keeps, so they are
    /// what this permits.
    ///
    /// **A carriage return is refused with the rest, and that is the reachable case rather than the
    /// theoretical one.** `sutura_catalog_local`'s frontmatter reader strips `\r` at the fence lines
    /// alone, and `cargo xtask line-endings` sees tracked files only - so a CRLF working tree, a
    /// document pasted from a Windows editor, or a catalog directory an operator mounted from one
    /// gives every description a `\r` at the end of every line, invisible in every diff and dropped
    /// by the renderer. Refusing it names the file; normalising it would be this crate altering
    /// authored text, which is the thing the digest is taken over.
    ///
    /// Reported as a code rather than with the prose, for the reason the length variants below give,
    /// and for the reason [`InvalidDimensionValue::InvisibleCharacter`] gives: an author cannot find
    /// the character by looking at the file.
    #[error(
        "a description may not contain the control character {code:#06x}; a newline and a tab are the only ones a description may hold"
    )]
    ControlCharacter { code: u32 },
    /// One of the code points [`crate::text::is_invisible`] names, anywhere in the prose, except the
    /// Arabic letter mark.
    ///
    /// The whole reason this type exists. It is not folded into a length or an emptiness check
    /// because it cannot be: `char::is_control` is false for every one of these code points, so a
    /// description made of ordinary sentences with one soft hyphen or one right-to-left override in
    /// the middle passes every other check there is and renders as a paragraph that reads correctly
    /// and is not what it says.
    #[error("a description may not contain the invisible or direction-changing character {code:#06x}")]
    InvisibleCharacter { code: u32 },
    /// Over [`MAX_DESCRIPTION_BYTES`]. The catalog does not load; the prose is not shortened.
    #[error("a description may be at most {limit} bytes, this one has {len}")]
    TooLong { len: usize, limit: usize },
    /// Over [`MAX_DESCRIPTION_LINES`].
    #[error("a description may be at most {limit} lines, this one has {len}")]
    TooManyLines { len: usize, limit: usize },
}

impl Description {
    /// Parses a description, refusing prose that cannot be read as what it says.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidDescription> {
        let trimmed = raw.as_ref().trim();
        // First, and before the invisible set, for the reason `DimensionValue::parse` gives: a
        // control character is the more accurate thing to name when a description holds both, and a
        // carriage return reported as an odd invisible code point would send its author looking for
        // something exotic rather than at their editor's line endings. `\n` and `\t` are exempt
        // because they are content in a markdown block and are the two the renderer keeps - the set
        // refused here is exactly the set `sutura_app::prompt::quote` would otherwise remove.
        if let Some(offending) = first_altered_control(trimmed) {
            return Err(InvalidDescription::ControlCharacter {
                code: u32::from(offending),
            });
        }
        if let Some(offending) = first_invisible_in_prose(trimmed) {
            return Err(InvalidDescription::InvisibleCharacter {
                code: u32::from(offending),
            });
        }
        if trimmed.len() > MAX_DESCRIPTION_BYTES {
            return Err(InvalidDescription::TooLong {
                len: trimmed.len(),
                limit: MAX_DESCRIPTION_BYTES,
            });
        }
        let lines = trimmed.lines().count();
        if lines > MAX_DESCRIPTION_LINES {
            return Err(InvalidDescription::TooManyLines {
                len: lines,
                limit: MAX_DESCRIPTION_LINES,
            });
        }
        Ok(Self(String::from(trimmed)))
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// No description at all.
///
/// **Not a second constructor around the checks**, which is the thing a `Default` on a parsed newtype
/// usually is: the empty string is what [`Description::parse`] returns for a document with no prose
/// under its frontmatter, so this is one of `parse`'s own outputs rather than a way past it. It
/// exists because `values`-style optionality is spelled `#[serde(default)]` in the catalog format -
/// a dimension may omit `description:` - and because a test bundle that has no prose to give should
/// say so rather than parsing an empty string it wrote itself.
impl Default for Description {
    fn default() -> Self {
        Self(String::new())
    }
}

impl TryFrom<String> for Description {
    type Error = InvalidDescription;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(raw)
    }
}

#[cfg(test)]
mod tests;
