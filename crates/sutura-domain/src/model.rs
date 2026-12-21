//! The vocabulary a semantic model is written in: the names it uses, and the closed sets it
//! chooses from.
//!
//! Every name here ends up inside a quoted identifier in generated SQL, and every aggregate and
//! grain ends up as a keyword the generator emits. So the parsing is deliberately narrow: a value
//! that would need escaping, or that names an operation we cannot spell, must not exist to be
//! passed to the generator in the first place.
//!
//! **There is no free-text expression type in this module, and that is the point.** A measure is an
//! aggregate over a column, never the string `sum(amount)`; a relationship is a pair of columns,
//! never the string `a.x = b.y`. `docs/adr/0001-first-party-semantic-models.md` argues why: a string
//! field is an escape hatch, and an escape hatch on the query path is the thing being defended
//! against.

mod answer_label;
mod exclusion;
mod object_key;
mod qualified;
mod table_location;

pub use answer_label::{AnswerLabel, InvalidAnswerLabel};
pub use exclusion::{ApiNamePattern, DEFAULT_EXCLUSION, InvalidApiNamePattern, ObjectTypeExclusions};
pub use object_key::{InvalidObjectKey, ObjectKey};
pub use qualified::{
    DatasetName, InvalidQualifiedTable, ObjectPath, ProjectName, Qualification, QualifiedTable, ResourceId, TableQualifier,
    fitted,
};
pub use table_location::{
    ExecutableModelTable, MAX_METADATA_COLUMN_LEN, MAX_METADATA_NAME_LEN, MetadataColumn, MetadataColumnName, MetadataName,
    MetadataNameError, ModelTable, NonExecutableModelTable,
};

/// Whether a data system tells two identifiers in one statement apart by case.
///
/// **The vocabulary lives here and the declaration lives on `sutura_sql::Dialect`**, which is the
/// shape [`Qualification`] already has and for the same reason: the domain names what the difference
/// IS, a target answers for itself, and a comparison decides. One type rather than two so the two can
/// be compared.
///
/// # What it covers, and it is more than the word "alias" suggests
///
/// Three resolutions in a generated statement read an identifier back, and a target that folds case
/// folds all three:
///
/// - the identifier a column is qualified by - `orders` in `orders.amount_cents`, which is the
///   IMPLICIT alias `FROM a.b.orders` gives the table;
/// - the alias a projected column is labelled with, which `GoogleSQL` resolves ahead of a table of
///   the same spelling - the wrong-answer report behind
///   [`LabelShadowsTable`](crate::catalog::InconsistentDefinitions::LabelShadowsTable);
/// - the name of a result column, which is what makes two labels one column rather than two.
///
/// # Why the catalog and the plan both compare under [`Self::COARSEST`]
///
/// A bundle is dialect-agnostic: the same definitions are served against whichever target a
/// deployment opened, and nothing at load knows which. So the identity two identifiers are compared
/// under has to be the coarsest any target uses, and refusing a pair that one target would have told
/// apart costs a catalog author a rename - while accepting a pair the *serving* target folds is a
/// wrong number under a certified name. That asymmetry is the whole argument, and it is the same one
/// `check_labels_against_table` already makes for refusing the whole cross product.
///
/// # The mechanism, and what it is not
///
/// `sutura_sql::Dialect::identifier_case` is an exhaustive match, so a fifth target cannot compile
/// without answering; and a test there asserts every declared value is no coarser than
/// [`Self::COARSEST`], so a variant added below that folds MORE than ASCII case - Unicode folding,
/// say - fails that assertion instead of silently invalidating the comparison the catalog makes.
///
/// **A declaration in the `Sensitive` direction cannot make a bundle unsafe**, and that is worth
/// stating because two of the four are not measured here: the catalog and the plan compare under
/// `COARSEST` whatever a dialect declares, so the declaration's only consumer is that assertion.
/// What it buys is that the assumption is written down per target rather than asserted once in prose.
///
/// **The variant order is load-bearing and is asserted rather than assumed.** The derived [`Ord`] on
/// an enum is declaration order, so `Sensitive < InsensitiveAscii` is what makes
/// `dialect.identifier_case() <= IdentifierCase::COARSEST` mean *folds at most as much as*.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentifierCase {
    /// Two identifiers differing only in case name two different things.
    Sensitive,
    /// Two identifiers differing only in ASCII case name one thing.
    InsensitiveAscii,
}

impl IdentifierCase {
    /// The coarsest rule any target this workspace renders for applies, and therefore the identity a
    /// catalog and a plan are checked under. See the type's own note for the argument.
    pub const COARSEST: Self = Self::InsensitiveAscii;

    /// Do these two identifiers name one thing under this rule?
    ///
    /// ASCII rather than Unicode folding, deliberately and for the reason `Phrase::parse` gives for
    /// the same choice: there is no NFC/NFD anywhere in this workspace, so a decomposed spelling and
    /// a homoglyph are each a second identifier - and `parse_identifier` admits neither, because it
    /// accepts `[A-Za-z0-9_]` and nothing else. So on the values this type is ever handed, ASCII
    /// folding IS full folding.
    #[inline]
    #[must_use]
    pub fn names_one_thing(self, left: &str, right: &str) -> bool {
        match self {
            Self::Sensitive => left == right,
            Self::InsensitiveAscii => left.eq_ignore_ascii_case(right),
        }
    }

    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sensitive => "sensitive",
            Self::InsensitiveAscii => "insensitive_ascii",
        }
    }
}

impl core::fmt::Display for IdentifierCase {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The longest identifier we accept.
///
/// 63 is the tightest limit among the data systems we target, and it is a *silent* limit there:
/// a longer name is truncated rather than rejected, which turns "the column does not exist" into
/// "the query read a different column". Rejecting here is the only place that failure is visible.
///
/// **`pub`, not crate-private** - `sutura_app::catalog_budget` reserves worst-case bytes for an
/// omitted name's entry before it fills a listing's metrics/models pool, and a second,
/// hand-copied limit would drift from this one silently. One constant, read from where names are
/// parsed.
pub const MAX_IDENTIFIER_LEN: usize = 63;

/// A bound source's identifier-length rule. Sources without a verified larger limit use the
/// conservative 63-unit rule already used by the ordinary parsers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentifierDialect {
    /// PostgreSQL measures its identifier limit in bytes.
    Postgres,
    /// `GoogleSQL` permits 300-character column names and 1,024-character dataset and table names.
    BigQuery,
    /// Oracle 12.2+ permits 128-byte identifier names under the extended identifier setting.
    Oracle,
    /// Keep the existing conservative 63-byte/character limits.
    Conservative,
}

impl IdentifierDialect {
    /// Maximum table path part length and whether it is measured in bytes.
    #[must_use]
    pub const fn table_limit(self) -> (usize, bool) {
        match self {
            Self::Postgres | Self::Conservative => (63, true),
            Self::Oracle => (128, true),
            Self::BigQuery => (1024, false),
        }
    }

    /// Maximum column name length and whether it is measured in bytes.
    #[must_use]
    pub const fn column_limit(self) -> (usize, bool) {
        match self {
            Self::Postgres => (63, true),
            Self::Oracle => (128, true),
            Self::Conservative => (63, false),
            Self::BigQuery => (300, false),
        }
    }
}

/// Why a name was rejected.
///
/// **No variant carries the rejected input, and that is a control rather than a style choice.**
/// This is a leaf error raised by one parser that cannot know who reads it, and both transports
/// render a malformed question by walking its whole cause chain into a message the caller gets
/// back - an RFC 7807 `detail` on the HTTP surface, `invalid_params` in an agent's context on the
/// agent one. An input echoed here is therefore an input reflected there, and the character set
/// that rejected it is no bound on it: `parse_name` checks the character set BEFORE the length,
/// so the two variants a non-name reaches admit any byte at any length, and [`Self::TooLong`] held
/// the whole of an input it had measured only against the limit that input broke.
///
/// What each variant carries is the diagnosis and not the evidence - which rule was broken, the one
/// offending character, the measured length against the limit. A reader who needs the input names it
/// themselves, and every wrapper of this error over text that did not ship inside this repository
/// already does, because a wrapper knows whose text it holds and this parser does not:
/// `RdbmsError::ColumnName` names the column it read from a dictionary, and
/// [`crate::question::MalformedQuestion`] names the request field and deliberately not its value.
/// Three wrappers over text that DID ship inside this repository carry neither, because whoever
/// reads one already has the file: `PostgresError::InvalidColumnName`'s CSV fixture,
/// `FixtureNotUsable::Header`'s `BigQuery` fixture, and `sutura-conformance`'s `FixtureError::Names`.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidIdentifier {
    /// Empty or whitespace-only. An unnamed column is a modelling mistake, not a wildcard.
    #[error("a name must not be empty")]
    Empty,
    /// Starts with something other than a letter or underscore. A leading digit is legal in some
    /// dialects and not others, so accepting it would make a model portable by luck.
    #[error("a name must start with a letter or underscore, and this one starts with {first:?}")]
    BadFirstCharacter { first: char },
    /// Contains a character that is not `[A-Za-z0-9_]`. `offending` is the first one, which is the
    /// one worth reporting: a message naming all of them tells the reader less.
    #[error("a name may contain only letters, digits and underscore, and this one contains {offending:?}")]
    IllegalCharacter { offending: char },
    /// Longer than a target data system will keep. The limit is 63 characters, the tightest among
    /// the data systems targeted here.
    #[error("a name may be at most {limit} characters, and this one has {len}")]
    TooLong { len: usize, limit: usize },
    /// Ends in a hyphen.
    ///
    /// **Only [`Hyphens::Allowed`] can produce this**, and there is exactly one name shape in this
    /// domain that admits a hyphen at all - see [`ProjectName`]. Under [`Hyphens::Rejected`] a
    /// hyphen anywhere is an [`Self::IllegalCharacter`], so this variant is unreachable for the
    /// seven ordinary identifier types.
    ///
    /// Its own variant rather than folded into `IllegalCharacter`, because the offending character
    /// is legal *elsewhere in the same name*: reporting `-` as illegal in `my-project-` would be a
    /// message the parse of `my-project` contradicts.
    #[error("a name must not end in a hyphen, and this one does")]
    TrailingHyphen,
    /// Contains a quote character, `.`, `\`, a control character, or a code point in the named
    /// `FORBIDDEN_COLUMN_RANGES` table plus control characters (a byte-order mark, a zero-width
    /// space, a bidi control, and similar invisible or direction-changing code points).
    ///
    /// **Only [`ColumnName`] can produce this.** Every one of these would let a quoted
    /// identifier stop being one, split a qualified path, or render invisibly in a way a
    /// reviewer cannot see. The way out is renaming the column at the source; no alias is
    /// accepted, for the reason [`ColumnName`]'s own doc comment gives.
    #[error("a column name must not contain {offending:?} - rename the column at the source")]
    ForbiddenColumnCharacter { offending: char },
    /// Starts or ends with whitespace.
    ///
    /// **Only [`ColumnName`] can produce this.** Every other identifier type trims surrounding
    /// whitespace before parsing; a column name does not, because silently trimming would
    /// rename a column whose source system put the space there. Whitespace elsewhere in the
    /// name is still admitted - `Zip Code` is a legal column name.
    #[error("a column name must not start or end with whitespace, and this one does")]
    SurroundingWhitespace,
}

/// Whether a hyphen is a character this name may contain.
///
/// **A parameter rather than a second parser, for the reason [`identifier_newtype`] gives:** the
/// names in this module are used interchangeably by the resolver, so two parsers would be two places
/// for the answer to differ. One body, one flag, one error enum.
///
/// **What this flag may NOT be widened to admit, because two golden claims rest on it.** The corpus
/// assertions in `sutura-app` strip quoted spans out of a statement with a single toggle, and that is
/// sound only because no name can contain `"`, `'` or `` ` ``. A hyphen is none of those, so
/// admitting one leaves the argument intact - and that is the *whole* licence this flag has. A
/// variant admitting a quote character, a dot or whitespace would silently invalidate the stripping
/// rather than fail a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hyphens {
    /// `[A-Za-z_][A-Za-z0-9_]*`. Every identifier a model, a metric or a column is named with.
    Rejected,
    /// `[A-Za-z_][A-Za-z0-9_-]*`, not ending in `-`. The one shape that needs it is a cloud project
    /// id, which is where a table's topmost qualifier comes from.
    Allowed,
}

impl Hyphens {
    /// Is this character one this policy admits after the first?
    #[inline]
    const fn admits(self, character: char) -> bool {
        match self {
            Self::Rejected => character.is_ascii_alphanumeric() || character == '_',
            Self::Allowed => character.is_ascii_alphanumeric() || character == '_' || character == '-',
        }
    }
}

/// Parses one identifier, rejecting anything that is not one.
///
/// **Case is preserved, deliberately.** The generator always quotes identifiers, and a quoted
/// identifier is case-sensitive in every dialect we target. Normalising to lower case here would
/// make `"orderdate"` the name we emit for a column the table calls `OrderDate`, which fails at the
/// data system with a message about a column that does not exist. This is the opposite of
/// [`crate::definitions::DefinitionDigest`], where normalising is right because the value is a hash
/// rather than a reference to something else.
///
/// `pub(crate)` rather than private because [`identifier_newtype`] is used from
/// [`crate::knowledge`] as well as from here, and a macro's body resolves its names where it is
/// expanded. The alternative was a second copy of this parser in the other module, which is the one
/// thing the macro exists to prevent.
pub(crate) fn parse_identifier(raw: &str) -> Result<String, InvalidIdentifier> {
    parse_name(raw, Hyphens::Rejected)
}

/// Parses one name under a hyphen policy.
///
/// The body [`parse_identifier`] delegates to, and the only other caller is [`ProjectName`]. See
/// [`Hyphens`] for what the flag is licensed to widen and what it is not.
pub(crate) fn parse_name(raw: &str, hyphens: Hyphens) -> Result<String, InvalidIdentifier> {
    parse_name_limited(raw, hyphens, MAX_IDENTIFIER_LEN)
}

pub(crate) fn parse_name_limited(raw: &str, hyphens: Hyphens, limit: usize) -> Result<String, InvalidIdentifier> {
    let trimmed = raw.trim();
    let Some(first) = trimmed.chars().next() else {
        return Err(InvalidIdentifier::Empty);
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err(InvalidIdentifier::BadFirstCharacter { first });
    }
    if let Some(offending) = trimmed.chars().find(|c| !hyphens.admits(*c)) {
        return Err(InvalidIdentifier::IllegalCharacter { offending });
    }
    // After the character set, because a hyphen at the end of something that is not a name at all is
    // the less useful thing to report. Unreachable under `Hyphens::Rejected`, where the check above
    // has already refused every hyphen.
    if trimmed.ends_with('-') {
        return Err(InvalidIdentifier::TrailingHyphen);
    }
    // Every character is ASCII by now, so byte length is character length.
    if trimmed.len() > limit {
        return Err(InvalidIdentifier::TooLong {
            len: trimmed.len(),
            limit,
        });
    }
    Ok(String::from(trimmed))
}

/// Declares one identifier newtype over [`parse_identifier`].
///
/// A macro rather than five hand-written copies, and not only to save lines: the five names are
/// used interchangeably by the resolver, so any drift between their parsers would be a bug that
/// only shows up for one of them. One implementation cannot drift from itself.
///
/// **Every name inside the expansion is `$crate`-qualified, which is what lets it be used outside
/// this module.** `crate::knowledge::NoteName` is declared with it, and a `macro_rules!` body
/// resolves item names at the EXPANSION site rather than at the definition site - so an unqualified
/// `parse_identifier` there would have been a second parser to keep in step, which is the drift this
/// macro exists to make impossible.
macro_rules! identifier_newtype {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        ///
        /// Construct it with `parse`. There is no other way in: the field is private and
        /// `Deserialize` is routed through the same constructor, so a value that is not a legal
        /// identifier does not exist to be passed anywhere.
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
        // Without this the derived `Deserialize` writes straight into the private field, and the
        // one path that carries a catalog file bypasses every check above.
        #[serde(try_from = "String")]
        pub struct $name(String);

        impl $name {
            /// Parses a name, rejecting anything that is not one.
            pub fn parse(raw: impl AsRef<str>) -> Result<Self, $crate::model::InvalidIdentifier> {
                $crate::model::parse_identifier(raw.as_ref()).map(Self)
            }

            #[inline]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        /// Delegates to `parse` rather than repeating it: `serde(try_from)` above is what makes
        /// this the deserialization path, and one constructor stays the source of truth.
        impl TryFrom<String> for $name {
            type Error = $crate::model::InvalidIdentifier;

            fn try_from(raw: String) -> Result<Self, Self::Error> {
                Self::parse(raw)
            }
        }

        impl core::fmt::Display for $name {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

// Path-based, so `crate::knowledge` can `use` it. `#[macro_export]` would put it on the crate root
// and in the public API, which is a wider surface than one sibling module needs.
pub(crate) use identifier_newtype;

identifier_newtype! {
    /// The name of a model: one physical table plus what we know about it.
    ModelName
}

impl TableName {
    /// Parses a physical table name under the source dialect selected by a bound catalog.
    pub fn parse_for_dialect(raw: impl AsRef<str>, dialect: IdentifierDialect) -> Result<Self, InvalidIdentifier> {
        if dialect == IdentifierDialect::Conservative {
            return Self::parse(raw);
        }
        let (limit, _) = dialect.table_limit();
        parse_name_limited(raw.as_ref(), Hyphens::Rejected, limit).map(Self)
    }
}

identifier_newtype! {
    /// The name of a physical table, as the data system knows it.
    TableName
}

/// The name of a column on a physical table.
///
/// **Wider grammar than the other identifier types in this module.** Every other name here is
/// picked by a catalog author,
/// who can pick one that fits [`parse_identifier`]'s grammar. A column name is picked by the
/// source system, and real sources name columns `Zip Code`, `Monthly Charges`, or just `16630`.
/// Refusing those as `invalid_column` leaves no way out short of renaming the column at the
/// source, which was the whole bug report.
///
/// So `ColumnName` is declared by hand rather than through [`identifier_newtype`], over
/// [`parse_column_name`] rather than [`parse_identifier`]: a non-empty, length-bounded run of
/// characters, admitting a space, a leading digit or a Unicode letter, and refusing `"`, `'`,
/// `` ` ``, `\`, a control character, and the Unicode line/paragraph/format categories (as
/// [`InvalidIdentifier::ForbiddenColumnCharacter`]). `sutura_sql` quotes every identifier
/// unconditionally (`always_quote_identifiers` in `sutura_sql::generate`), so a value that
/// passes this parser is safe to interpolate inside any of this workspace's quoting styles
/// without escaping, and renders as something a reviewer reading the statement can actually see.
///
/// **`.` is refused too, under the same variant, for an unrelated reason: it is not unsafe, it
/// is ambiguous.** [`crate::model::qualified`] splits a qualified path on `.`, so a bare column
/// name containing one would read back as two segments instead of one name, and the source
/// systems this crate targets do not use it in a column name either (`BigQuery` refuses it
/// outright). Both groups exist for the same reason: to keep a `ColumnName` safe to place
/// somewhere else - inside a quoted identifier, or inside a qualified path - without that
/// something else having to parse it first.
///
/// **Leading or trailing whitespace is refused too, as [`InvalidIdentifier::SurroundingWhitespace`],
/// but not trimmed.** Trimming would rename a column by removing part of the name the source
/// system gave it; a space in the middle of the name, as in `Zip Code`, is unaffected.
///
/// **The way out for a refused column is renaming it at the source - no alias is offered.** A
/// catalog-config rename map would be a second name to keep in step with the first, and
/// `sutura-app`'s golden-corpus assertions strip a quoted span out of a generated statement with
/// one toggle that is sound only because no identifier can contain a quote character; an alias
/// that admitted one would invalidate that stripping silently rather than fail a test.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct ColumnName(String);

impl ColumnName {
    /// Parses a column name, rejecting anything that is not one. See the type's own doc comment
    /// for the grammar and why it is wider than [`parse_identifier`]'s.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidIdentifier> {
        parse_column_name(raw.as_ref()).map(Self)
    }

    /// Parses a column using the limit declared by the source this catalog binds to.
    pub fn parse_for_dialect(raw: impl AsRef<str>, dialect: IdentifierDialect) -> Result<Self, InvalidIdentifier> {
        if dialect == IdentifierDialect::Conservative {
            return Self::parse(raw);
        }
        let raw = raw.as_ref();
        let (limit, bytes) = dialect.column_limit();
        parse_column_name_limited(raw, limit, bytes).map(Self)
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ColumnName {
    type Error = InvalidIdentifier;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(raw)
    }
}

impl core::fmt::Display for ColumnName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Parses one column name under the wider grammar [`ColumnName`] alone admits. See its doc
/// comment for the grammar and the reasoning.
pub(crate) fn parse_column_name(raw: &str) -> Result<String, InvalidIdentifier> {
    parse_column_name_limited(raw, MAX_IDENTIFIER_LEN, false)
}

pub(crate) fn parse_column_name_limited(raw: &str, limit: usize, bytes: bool) -> Result<String, InvalidIdentifier> {
    // Not trimmed, unlike `parse_name`: see `SurroundingWhitespace`. A name that is empty once
    // trimmed (including an all-whitespace one) is still reported as `Empty`, the more useful of
    // the two for a caller who passed nothing at all.
    if raw.trim().is_empty() {
        return Err(InvalidIdentifier::Empty);
    }
    if raw.starts_with(char::is_whitespace) || raw.ends_with(char::is_whitespace) {
        return Err(InvalidIdentifier::SurroundingWhitespace);
    }
    if let Some(offending) = raw.chars().find(|c| is_forbidden_column_character(*c)) {
        return Err(InvalidIdentifier::ForbiddenColumnCharacter { offending });
    }
    // Character count, not byte length: unlike `parse_identifier`'s output, this one is not
    // necessarily ASCII.
    let len = if bytes { raw.len() } else { raw.chars().count() };
    if len > limit {
        return Err(InvalidIdentifier::TooLong { len, limit });
    }
    Ok(String::from(raw))
}

/// Invisible, direction-changing or otherwise non-printable code points [`parse_column_name`]
/// refuses, beyond what [`char::is_control`] already covers. This is **not** the full Unicode
/// `Cf` (format) or `Zl`/`Zp` (line/paragraph separator) category - it is the specific ranges a
/// reviewer cannot see or whose direction they cannot trust, named explicitly so the refused set
/// is this table, not a category this crate would otherwise have to depend on a Unicode database
/// crate to compute.
const FORBIDDEN_COLUMN_RANGES: &[(char, char)] = &[
    ('\u{00AD}', '\u{00AD}'),   // soft hyphen
    ('\u{061C}', '\u{061C}'),   // Arabic letter mark (bidi)
    ('\u{180E}', '\u{180E}'),   // Mongolian vowel separator
    ('\u{200B}', '\u{200F}'),   // zero-width space/joiners, LTR/RTL marks
    ('\u{2028}', '\u{202E}'),   // line/paragraph separator, bidi embedding/override controls
    ('\u{2060}', '\u{206F}'),   // word joiner, invisible operators, deprecated format characters
    ('\u{FEFF}', '\u{FEFF}'),   // byte-order mark / zero-width no-break space
    ('\u{FFF9}', '\u{FFFB}'),   // interlinear annotation controls
    ('\u{E0000}', '\u{E007F}'), // tag characters
];

/// Whether `character` is one of the invisible or direction-changing code points [`ColumnName`]
/// refuses, which `char::is_control` and `char::is_whitespace` do not all cover.
///
/// Reads the one [`FORBIDDEN_COLUMN_RANGES`] table, public so a parser outside this crate (a urn in
/// a settings file, say) refuses exactly what a column name does rather than holding a copy nothing
/// keeps equal. It
/// includes `U+200C` and `U+200D`, which some scripts and emoji sequences need, and the `U+E0000`
/// tag characters, so text holding one is refused rather than altered.
#[must_use]
pub fn is_hidden_character(character: char) -> bool {
    FORBIDDEN_COLUMN_RANGES
        .iter()
        .any(|&(start, end)| character >= start && character <= end)
}

/// Is this character one [`parse_column_name`] refuses?
///
/// A quote character, `.` and `\` would let a quoted identifier stop being one or be read back
/// as a path separator; a control character or a code point in [`FORBIDDEN_COLUMN_RANGES`]
/// renders invisibly or changes direction, which is unsafe for the same reason a reviewer cannot
/// see it either.
fn is_forbidden_column_character(character: char) -> bool {
    character.is_control()
        || matches!(character, '"' | '\'' | '`' | '.' | '\\')
        || FORBIDDEN_COLUMN_RANGES
            .iter()
            .any(|&(start, end)| character >= start && character <= end)
}

identifier_newtype! {
    /// The name of a metric: something somebody certified, such as revenue or active subscribers.
    MetricName
}

identifier_newtype! {
    /// The name of a dimension a metric declares it can be broken down by.
    DimensionName
}

identifier_newtype! {
    /// The name of a declared relationship between two models.
    RelationshipName
}

identifier_newtype! {
    /// The name of a data system a model's table lives in.
    ///
    /// A plan resolves to exactly one of these, so it is the value that decides whether a question
    /// is answerable at all rather than a routing hint.
    SourceName
}

identifier_newtype! {
    /// A portable identifier a catalog author restricts a metric's audience to - `docs/adr/0028`.
    /// Not a scope: catalog metadata, not the deployed authorization-server contract.
    AudienceId
}

/// The aggregates a measure may use.
///
/// A closed set, and the reason is the whole of
/// `docs/adr/0001-first-party-semantic-models.md`: an open set would be a string, and a string is
/// SQL somebody wrote. Adding a variant is a visible diff plus a generator arm plus a golden, which
/// is the review it deserves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aggregate {
    Sum,
    Count,
    CountDistinct,
    Avg,
    Min,
    Max,
}

impl Aggregate {
    /// The name this aggregate is written with in a catalog, and in a refusal.
    ///
    /// Not the SQL spelling: how an aggregate is spelled differs per dialect and belongs to the
    /// generator. A domain type that knew the SQL would be a domain type that had opinions about
    /// `ClickHouse`.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sum => "sum",
            Self::Count => "count",
            Self::CountDistinct => "count_distinct",
            Self::Avg => "avg",
            Self::Min => "min",
            Self::Max => "max",
        }
    }
}

impl core::fmt::Display for Aggregate {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The time resolutions an answer may be aggregated to.
///
/// Daily revenue and monthly revenue are the same metric at two grains, not two metrics, which is
/// why this is a parameter of a question rather than part of a metric's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grain {
    Day,
    Week,
    Month,
    Quarter,
    Year,
}

impl Grain {
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Quarter => "quarter",
            Self::Year => "year",
        }
    }
}

impl core::fmt::Display for Grain {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How many rows on each side of a relationship a join may match.
///
/// Recorded because it decides whether a join can change a measure's value. Joining to a
/// `ManyToOne` side cannot duplicate a fact row; joining to a `OneToMany` side can, which turns a
/// `sum` into a different number without any error anywhere. The resolver uses this to refuse
/// rather than to optimise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinType {
    OneToOne,
    ManyToOne,
    OneToMany,
}

impl JoinType {
    /// Can a join along this relationship duplicate rows of the model it starts from?
    ///
    /// A `sum` over duplicated rows is a wrong number that looks like a right one, so the answer
    /// decides a refusal rather than a plan detail.
    #[inline]
    pub const fn may_duplicate_rows(self) -> bool {
        matches!(self, Self::OneToMany)
    }

    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OneToOne => "one_to_one",
            Self::ManyToOne => "many_to_one",
            Self::OneToMany => "one_to_many",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Aggregate, ColumnName, DimensionName, FORBIDDEN_COLUMN_RANGES, Grain, IdentifierDialect, InvalidIdentifier, JoinType,
        MAX_IDENTIFIER_LEN, MetricName, ModelName, RelationshipName, SourceName, TableName,
    };

    #[test]
    fn an_ordinary_name_parses_and_round_trips() {
        let name = ColumnName::parse("order_date").expect("a plain identifier is one");
        assert_eq!(name.as_str(), "order_date");
    }

    #[test]
    fn empty_is_rejected() {
        assert_eq!(ColumnName::parse("").unwrap_err(), InvalidIdentifier::Empty);
        assert_eq!(ColumnName::parse("   ").unwrap_err(), InvalidIdentifier::Empty);
    }

    #[test]
    fn case_is_preserved_because_the_generator_quotes_identifiers() {
        // The bug this prevents: lower-casing here emits `"orderdate"` for a column the table
        // calls `OrderDate`, and a quoted identifier is case-sensitive in every target dialect.
        // The failure arrives from the data system as "column does not exist", far from here.
        let name = ColumnName::parse("OrderDate").expect("mixed case is still an identifier");
        assert_eq!(name.as_str(), "OrderDate");
        assert_ne!(name, ColumnName::parse("orderdate").expect("also an identifier"));
    }

    // `a_quote_is_not_an_identifier` and `a_dot_is_not_part_of_a_name` assert on `ColumnName`,
    // against `InvalidIdentifier::ForbiddenColumnCharacter` rather than `main`'s
    // `IllegalCharacter`: `ColumnName`'s own grammar changed, not the property under test (a
    // quote or a dot is still refused).
    #[test]
    fn a_quote_is_not_an_identifier() {
        // The injection this closes. Every name reaches SQL inside a quoted identifier, so a name
        // that can carry a quote can end the quoting and start being syntax.
        assert_eq!(
            ColumnName::parse("a\"; DROP TABLE t; --").unwrap_err(),
            InvalidIdentifier::ForbiddenColumnCharacter { offending: '"' }
        );
    }

    #[test]
    fn a_dot_is_not_part_of_a_name() {
        // `orders.amount` is two names and a relationship, not one column. Accepting it here
        // would let a caller name a table the model never declared.
        assert_eq!(
            ColumnName::parse("orders.amount").unwrap_err(),
            InvalidIdentifier::ForbiddenColumnCharacter { offending: '.' }
        );
    }

    #[test]
    fn a_column_name_admits_what_a_source_system_names_a_column() {
        // Real sources name columns `Zip Code`, `Monthly Charges`, or just `16630` - none of
        // which the other identifier types admit.
        assert_eq!(
            ColumnName::parse("Zip Code").expect("a space is admitted").as_str(),
            "Zip Code"
        );
        assert_eq!(ColumnName::parse("16630").expect("digits-only is admitted").as_str(), "16630");
        assert_eq!(
            ColumnName::parse("1st_visit").expect("a leading digit is admitted").as_str(),
            "1st_visit"
        );
        assert_eq!(
            ColumnName::parse("na\u{ef}ve_caf\u{e9}")
                .expect("a unicode letter is admitted")
                .as_str(),
            "na\u{ef}ve_caf\u{e9}"
        );
        let long = "a".repeat(73);
        ColumnName::parse(&long).expect_err("the default remains conservative");
        assert_eq!(
            ColumnName::parse_for_dialect(&long, IdentifierDialect::BigQuery)
                .expect("BigQuery admits this column length")
                .as_str(),
            long
        );
        assert_eq!(
            ColumnName::parse_for_dialect(&long, IdentifierDialect::Postgres),
            Err(InvalidIdentifier::TooLong { len: 73, limit: 63 })
        );
        let unicode_bytes = "\u{e9}".repeat(40);
        ColumnName::parse_for_dialect(&unicode_bytes, IdentifierDialect::Postgres)
            .expect_err("PostgreSQL's limit measures bytes rather than Unicode scalar values");
        drop(ColumnName::parse_for_dialect(&unicode_bytes, IdentifierDialect::BigQuery).expect("BigQuery counts characters"));
        drop(ColumnName::parse_for_dialect("a".repeat(300), IdentifierDialect::BigQuery).expect("300 is in bound"));
        assert_eq!(
            ColumnName::parse_for_dialect("a".repeat(301), IdentifierDialect::BigQuery),
            Err(InvalidIdentifier::TooLong { len: 301, limit: 300 })
        );
        drop(ColumnName::parse_for_dialect("a".repeat(128), IdentifierDialect::Oracle).expect("128 is in bound"));
        assert_eq!(
            ColumnName::parse_for_dialect("a".repeat(129), IdentifierDialect::Oracle),
            Err(InvalidIdentifier::TooLong { len: 129, limit: 128 })
        );
    }

    #[test]
    fn a_column_name_still_refuses_what_would_break_its_own_quoting() {
        // The quoting characters, a backslash and a control character stay refused even under
        // the wider grammar: a column name is still placed inside a quoted identifier, so a
        // value that escapes its own quoting is still syntax, not data. `.` is refused too, but
        // for the unrelated reason a qualified path splits on it, not because it is unsafe.
        for (raw, offending) in [
            ("a\"; DROP TABLE t; --", '"'),
            ("a'b", '\''),
            ("a`b", '`'),
            ("a\\b", '\\'),
            ("a\tb", '\t'),
            ("orders.amount", '.'),
        ] {
            assert_eq!(
                ColumnName::parse(raw).unwrap_err(),
                InvalidIdentifier::ForbiddenColumnCharacter { offending },
                "{raw:?} should have been refused for {offending:?}"
            );
        }
    }

    #[test]
    fn a_column_name_refuses_a_unicode_line_or_paragraph_separator() {
        // Neither is `char::is_control`, so without `FORBIDDEN_COLUMN_RANGES` both would pass
        // through as an ordinary letter would.
        assert_eq!(
            ColumnName::parse("a\u{2028}b").unwrap_err(),
            InvalidIdentifier::ForbiddenColumnCharacter { offending: '\u{2028}' },
            "U+2028 LINE SEPARATOR is in FORBIDDEN_COLUMN_RANGES"
        );
        assert_eq!(
            ColumnName::parse("a\u{2029}b").unwrap_err(),
            InvalidIdentifier::ForbiddenColumnCharacter { offending: '\u{2029}' },
            "U+2029 PARAGRAPH SEPARATOR is in FORBIDDEN_COLUMN_RANGES"
        );
    }

    #[test]
    fn a_column_name_refuses_a_unicode_format_character() {
        // Each of these renders invisibly or changes direction, so a reviewer reading a generated
        // statement cannot see what is actually there.
        for offending in [
            '\u{200B}', // zero-width space
            '\u{FEFF}', // byte-order mark / zero-width no-break space
            '\u{202A}', // left-to-right embedding (bidi control)
            '\u{202E}', // right-to-left override (bidi control)
            '\u{2066}', // left-to-right isolate (bidi control)
            '\u{2069}', // pop directional isolate (bidi control)
        ] {
            assert_eq!(
                ColumnName::parse(format!("a{offending}b")).unwrap_err(),
                InvalidIdentifier::ForbiddenColumnCharacter { offending },
                "{offending:?} is in FORBIDDEN_COLUMN_RANGES"
            );
        }
    }

    #[test]
    fn every_forbidden_column_range_is_refused_at_both_ends() {
        // Table-driven over `FORBIDDEN_COLUMN_RANGES` itself, rather than a few hand-picked code
        // points, so deleting a row - not just mistyping one - reddens this test.
        for &(start, end) in FORBIDDEN_COLUMN_RANGES {
            for offending in <[char; 2]>::from((start, end)) {
                assert_eq!(
                    ColumnName::parse(format!("a{offending}b")).unwrap_err(),
                    InvalidIdentifier::ForbiddenColumnCharacter { offending },
                    "{offending:?} (U+{:04X}) is the start or end of a FORBIDDEN_COLUMN_RANGES row",
                    offending as u32
                );
            }
        }
    }

    #[test]
    fn a_column_name_refuses_surrounding_whitespace_without_trimming_it() {
        // Unlike `parse_name`, trimming would silently rename a column by dropping part of what
        // the source system actually calls it. A space in the middle is unaffected - see
        // `a_column_name_admits_what_a_source_system_names_a_column`.
        assert_eq!(
            ColumnName::parse(" Zip Code").unwrap_err(),
            InvalidIdentifier::SurroundingWhitespace
        );
        assert_eq!(
            ColumnName::parse("Zip Code ").unwrap_err(),
            InvalidIdentifier::SurroundingWhitespace
        );
        assert_eq!(
            ColumnName::parse("\tZip Code\n").unwrap_err(),
            InvalidIdentifier::SurroundingWhitespace
        );
    }

    #[test]
    fn a_leading_digit_is_rejected() {
        // Legal in ClickHouse, not in Postgres. Accepting it makes a model portable by luck.
        assert_eq!(
            ModelName::parse("1st_orders").unwrap_err(),
            InvalidIdentifier::BadFirstCharacter { first: '1' }
        );
    }

    #[test]
    fn a_name_longer_than_a_target_will_keep_is_rejected() {
        // Postgres truncates at 63 rather than failing, so an over-long name silently becomes a
        // different name. This is the only place that is visible.
        let long = "a".repeat(MAX_IDENTIFIER_LEN + 1);
        assert_eq!(
            MetricName::parse(&long).unwrap_err(),
            InvalidIdentifier::TooLong {
                len: long.len(),
                limit: MAX_IDENTIFIER_LEN
            }
        );
        drop(MetricName::parse("a".repeat(MAX_IDENTIFIER_LEN)).expect("exactly the limit is fine"));
    }

    #[test]
    fn surrounding_whitespace_is_not_part_of_a_name() {
        let name = MetricName::parse("  revenue\n").expect("a trimmed identifier is one");
        assert_eq!(name.as_str(), "revenue");
    }

    /// Deserialize through the domain-side shape rather than through a YAML parser.
    ///
    /// NOT because the boundary gate forbids a format crate - `serde_json` is allowlisted and
    /// present. Because of scope: this asserts the serde wiring, and what the ON-DISK format
    /// accepts is asserted where that format lives, in `sutura-catalog-local`.
    fn deserialize_column(raw: &str) -> Result<ColumnName, serde::de::value::Error> {
        use serde::Deserialize as _;
        use serde::de::IntoDeserializer as _;

        ColumnName::deserialize(String::from(raw).into_deserializer())
    }

    #[test]
    fn deserialization_goes_through_the_constructor() {
        // The hole a derived `Deserialize` leaves open, and the one that matters most here: a
        // catalog file is exactly the untrusted input this type exists to parse.
        drop(deserialize_column("a\"b").expect_err("a quote must not deserialize into a name"));
        drop(deserialize_column("").expect_err("empty must not deserialize into a name"));
        let name = deserialize_column("region").expect("a real name still deserializes");
        assert_eq!(name.as_str(), "region");
    }

    #[test]
    fn every_identifier_type_shares_one_parser() {
        // The macro exists for this: the resolver treats these names interchangeably, so a parser
        // that differed for one of them would be a bug visible only through that one. `ColumnName`
        // is deliberately not asserted here: it has its own, wider grammar and its own parser,
        // because it is not authored or resolved the same way the other six are.
        let bad = "a b";
        let expected = InvalidIdentifier::IllegalCharacter { offending: ' ' };
        assert_eq!(ModelName::parse(bad).unwrap_err(), expected);
        assert_eq!(TableName::parse(bad).unwrap_err(), expected);
        assert_eq!(MetricName::parse(bad).unwrap_err(), expected);
        assert_eq!(DimensionName::parse(bad).unwrap_err(), expected);
        assert_eq!(RelationshipName::parse(bad).unwrap_err(), expected);
        assert_eq!(SourceName::parse(bad).unwrap_err(), expected);
    }

    #[test]
    fn an_aggregate_name_is_the_catalog_spelling_not_the_sql_one() {
        // If this ever returns `COUNT(DISTINCT ...)` the domain has started to know about SQL, and
        // the boundary gate cannot see that happen.
        assert_eq!(Aggregate::CountDistinct.as_str(), "count_distinct");
        assert_eq!(Aggregate::Sum.to_string(), "sum");
    }

    #[test]
    fn every_grain_spells_itself_the_way_a_catalog_writes_it() {
        // Every variant, not a sample, because the CRAP gate found this function at 0% coverage
        // from this crate's own tests: it is called only by the dialect renderers a crate away, so
        // a per-crate coverage run cannot see them. That is a real gap rather than an artefact.
        // These five strings are what a `grains:` list in a catalog document contains, and what a
        // refusal names when a question asks for a grain a metric never declared - so a typo here
        // is a document that stops loading and a refusal that names something nobody wrote.
        assert_eq!(Grain::Day.as_str(), "day");
        assert_eq!(Grain::Week.as_str(), "week");
        assert_eq!(Grain::Month.as_str(), "month");
        assert_eq!(Grain::Quarter.as_str(), "quarter");
        assert_eq!(Grain::Year.as_str(), "year");
        // `Display` delegates, and asserting it separately is what keeps the two from drifting
        // if somebody writes a second spelling into the formatter.
        assert_eq!(Grain::Quarter.to_string(), "quarter");
    }

    #[test]
    fn grains_are_ordered_coarsest_last() {
        // The resolver compares grains, so the derived `Ord` has to mean something. Day is finer
        // than year, and a reordering of the variants would silently invert every comparison.
        assert!(Grain::Day < Grain::Month);
        assert!(Grain::Month < Grain::Year);
    }

    #[test]
    fn only_a_one_to_many_join_can_duplicate_rows() {
        // This is what decides a refusal: a `sum` over rows a join duplicated is a wrong number
        // that raises no error anywhere.
        assert!(JoinType::OneToMany.may_duplicate_rows());
        assert!(!JoinType::ManyToOne.may_duplicate_rows());
        assert!(!JoinType::OneToOne.may_duplicate_rows());
    }
}
