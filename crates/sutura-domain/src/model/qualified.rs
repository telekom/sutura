//! Where a table lives, when that is more than its own name.
//!
//! A multi-project estate names tables outside the one dataset a connection once defaulted to, and
//! the failure mode of not being able to was not a clean refusal: a table of the same name present
//! in the default dataset was read instead, and a plausible number came back under a certified
//! metric with its definition digest unmoved. `docs/adr/0019` is the decision; issue #83 is the report.
//!
//! # This is a COMPOSITION of parsed names, and never a string containing dots
//!
//! **Relaxing [`TableName`] to admit a `.` would have been one line and would have silently
//! invalidated the reasoning two invariants rest on.** `AGENTS.md`'s *no identifier reaches the
//! statement unquoted* and *no value from a question reaches the statement as text* are both asserted
//! over the golden corpus by **stripping quoted spans** with a single toggle, and that stripping is
//! sound only because [`crate::model::parse_identifier`] rejects every character outside
//! `[A-Za-z0-9_]` - so no `"`, `'` or `` ` `` can occur inside a name and the toggle cannot land
//! mid-name. A dotted string would put a whole path where the corpus assertions expect one name, and
//! nothing would have failed.
//!
//! So every part is its own parsed name, stored separately, and the generator quotes **per part**.
//! [`QualifiedTable::parse`] exists for the convenience of whoever writes a catalog document -
//! `table: analytics_prod.sales.orders` - and it is a *splitter in front of the canonical
//! constructor*, not a second parser: it splits on `.` and hands each piece to the name parser it
//! belongs to. Nothing here stores the text it was given.
//!
//! # The one name shape in this workspace that admits a hyphen
//!
//! [`ProjectName`] does, and [`DatasetName`] does not. That asymmetry is not a preference: a
//! `BigQuery` **project id** is lowercase letters, digits and hyphens - the credential this
//! repository's acceptance leg runs under names one with a hyphen in it, which is how the asymmetry
//! was found rather than assumed - while a **dataset id** is letters, digits and underscores only,
//! exactly [`crate::model::parse_identifier`]'s set. [`crate::model::Hyphens`] carries what widening
//! that flag is and is not licensed to do.
//!
//! # One object named with dots: an [`ObjectPath`]
//!
//! A Foundry ontology lists platform-provided object types whose API name is dotted -
//! `com.palantir.system.Evolution` - and that is ONE object's name, not a path to one. It is held as
//! its own shape rather than by loosening any name parser: every segment is still a parsed
//! [`TableName`], the table's local name is the segments joined with `_`, and its
//! [`Qualification::Object`] is deeper than any dialect resolves by comparison, so every dialect
//! refuses it unless the dialect layer renders it itself (`sutura_sql` does, for Foundry only, as one
//! quoted identifier). Its text form is the dotted name in backticks, which no other path can be.
//!
//! **A legacy domain-scoped project - `example.com:project` - is refused rather than supported.** A
//! `:` or a second `.` inside one part is the defect this module exists to prevent, so accepting the
//! spelling that carries them would be reintroducing it in the one place it was designed out.
//!
//! # What this module deliberately does not decide
//!
//! **How deep a qualifier a given data system resolves.** [`Qualification`] is the vocabulary and
//! `sutura_sql::Dialect::qualification` is the declaration, matched exhaustively there so a fifth
//! dialect cannot compile without answering. The domain names the shape; a dialect answers for
//! itself.
//!
//! **Whether reaching two projects is one source or two.** It is **one**: a source is a credential
//! plus a billing project, not a project, and `sutura_semantic::plan` says so where a source count
//! decides between one statement, a split and `PlanNeedsTooManyLookupLegs`. Two projects read by one
//! credential in one statement is a native
//! join the data system pushes down, and routing it through a splitter and a client-side combiner
//! would replace that with something slower which discards the pushdown.

use crate::model::{
    Hyphens, IdentifierDialect, InvalidIdentifier, TableName, identifier_newtype, parse_name, parse_name_limited,
};

identifier_newtype! {
    /// The name of a dataset, or of a schema - the qualifier immediately above a table.
    ///
    /// One type for both words because it is one position in a path. `dataset` is what `BigQuery`
    /// calls it and `schema` is what the standard calls it; a dataset id is letters, digits and
    /// underscore, which is exactly what every other name in this module accepts, so there is nothing
    /// to parameterise.
    DatasetName
}

impl DatasetName {
    /// Parses a physical dataset/schema name under a bound source's identifier rule.
    pub fn parse_for_dialect(raw: impl AsRef<str>, dialect: IdentifierDialect) -> Result<Self, InvalidIdentifier> {
        if dialect == IdentifierDialect::Conservative {
            return Self::parse(raw);
        }
        let (limit, _) = dialect.table_limit();
        parse_name_limited(raw.as_ref(), Hyphens::Rejected, limit).map(Self)
    }
}

/// The name of a project, or of a catalog - the topmost qualifier a table path may carry.
///
/// **Hand-written rather than a seventh [`identifier_newtype`], and the hyphen is the whole reason.**
/// A `BigQuery` project id is `[a-z][a-z0-9-]{4,28}[a-z0-9]`, so a hyphen is not an edge case there,
/// it is the norm - and `parse_identifier` rejects one as an [`InvalidIdentifier::IllegalCharacter`].
/// It still routes through one body: [`parse_name`] under [`Hyphens::Allowed`].
///
/// **Not named `CatalogName`, deliberately.** `catalog` is the standard's word for this position and
/// it is also this workspace's word for the *metadata* catalog - `crate::catalog`, `SemanticCatalog`,
/// a catalog document. A type called `CatalogName` next to those would be read wrongly by every
/// reader once.
///
/// **What it accepts is a union rather than one target's rules, and the reason is stated so nobody
/// reads it as sloppiness.** This one position stands for a `BigQuery` project and for a standard
/// catalog, whose names are ordinary identifiers with uppercase and underscore. Refusing what either
/// target accepts would make a model unauthorable for the other. What a *particular* data system
/// then does with a name it does not recognise is refuse the query by name, loudly, which is the
/// failure this module is not trying to pre-empt. What is NOT a union is the character set: a quote,
/// a dot, a colon and whitespace are refused here, and that is the property the golden stripping
/// rests on.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct ProjectName(String);

impl ProjectName {
    /// Parses a project name, rejecting anything that is not one.
    ///
    /// The canonical constructor. [`TryFrom<String>`] and the `Deserialize` derive both route here.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidIdentifier> {
        parse_name(raw.as_ref(), Hyphens::Allowed).map(Self)
    }

    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ProjectName {
    type Error = InvalidIdentifier;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(raw)
    }
}

impl core::fmt::Display for ProjectName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

/// How much of a path sits above a table.
///
/// Read two ways, and one type rather than two so the two can be **compared**: a
/// [`QualifiedTable`] reports how deep it is, `sutura_sql::Dialect::qualification` declares how deep
/// a data system resolves, and rendering refuses when the first is deeper than the second. Two types
/// would have made that comparison a hand-written match somebody has to keep in step.
///
/// **The variant order is load-bearing and is asserted rather than assumed.** The derived [`Ord`] on
/// an enum is declaration order, so `TableOnly < Dataset < ProjectAndDataset` is what makes
/// `name.qualification() <= dialect.qualification()` mean *shallow enough*. Reordering the
/// declaration would invert every such comparison silently, which is why
/// `deeper_is_greater_because_the_comparison_is_what_decides_a_refusal` exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Qualification {
    /// The table's own name and nothing above it.
    TableOnly,
    /// `dataset.table`, or `schema.table`.
    Dataset,
    /// `project.dataset.table`, or `catalog.schema.table`.
    ProjectAndDataset,
    /// One object whose single name holds dots - an [`ObjectPath`]. Deeper than every dialect's
    /// declaration, so the comparison refuses it everywhere; a dialect that resolves it renders it
    /// before comparing.
    Object,
}

impl Qualification {
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TableOnly => "table_only",
            Self::Dataset => "dataset",
            Self::ProjectAndDataset => "project_and_dataset",
            Self::Object => "object",
        }
    }
}

impl core::fmt::Display for Qualification {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What sits above a table: a dataset, and optionally a project above that.
///
/// **`dataset` is not optional, and that is the shape doing the work.** `project..table` is not a
/// thing any data system names, so a project without a dataset is *unrepresentable* here rather than
/// refused by a check somebody has to remember to run. There is no constructor that takes a project
/// alone and no field a caller could leave out.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TableQualifier {
    /// Above the dataset. Absent for a two-part name.
    project: Option<ProjectName>,
    /// Immediately above the table. Always present - see the type's own note.
    dataset: DatasetName,
}

impl TableQualifier {
    /// A dataset, and optionally a project above it.
    ///
    /// The canonical constructor, and the only one: [`Self::in_dataset`] and [`Self::in_project`] are
    /// spellings of it that read better at a call site than `None` and `Some` do.
    #[inline]
    #[must_use]
    pub const fn new(project: Option<ProjectName>, dataset: DatasetName) -> Self {
        Self { project, dataset }
    }

    /// `dataset.table`.
    #[inline]
    #[must_use]
    pub const fn in_dataset(dataset: DatasetName) -> Self {
        Self::new(None, dataset)
    }

    /// `project.dataset.table`.
    #[inline]
    #[must_use]
    pub const fn in_project(project: ProjectName, dataset: DatasetName) -> Self {
        Self::new(Some(project), dataset)
    }

    #[inline]
    #[must_use]
    pub const fn project(&self) -> Option<&ProjectName> {
        self.project.as_ref()
    }

    #[inline]
    #[must_use]
    pub const fn dataset(&self) -> &DatasetName {
        &self.dataset
    }

    #[inline]
    #[must_use]
    const fn qualification(&self) -> Qualification {
        match self.project {
            None => Qualification::Dataset,
            Some(_) => Qualification::ProjectAndDataset,
        }
    }
}

/// Why a table path was not one.
///
/// One variant per position, each carrying the whole path it came from and the position's own parse
/// failure on the `#[source]` chain - so a refusal says *which part* of
/// `analytics_prod.sales.orders` was wrong as well as why. A single `Part { index }` variant was the
/// alternative and it makes every reader count dots.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidQualifiedTable {
    /// More dots than a path has positions.
    #[error("{value:?} names {parts} parts, and a table path names at most {limit}")]
    TooManyParts { value: String, parts: usize, limit: usize },
    /// The topmost part is not a project name.
    #[error("the project part of {value:?} is not a name")]
    Project {
        value: String,
        #[source]
        cause: InvalidIdentifier,
    },
    /// The middle part is not a dataset name.
    #[error("the dataset part of {value:?} is not a name")]
    Dataset {
        value: String,
        #[source]
        cause: InvalidIdentifier,
    },
    /// The last part is not a table name. Also what an empty path is reported as.
    #[error("the table part of {value:?} is not a name")]
    Table {
        value: String,
        #[source]
        cause: InvalidIdentifier,
    },
    /// A segment of a dotted object name is not a name - empty, or outside the identifier grammar.
    #[error("a segment of the object name {value:?} is not a name")]
    ObjectSegment {
        value: String,
        #[source]
        cause: InvalidIdentifier,
    },
    /// The object name's segments joined with `_`, shortened, are still not a name.
    #[error("the object name {value:?} has no local name: its segments joined with `_` are not a name")]
    ObjectLocalName {
        value: String,
        #[source]
        cause: InvalidIdentifier,
    },
    /// Not `ri.<service>.<instance>.<type>.<locator>` - see [`ResourceId`].
    #[error("{value:?} is not a resource identifier `ri.<service>.<instance>.<type>.<locator>`")]
    ResourceId { value: String },
}

/// One object a data system names as a single name that is not a [`TableName`]: dotted -
/// `com.palantir.system.Evolution` - or longer than a name may be.
///
/// Each segment is in the identifier grammar but for its length, so no segment holds a quote, a
/// slash or a dot of its own, and the text is reconstructed exactly. A name with no dot is one only
/// when it is too long to be a [`TableName`]. See the module header for why this is not a
/// [`TableQualifier`]: nothing above the object is named.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectPath(Vec<String>);

impl ObjectPath {
    /// Parses a dotted name, or a name with no dot that is too long to be a [`TableName`]. `None`
    /// for a name with no dot that fits, which is a [`TableName`]'s to parse.
    ///
    /// # Errors
    ///
    /// [`InvalidQualifiedTable::ObjectSegment`] for an empty segment or one outside the grammar.
    pub fn parse(raw: &str) -> Result<Option<Self>, InvalidQualifiedTable> {
        if !raw.contains('.') && raw.len() <= super::MAX_IDENTIFIER_LEN {
            return Ok(None);
        }
        raw.split('.')
            .map(|segment| {
                // A segment is not trimmed: whitespace inside a name is no part of it.
                if segment.trim() != segment {
                    return Err(InvalidIdentifier::IllegalCharacter { offending: ' ' });
                }
                // The grammar, but not the length: the local name is fitted to the limit instead.
                match super::parse_identifier(segment) {
                    Ok(_) | Err(InvalidIdentifier::TooLong { .. }) => Ok(String::from(segment)),
                    Err(cause) => Err(cause),
                }
            })
            .collect::<Result<Vec<String>, InvalidIdentifier>>()
            .map(|segments| Some(Self(segments)))
            .map_err(|cause| InvalidQualifiedTable::ObjectSegment {
                value: String::from(raw),
                cause,
            })
    }

    /// The name inside the dialect's quotes: the segments joined with `.`.
    #[must_use]
    pub fn dotted(&self) -> String {
        self.0.join(".")
    }

    /// The name everything inside sutura knows the object by: the segments joined with `_`.
    ///
    /// **Shortened by [`fitted`] when that is longer than a name may be**, digesting the whole
    /// dotted name. A name that fits is never shortened, and the same dotted name always gives the
    /// same local name. The local name need not be reversible: the dotted name stays the object's
    /// identity.
    ///
    /// # Errors
    ///
    /// [`InvalidQualifiedTable::ObjectLocalName`] for a joined name that is still not a name.
    pub fn local_name(&self) -> Result<TableName, InvalidQualifiedTable> {
        TableName::parse(fitted(self.0.join("_"), &self.dotted())).map_err(|cause| InvalidQualifiedTable::ObjectLocalName {
            value: self.dotted(),
            cause,
        })
    }
}

/// `readable` when it fits a name's limit of 63 bytes, else shortened to fit.
///
/// Shortened is its longest prefix of at most [`SHORTENED_PREFIX`] bytes that ends on a character
/// boundary, `_`, and the first [`DIGEST_HEX`] hex digits of the SHA-256 of `identity` - at most 63
/// bytes in all, and exactly 63 for ASCII.
///
/// **The one shortening** every derived name takes - an object's local name, a model name, a
/// composed relationship name - so a long name maps the same way wherever it is derived. `identity`
/// is the whole unshortened source the name stands for: two sources that share a readable prefix
/// still differ in the digest. A name that fits is returned unchanged.
#[must_use]
pub fn fitted(readable: String, identity: &str) -> String {
    if readable.len() <= super::MAX_IDENTIFIER_LEN {
        return readable;
    }
    let cut = (0..=SHORTENED_PREFIX)
        .rev()
        .find(|&at| readable.is_char_boundary(at))
        .unwrap_or(0);
    let prefix = readable.get(..cut).unwrap_or_default();
    format!("{prefix}_{}", hex_digest(identity, DIGEST_HEX))
}

/// How many hex digits of a SHA-256 a shortened or derived local name ends in.
pub(crate) const DIGEST_HEX: usize = 16;

/// How much of a joined object name a shortened local name keeps: what leaves room for `_` and
/// [`DIGEST_HEX`] digits inside a name's limit.
pub(crate) const SHORTENED_PREFIX: usize = super::MAX_IDENTIFIER_LEN - 1 - DIGEST_HEX;

/// The first `digits` lowercase hex digits of the SHA-256 of `text`.
fn hex_digest(text: &str, digits: usize) -> String {
    use core::fmt::Write as _;
    use sha2::Digest as _;

    let hash = sha2::Sha256::digest(text.as_bytes());
    let mut hex = String::with_capacity(digits);
    for byte in hash.iter().take(digits.div_ceil(2)) {
        // Writing to a `String` cannot fail.
        let _written = write!(hex, "{byte:02x}");
    }
    hex.truncate(digits);
    hex
}

/// A resource identifier a data system names one object by: `ri.<service>.<instance>.<type>.<locator>`.
///
/// Foundry's Ontology SQL resolves an object type by this, not by its API name. Five dot-separated
/// segments, the first `ri`, each non-empty and made of ASCII letters, digits, `-` and `_` - so it
/// holds no quote, slash, space or dot of its own, and renders as one quoted identifier. At most 255
/// bytes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceId(String);

impl ResourceId {
    /// The most bytes a resource identifier may hold.
    pub const MAX_LEN: usize = 255;

    /// Parses `ri.<service>.<instance>.<type>.<locator>`.
    ///
    /// # Errors
    ///
    /// [`InvalidQualifiedTable::ResourceId`] for anything else.
    pub fn parse(raw: &str) -> Result<Self, InvalidQualifiedTable> {
        let segments: Vec<&str> = raw.split('.').collect();
        let usable = raw.len() <= Self::MAX_LEN
            && segments.len() == 5
            && segments.first() == Some(&"ri")
            && segments.iter().all(|segment| {
                !segment.is_empty()
                    && segment
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            });
        if !usable {
            return Err(InvalidQualifiedTable::ResourceId {
                value: raw.chars().filter(|c| !c.is_control()).take(80).collect(),
            });
        }
        Ok(Self(String::from(raw)))
    }

    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name everything inside sutura knows the object by: `object_` and the first
    /// [`DIGEST_HEX`] hex digits of the SHA-256 of the identifier. Derived, so the text form needs
    /// only the identifier.
    #[must_use]
    pub fn local_name(&self) -> TableName {
        let derived = format!("object_{}", hex_digest(&self.0, DIGEST_HEX));
        #[expect(clippy::unreachable, reason = "`object_` and hex digits are a name by construction")]
        TableName::parse(derived).unwrap_or_else(|_| unreachable!("a derived local name is a name"))
    }
}

/// The most parts a table path may name.
const MAX_PARTS: usize = 3;

/// A table, and where it lives when that is more than the default.
///
/// **A model that names only a table keeps working, byte for byte**, and that is the compatibility
/// property rather than a hope: [`Self::parse`] of a bare name yields no qualifier,
/// [`Display`](core::fmt::Display) writes the bare name back, and [`serde::Serialize`] writes that
/// same text - so a catalog document, a serialized plan and a definition digest over an unqualified
/// model are unchanged by this type existing.
///
/// See this module's header for why it is a composition and not a string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QualifiedTable {
    /// Above the table. Absent for a bare name.
    ///
    /// Declared **before** `table`, which is what the derived [`Ord`] sorts on first. A qualified
    /// name and a bare one of the same table therefore do not compare equal and do not sort
    /// adjacently by table, which is the ordering an operator reading a list of served tables wants:
    /// grouped by where they live.
    above: Above,
    table: TableName,
}

/// What sits above a table: nothing, a path, or - for an [`ObjectPath`] - the dotted name a dialect
/// renders in place of the table's local name.
///
/// One field rather than a qualifier and an object beside it, so the two cannot both be present and
/// the type stays the size it was: the boxed object fits the space the path's niche leaves, and
/// error enums carrying a `QualifiedTable` stay under clippy's bound.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Above {
    Nothing,
    Path(TableQualifier),
    Object(Box<ObjectPath>),
    Resource(Box<ResourceId>),
}

impl QualifiedTable {
    /// A table, with whatever sits above it.
    ///
    /// **The canonical constructor.** [`Self::parse`], [`From<TableName>`] and the `Deserialize`
    /// derive all route here, and none of them repeats a check.
    #[inline]
    #[must_use]
    pub fn new(qualifier: Option<TableQualifier>, table: TableName) -> Self {
        Self {
            above: qualifier.map_or(Above::Nothing, Above::Path),
            table,
        }
    }

    /// One object named with dots: its local name is [`ObjectPath::local_name`], and nothing sits
    /// above it.
    ///
    /// # Errors
    ///
    /// [`InvalidQualifiedTable::ObjectLocalName`], see there.
    pub fn object(path: ObjectPath) -> Result<Self, InvalidQualifiedTable> {
        Ok(Self {
            table: path.local_name()?,
            above: Above::Object(Box::new(path)),
        })
    }

    /// One object named by its resource identifier: its local name is [`ResourceId::local_name`],
    /// and nothing sits above it.
    #[must_use]
    pub fn resource(id: ResourceId) -> Self {
        Self {
            table: id.local_name(),
            above: Above::Resource(Box::new(id)),
        }
    }

    /// The resource identifier a dialect that resolves it renders in place of [`Self::name`].
    #[inline]
    #[must_use]
    pub const fn resource_id(&self) -> Option<&ResourceId> {
        match self.above {
            Above::Resource(ref id) => Some(id),
            Above::Nothing | Above::Path(_) | Above::Object(_) => None,
        }
    }

    /// The one quoted name a dialect that resolves objects renders in place of [`Self::name`]: the
    /// dotted name, or the resource identifier. `None` for a table or a path.
    #[must_use]
    pub fn object_reference(&self) -> Option<String> {
        match self.above {
            Above::Object(ref path) => Some(path.dotted()),
            Above::Resource(ref id) => Some(String::from(id.as_str())),
            Above::Nothing | Above::Path(_) => None,
        }
    }

    /// The dotted name a dialect that resolves it renders in place of [`Self::name`].
    #[inline]
    #[must_use]
    pub const fn object_path(&self) -> Option<&ObjectPath> {
        match self.above {
            Above::Object(ref path) => Some(path),
            Above::Nothing | Above::Path(_) | Above::Resource(_) => None,
        }
    }

    /// Parses a dotted path: `table`, `dataset.table`, or `project.dataset.table`.
    ///
    /// **A splitter in front of [`Self::new`] and not a second parser.** It splits on `.` - which no
    /// part can contain, because each is parsed by a parser that rejects a dot - and hands each piece
    /// to the name type for that position. The text it was handed is not stored.
    ///
    /// This is the shape a catalog document writes, so this is where a document's `table:` value
    /// arrives; `sutura_catalog_local` needs no parsing of its own.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidQualifiedTable> {
        Self::parse_with(raw.as_ref(), None)
    }

    /// Parses a path using the identifier limits of the source it is bound to.
    pub fn parse_for_dialect(raw: impl AsRef<str>, dialect: IdentifierDialect) -> Result<Self, InvalidQualifiedTable> {
        Self::parse_with(raw.as_ref(), Some(dialect))
    }

    fn parse_with(raw: &str, dialect: Option<IdentifierDialect>) -> Result<Self, InvalidQualifiedTable> {
        let trimmed = raw.trim();
        // An object's own text form: a dotted name in backticks, which no other path can be.
        if let Some(inner) = trimmed.strip_prefix('`').and_then(|rest| rest.strip_suffix('`')) {
            if inner.starts_with("ri.") {
                return ResourceId::parse(inner).map(Self::resource);
            }
            return match ObjectPath::parse(inner)? {
                Some(path) => Self::object(path),
                None => Ok(Self::new(
                    None,
                    TableName::parse(inner).map_err(|cause| InvalidQualifiedTable::Table {
                        value: String::from(trimmed),
                        cause,
                    })?,
                )),
            };
        }
        let parts: Vec<&str> = trimmed.split('.').collect();
        // A resource identifier is five segments starting `ri`, deeper than any path, so a
        // document may write it bare: `table: ri.ontology.main.object-type.<locator>`.
        if parts.len() == 5 && parts.first() == Some(&"ri") {
            return ResourceId::parse(trimmed).map(Self::resource);
        }
        let value = || String::from(trimmed);
        let parse_table =
            |raw: &str| dialect.map_or_else(|| TableName::parse(raw), |dialect| TableName::parse_for_dialect(raw, dialect));
        let parse_dataset = |raw: &str| {
            dialect.map_or_else(
                || DatasetName::parse(raw),
                |dialect| DatasetName::parse_for_dialect(raw, dialect),
            )
        };
        // Longest first, so the two-part and three-part arms read in the order a path is written.
        match *parts.as_slice() {
            [project, dataset, table] => Ok(Self::new(
                Some(TableQualifier::in_project(
                    ProjectName::parse(project).map_err(|cause| InvalidQualifiedTable::Project { value: value(), cause })?,
                    parse_dataset(dataset).map_err(|cause| InvalidQualifiedTable::Dataset { value: value(), cause })?,
                )),
                parse_table(table).map_err(|cause| InvalidQualifiedTable::Table { value: value(), cause })?,
            )),
            [dataset, table] => Ok(Self::new(
                Some(TableQualifier::in_dataset(
                    parse_dataset(dataset).map_err(|cause| InvalidQualifiedTable::Dataset { value: value(), cause })?,
                )),
                parse_table(table).map_err(|cause| InvalidQualifiedTable::Table { value: value(), cause })?,
            )),
            [table] => Ok(Self::new(
                None,
                parse_table(table).map_err(|cause| InvalidQualifiedTable::Table { value: value(), cause })?,
            )),
            // Four parts or more. Nothing names a table that deep, and truncating would pick a table
            // the author did not write.
            _ => Err(InvalidQualifiedTable::TooManyParts {
                value: value(),
                parts: parts.len(),
                limit: MAX_PARTS,
            }),
        }
    }

    /// The table's own name: the last part of the path.
    ///
    /// **This is the name a column is qualified by**, and the reason is that in every dialect this
    /// workspace renders for, `FROM a.b.c` gives the reference an implicit alias of `c`. It is also
    /// the name a file-registering engine registers under. So the two readings of "the table" are
    /// both real and both needed, and they are two accessors rather than one that guesses:
    /// [`Self::name`] is the last part, [`Display`](core::fmt::Display) is the whole path.
    #[inline]
    #[must_use]
    pub const fn name(&self) -> &TableName {
        &self.table
    }

    /// What sits above the table, if anything.
    #[inline]
    #[must_use]
    pub const fn qualifier(&self) -> Option<&TableQualifier> {
        match self.above {
            Above::Path(ref qualifier) => Some(qualifier),
            Above::Nothing | Above::Object(_) | Above::Resource(_) => None,
        }
    }

    /// How deep this path is.
    ///
    /// Compared against `sutura_sql::Dialect::qualification` at render time. See [`Qualification`]
    /// for why the ordering of that comparison is asserted rather than assumed.
    #[inline]
    #[must_use]
    pub const fn qualification(&self) -> Qualification {
        match self.above {
            Above::Nothing => Qualification::TableOnly,
            Above::Path(ref qualifier) => qualifier.qualification(),
            Above::Object(_) | Above::Resource(_) => Qualification::Object,
        }
    }
}

/// The compatibility hinge, and every unqualified call site in this workspace goes through it.
///
/// `Model::new`, `QueryPlan::new`, `PlanJoin::new` and `LegPlan`'s constructors all take
/// `impl Into<QualifiedTable>`, so a fixture or an adapter that hands over a [`TableName`] compiles
/// unchanged and means exactly what it used to.
impl From<TableName> for QualifiedTable {
    fn from(table: TableName) -> Self {
        Self::new(None, table)
    }
}

impl TryFrom<String> for QualifiedTable {
    type Error = InvalidQualifiedTable;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(raw)
    }
}

/// The dotted path, which is also the serialized form and the form a document writes.
impl core::fmt::Display for QualifiedTable {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.above {
            Above::Object(ref object) => return write!(f, "`{}`", object.dotted()),
            Above::Resource(ref id) => return write!(f, "`{}`", id.as_str()),
            Above::Path(ref qualifier) => {
                if let Some(project) = qualifier.project.as_ref() {
                    write!(f, "{project}.")?;
                }
                write!(f, "{}.", qualifier.dataset)?;
            }
            Above::Nothing => {}
        }
        write!(f, "{}", self.table)
    }
}

/// **Hand-written, and the asymmetry it closes has shipped as a bug in this workspace before.**
///
/// `#[serde(try_from = "String")]` affects `Deserialize` alone, so a *derived* `Serialize` here would
/// write `{qualifier: {...}, table: ...}` - a shape this type's own `Deserialize` refuses. `Date`
/// shipped exactly that, and it mattered because the definition digest is taken over the serialized
/// form: it would have covered a field layout that appears in no catalog file rather than the text an
/// author wrote. `a_serialized_path_deserializes_back` is the test, and it is written as a round trip
/// rather than against an expected string so it cannot pass while both halves are wrong together.
impl serde::Serialize for QualifiedTable {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for QualifiedTable {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = <String as serde::Deserialize<'de>>::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod dialect_bound_cells;
#[cfg(test)]
mod tests;
