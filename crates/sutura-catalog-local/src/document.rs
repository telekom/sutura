//! The on-disk shape of a catalog document, and its conversion into domain types.
//!
//! These structs exist so the file format is a separate thing from the model. A domain type with
//! `Deserialize` on it would make every rename in a catalog file a breaking change to the hexagon's
//! interior, and it would put the file format's defaults inside the types the business rules are
//! written in.
//!
//! `deny_unknown_fields` is on every one of them, and it is the most useful line in this module. A
//! misspelled key would otherwise be dropped in silence, and the definition that loads is not the
//! one the author wrote: `colums:` yields a model with no columns, which then refuses every question
//! about it for a reason that says nothing about a typo.
//!
//! [`sutura_domain::measure`] and [`AuthoredSql`] are the exceptions, and the computation fields of
//! [`MetricDoc`] argue for them where a reader will be standing when they wonder. In short: those
//! types already carry exactly this format's representation, and mirroring their variants here
//! would buy nothing but a place to forget the next one.

use std::collections::BTreeSet;

use sutura_domain::calendar::TimeRange;
use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use sutura_domain::catalog::{
    Anchor, AnchorValue, AnswerLabel, Collation, Column, Description, Dimension, DimensionValue, InconsistentDefinitions,
    InvalidAnswerLabel, InvalidComparison, InvalidDescription, InvalidDimensionValue, InvalidJoinKeys, InvalidSharedCalendars,
    InvalidViaChain, JoinKey, JoinKeys, MaxTextBytes, Metric, MetricIdentity, Model, RawPrefilter, Redaction, Relationship,
    SharedCalendars, TIME_BUCKET_LABEL, TextPolicy, ViaChain,
};
use sutura_domain::expression::{AuthoredSql, Computation, InvalidComputation};
use sutura_domain::knowledge::{Capability, KnowledgeCapabilities};
use sutura_domain::measure::{Measure, RequiredFilter};
use sutura_domain::model::{
    ColumnName, DimensionName, Grain, JoinType, MetricName, ModelName, QualifiedTable, RelationshipName, SourceName,
};
use sutura_domain::plan::LinkKind;

use crate::document::audience::{AudienceDoc, InvalidAudienceDeclaration};

// Own modules: this file is near the thousand-line cap, and each is a separate concern - who may
// see a metric, and the four knowledge documents (a definition decides what executes, a note
// decides what a reader understands).
pub mod audience;
pub mod cube;
pub mod knowledge;

/// What a document declares itself to be.
///
/// Required in every document rather than inferred from the directory it sits in. A file in the
/// wrong directory is then an error naming the mismatch, instead of a metric that was quietly never
/// loaded, and the loader can walk one tree instead of trusting a layout convention.
///
/// **Eight kinds now, and the split between them is worth reading as two groups.** The first four
/// are definitions: they decide what executes, and `sutura_domain::catalog` checks them. The last
/// four are knowledge: they decide what a reader understands, and `sutura_domain::knowledge` checks
/// them. Nothing in the loader treats the two groups differently - one walk, one tag, one dispatch -
/// which is what keeps "which directory is this in" from becoming part of the format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    Model,
    Relationship,
    Metric,
    /// Several metrics over one model sharing a time column and a dimension list - authoring sugar
    /// expanded into ordinary metrics here, so the domain never sees one ([`cube::CubeDoc`]).
    Cube,
    /// One entry of the business glossary.
    Glossary,
    /// Something a reader has to know before trusting a number.
    Caveat,
    /// A term this catalog deliberately does not define.
    ///
    /// The word an author writes is `not_defined`, which says what they are doing; the domain type
    /// is `Absence`, which says what the thing is. Two names for two audiences, and the format's one
    /// is the one that appears in an error about a file.
    NotDefined,
    /// A worked question: how somebody asked it, and what to send.
    Example,
    /// What the tree supplies, when that is less than every kind the format can carry
    /// ([`DeclarationDoc`]).
    Declaration,
}

impl DocumentKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Relationship => "relationship",
            Self::Metric => "metric",
            Self::Cube => "cube",
            Self::Glossary => "glossary",
            Self::Caveat => "caveat",
            Self::NotDefined => "not_defined",
            Self::Example => "example",
            Self::Declaration => "declaration",
        }
    }
}

/// What one tree declares it supplies, in place of the format's whole declaration.
///
/// **Optional, and at most one per tree.** A tree without one declares every kind the format can
/// carry, so every tree written before this document existed records the manifest it always did. A
/// tree with one is held to it when it composes, in both directions, like any declaring source.
/// `sutura import wren` writes one, because the model it converts is narrower than this format
/// (`github.com/telekom/sutura#1278`).
///
/// `definitions:` must list `structure` and not under `may_provide:`: a tree always carries models,
/// and one that did not would be an empty bundle, or notes rendered deployment-wide against
/// `docs/adr/0036-a-knowledge-only-source-speaks-through-a-metric.md`. A load without it is refused
/// as `LocalCatalogError::DeclarationWithoutStructure`.
///
/// The knowledge half is also the bundle's own [`sutura_domain::knowledge::Knowledge`] declaration,
/// which the agent-facing prompt renders: a kind left out reads as *nothing is kept here*. A kind
/// listed must carry at least one note, because a knowledge kind cannot be declared and empty: the
/// tree is refused at load when it carries a note of a kind it left out, and at composition when it
/// lists a kind and carries no note of it.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclarationDoc {
    #[expect(
        dead_code,
        reason = "the tag is read by KindProbe; it is declared here so deny_unknown_fields does \
                  not reject the document it dispatched on"
    )]
    kind: DocumentKind,
    /// Definition kinds every bundle of this tree carries.
    definitions: Vec<DefinitionKind>,
    /// Definition kinds a bundle of this tree may carry none of.
    #[serde(default)]
    may_provide: Vec<DefinitionKind>,
    /// The knowledge lists this tree keeps.
    knowledge: Vec<Capability>,
}

impl DeclarationDoc {
    /// The declaration this document states.
    pub fn into_domain(self) -> MetadataCapabilities {
        MetadataCapabilities::of(
            DefinitionCapabilities::of(self.definitions).and_may_provide(self.may_provide),
            KnowledgeCapabilities::of(self.knowledge),
        )
    }
}

/// Just enough of a document to know which shape to parse it as.
///
/// A separate pass over the same few lines. The alternative is an internally tagged enum, and serde
/// cannot combine one with `deny_unknown_fields`, which is the check that makes a typo an error. Two
/// parses of a frontmatter block is not a cost worth trading that for.
#[derive(Debug, serde::Deserialize)]
pub struct KindProbe {
    kind: DocumentKind,
}

impl KindProbe {
    /// What the document says it is.
    ///
    /// An accessor rather than a public field, because the boundary gate fails a public field on a
    /// public struct in a library crate: a struct literal can build a value a constructor would
    /// have rejected, and the rule does not get to make an exception for a type that currently has
    /// no invariant to protect.
    #[inline]
    pub const fn kind(&self) -> DocumentKind {
        self.kind
    }
}

/// A value an anchor may be written as.
///
/// Untagged so `value: 197122` and `value: "197122"` both work. Without it the unquoted form fails
/// with "invalid type: integer, expected a string", which is a true statement about a file that
/// looks correct to whoever wrote it. Everything becomes text either way, because that is what an
/// anchor comparison uses.
///
/// **The quoted arm stays a `String` and the parse happens in [`Self::into_value`], which is a
/// measured decision rather than the obvious one.** Making it an [`AnchorValue`] and letting its
/// `serde(try_from)` do the work - the arrangement `values:` above uses, and the first thing tried
/// here - puts the check inside deserialization, where `untagged` throws the cause away: the refusal
/// reaches an author as `data did not match any variant of untagged enum AnchorLiteral at line 10
/// column 3`, naming neither the character nor the rule. `untagged` reports that a set of attempts
/// all failed and cannot report why any one of them did. So the parse is one step later, where
/// [`InvalidMetricDocument::AnchorValue`] names the metric and carries the character fault as its
/// `source`.
///
/// **What that costs, stated rather than left to be discovered.** `values:` above refuses inside
/// serde and so reports the LINE AND COLUMN of the offending scalar; this field refuses after the
/// document is decoded and names the metric instead. And `cargo xtask check-serde-parse` cannot see
/// this route at all - it keys on an associated function returning `Result<Self, ..>`, which
/// [`Self::into_value`] is not - so for this one field, in the one adapter whose input is a file on
/// disk, parse-at-the-edge is held by review. The route that keeps both would be a local newtype
/// carrying `#[serde(try_from = "AnchorLiteral")]`, paying a third type in this module and a serde
/// error in place of a typed cause.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(untagged)]
pub enum AnchorLiteral {
    Integer(i64),
    Text(String),
}

impl AnchorLiteral {
    /// The value as the domain holds it, parsed.
    ///
    /// Both arms go through the one constructor, and the integer arm cannot fail there: an `i64`
    /// renders as at most twenty ASCII digits and a sign. It is written as the same call rather than
    /// a shortcut for that arm, because a second construction path is a second thing that can stop
    /// agreeing with the rule.
    fn into_value(self) -> Result<AnchorValue, InvalidDimensionValue> {
        match self {
            Self::Integer(v) => AnchorValue::parse(v.to_string()),
            Self::Text(v) => AnchorValue::parse(v),
        }
    }
}

/// One entry of a model's `columns:` list: a bare name, or a name with a type, a description and
/// whether it may hold null.
///
/// **Untagged, the same shape [`AnchorLiteral`] uses and for the same reason: every document
/// already on disk writes the short form, so it must keep loading byte for byte.** A document
/// writes the long form only for a column it has something more to say about; the two may mix
/// freely in one list. The same cost `AnchorLiteral`'s own doc states applies here too: a
/// misspelled key inside the long form is refused, but `untagged` cannot say which variant a
/// mapping was attempting or which key was wrong - the message names neither.
///
/// **`type` and `description` are read as bare text, not as [`ColumnType`](sutura_domain::catalog::ColumnType)/[`Description`]
/// directly, and that is deliberate.** `serde(try_from)` has no escape hatch: a `ColumnType` that
/// failed to parse would refuse the WHOLE document, for text nothing renders - the same defect
/// found in review over `DataHub`'s HTTP reader, and [`ColumnType`](sutura_domain::catalog::ColumnType)'s own doc argues why a type
/// this crate cannot represent should be dropped instead. Reading the raw text here and converting
/// through [`Column::from_metadata`] in [`Self::into_domain`] is what gives this format the same
/// "a type is dropped, a description still refuses" rule every other catalog adapter now has.
///
/// **What this does not check: two entries naming one column.** [`Model::new`] collects columns
/// into a map keyed by name, so a repeated name keeps whichever entry was last in the list rather
/// than refusing - the same silent collapse a `BTreeSet<ColumnName>` already gave every identical
/// bare-name repeat before this type existed. Two long-form entries that repeat a name with
/// DIFFERENT metadata are now representable and not caught: unlike [`super::MetricDoc`]'s
/// dimensions, which the domain refuses a duplicate of, a model's columns are not checked for one
/// here or in [`sutura_domain::catalog::Definitions::assemble`]. Stated as a limit rather than
/// silently accepted.
#[derive(Debug, serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ColumnEntryDoc {
    Short(ColumnName),
    Long {
        name: ColumnName,
        #[serde(default)]
        r#type: Option<String>,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        nullable: Option<bool>,
        #[serde(default)]
        max_text_bytes: Option<MaxTextBytes>,
        #[serde(default)]
        redact: Vec<Redaction>,
        #[serde(default)]
        raw_prefilter: Option<RawPrefilter>,
        /// How the source compares this column's text: `binary`, or the collation's name. An
        /// authored claim, trusted as far as its author is; absent is unknown, and unknown is
        /// never binary.
        #[serde(default)]
        collation: Option<String>,
    },
}

impl ColumnEntryDoc {
    /// # Errors
    ///
    /// [`InvalidModelDocument`], if the description or text policy is invalid. An unusable
    /// `type:` is dropped rather than refused - see this type's own doc.
    fn into_domain(self) -> Result<Column, InvalidModelDocument> {
        match self {
            Self::Short(name) => Ok(Column::from(name)),
            Self::Long {
                name,
                r#type,
                description,
                nullable,
                max_text_bytes,
                redact,
                raw_prefilter,
                collation,
            } => {
                let collation = collation
                    .as_deref()
                    .map(Collation::declared)
                    .transpose()
                    .map_err(|cause| InvalidModelDocument::Collation {
                        column: name.clone(),
                        cause,
                    })?
                    .unwrap_or_default();
                let text = TextPolicy::parse(max_text_bytes, redact, raw_prefilter).map_err(|cause| {
                    InvalidModelDocument::TextPolicy {
                        column: name.clone(),
                        cause,
                    }
                })?;
                Column::from_metadata(name, r#type.as_deref(), description.as_deref(), nullable)
                    .map(|column| column.with_text_policy(text).with_collation(collation))
                    .map_err(|refusal| {
                        let (column, cause) = refusal.into_parts();
                        InvalidModelDocument::ColumnDescription { column, cause }
                    })
            }
        }
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelDoc {
    #[expect(
        dead_code,
        reason = "the tag is read by KindProbe; it is declared here so deny_unknown_fields does \
                  not reject the document it dispatched on"
    )]
    kind: DocumentKind,
    name: ModelName,
    source: SourceName,
    /// The table, and where it lives when that is more than the default.
    ///
    /// **A dotted path, and `table: orders` is unchanged by this being one.** `QualifiedTable`
    /// deserializes from a string and parses `table`, `dataset.table` and `project.dataset.table`
    /// alike, so every document already on disk loads byte for byte - and there is no second key for
    /// an author to get out of step with this one. The parsing, and why the path is a composition of
    /// parsed names rather than a string with dots in it, is
    /// `sutura_domain::model::qualified`.
    table: QualifiedTable,
    columns: Vec<ColumnEntryDoc>,
    /// Which of `columns` the model's own primary key names - evidence only, per
    /// [`sutura_domain::catalog::Model::with_primary_key`]'s own doc.
    #[serde(default)]
    primary_key: BTreeSet<ColumnName>,
    /// An absent declaration stays invisible in caller-scoped physical-schema listings.
    #[serde(default, with = "serde_norway::with::singleton_map")]
    audience: Option<AudienceDoc>,
}

/// Why a model document could not become a domain [`Model`].
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidModelDocument {
    #[error("column {column} declares a collation that is not usable: {cause}")]
    Collation {
        column: ColumnName,
        cause: sutura_domain::catalog::InvalidCollationName,
    },
    #[error("column {column} has an invalid text policy: {cause}")]
    TextPolicy {
        column: ColumnName,
        cause: sutura_domain::catalog::InvalidTextPolicy,
    },
    #[error("model {model}'s audience declaration is not usable as one")]
    Audience {
        model: ModelName,
        #[source]
        cause: InvalidAudienceDeclaration,
    },
    /// One column's own `description:` is not usable prose.
    #[error("column {column}'s description is not usable")]
    ColumnDescription {
        column: ColumnName,
        #[source]
        cause: InvalidDescription,
    },
    /// The model's own `primary_key:` names a column it does not declare.
    ///
    /// Transparent and boxed, for the reason [`InvalidMetricDocument::Inconsistent`] gives: the
    /// domain's own message already names the model and the column, and the box is what keeps
    /// `LocalCatalogError` under `clippy::result_large_err`'s threshold.
    #[error(transparent)]
    PrimaryKey(Box<InconsistentDefinitions>),
}

impl ModelDoc {
    pub fn into_domain(self, description: Description) -> Result<Model, InvalidModelDocument> {
        let audience =
            self.audience
                .map(AudienceDoc::into_domain)
                .transpose()
                .map_err(|cause| InvalidModelDocument::Audience {
                    model: self.name.clone(),
                    cause,
                })?;
        let mut columns = Vec::with_capacity(self.columns.len());
        for entry in self.columns {
            columns.push(entry.into_domain()?);
        }
        let mut model = Model::new(self.name, self.source, self.table, columns, description);
        if let Some(audience) = audience {
            model = model.with_audience(audience);
        }
        model
            .with_primary_key(self.primary_key)
            .map_err(|cause| InvalidModelDocument::PrimaryKey(Box::new(cause)))
    }
}

/// One end of a relationship: the model a join reaches from or to, and - for the single-pair
/// form - the column that is the one equality.
///
/// `model` is always present: it names the two endpoints a relationship links. `column` is
/// present for the single-pair form (one `origin.column = target.column` equality) and absent
/// for the compound form, where the `keys:` list names the columns. Optional because the two
/// forms are mutually exclusive - [`RelationshipDoc::into_domain`] refuses a document that
/// declares both a `column` and `keys:`, and one that declares neither.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EndpointDoc {
    model: ModelName,
    #[serde(default)]
    column: Option<ColumnName>,
}

/// One term of a compound join, as the document spells it.
///
/// A single column pair keeps the byte shape every existing relationship document has:
/// `origin: { model, column }` / `target: { model, column }` and no `keys:` list stays a plain
/// equality. A compound join declares a `keys:` list and no `column`s on either endpoint, each
/// entry `{ origin, target }` or `{ origin, grain, target }` - the origin column, truncated to
/// `grain` for a truncated key.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinKeyDoc {
    origin: ColumnName,
    /// The grain an origin is truncated to. Absent means a plain equality.
    #[serde(default)]
    grain: Option<Grain>,
    target: ColumnName,
}

impl JoinKeyDoc {
    fn into_domain(self) -> JoinKey {
        match self.grain {
            Some(grain) => JoinKey::TruncatedEqual {
                origin: self.origin,
                grain,
                target: self.target,
            },
            None => JoinKey::Equal {
                origin: self.origin,
                target: self.target,
            },
        }
    }
}

/// Why a relationship document cannot become a domain [`Relationship`].
///
/// The two join forms a relationship may take - one `origin.column = target.column` pair, or a
/// `keys:` list - are mutually exclusive, and a document that writes neither is missing a join.
/// Both violations are a property of the DOCUMENT's shape, so they refuse here rather than in
/// the domain: the domain's [`JoinKeys`] already refuses an empty key set, which is what makes
/// [`Self::EmptyKeys`] the domain's empty-set refusal wrapped in the document's name.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidRelationshipDocument {
    /// The document declared both a `keys:` list and a `column` on an endpoint.
    #[error("a relationship declares either one column pair or a `keys:` list, not both")]
    Both,
    /// The document declared a `keys:` list with nothing in it.
    #[error("a relationship's `keys:` list must hold at least one key")]
    EmptyKeys(#[source] InvalidJoinKeys),
    /// The document declared neither a column pair nor a `keys:` list.
    #[error("a relationship must declare either one column pair or a `keys:` list")]
    Neither,
    /// The document declared `compare_as:` on a relationship whose join is not one key.
    #[error("a relationship may declare `compare_as:` only on a one-key join")]
    Comparison(#[source] InvalidComparison),
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationshipDoc {
    #[expect(
        dead_code,
        reason = "the tag is read by KindProbe; it is declared here so deny_unknown_fields does \
                  not reject the document it dispatched on"
    )]
    kind: DocumentKind,
    name: RelationshipName,
    origin: EndpointDoc,
    target: EndpointDoc,
    /// A compound join's ordered keys. Absent means the single `origin`/`target` pair, which is the
    /// shape every existing document has.
    #[serde(default)]
    keys: Option<Vec<JoinKeyDoc>>,
    join_type: JoinType,
    /// The kind the two keys compare as. Absent means equality of kind, which is every existing
    /// document.
    #[serde(default)]
    compare_as: Option<LinkKind>,
}

impl RelationshipDoc {
    pub fn into_domain(self) -> Result<Relationship, InvalidRelationshipDocument> {
        let keys = match (self.keys, self.origin.column, self.target.column) {
            // A compound join: a `keys:` list and no column on either endpoint.
            (Some(keys), None, None) => JoinKeys::of(keys.into_iter().map(JoinKeyDoc::into_domain).collect())
                .map_err(InvalidRelationshipDocument::EmptyKeys)?,
            // The single-pair form: both columns and no `keys:` list.
            (None, Some(origin), Some(target)) => JoinKeys::single(JoinKey::Equal { origin, target }),
            // `keys:` alongside a column is a document author meant one of the two; choosing would
            // certify a join the author did not write.
            (Some(_), Some(_), _) | (Some(_), _, Some(_)) => return Err(InvalidRelationshipDocument::Both),
            // No `keys:` and not a complete column pair - neither join form is declared.
            _ => return Err(InvalidRelationshipDocument::Neither),
        };
        let relationship = Relationship::new(self.name, self.origin.model, self.target.model, self.join_type, keys);
        match self.compare_as {
            Some(kind) => relationship
                .with_comparison(kind)
                .map_err(InvalidRelationshipDocument::Comparison),
            None => Ok(relationship),
        }
    }
}

/// The hops a dimension is reached through, as the document spells them: one name, or a sequence of
/// them.
///
/// An untagged enum rather than two optional fields: `via:` with a single name keeps the byte shape
/// every existing document has, and `via: [a, b]` is the chain. `deny_unknown_fields` is a struct
/// rule, so the enum carries the adapter's one place where a misspelled key is not caught - a
/// misspelled NAME inside the chain still refuses, because the name is a `RelationshipName`.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(untagged)]
pub enum ViaDoc {
    One(RelationshipName),
    Chain(Vec<RelationshipName>),
}

impl ViaDoc {
    /// Into the chain the domain type holds: a single name is a one-hop chain.
    fn into_chain(self) -> Result<ViaChain, InvalidViaChain> {
        match self {
            Self::One(name) => ViaChain::of(vec![name]),
            Self::Chain(hops) => ViaChain::of(hops),
        }
    }
}

/// A dimension, as a list entry with its own `name`.
///
/// A sequence rather than a map keyed by name, and that is not a style choice. A YAML mapping with
/// the same key twice keeps the last value and reports nothing, so a metric declaring `region`
/// twice would load with whichever definition came second. As a list the duplication survives to
/// where [`MetricDoc::into_domain`] can refuse it.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DimensionDoc {
    name: DimensionName,
    column: ColumnName,
    #[serde(default)]
    via: Option<ViaDoc>,
    /// The values a filter may use. Absent means "group by this, do not filter on it".
    #[serde(default)]
    values: Option<BTreeSet<DimensionValue>>,
    #[serde(default)]
    description: Description,
    /// The label an answer carries this dimension under. Absent means its name. Read as text and
    /// parsed in [`MetricDoc::into_domain`], so a refusal names the metric and the dimension and
    /// carries [`InvalidAnswerLabel`], as [`AnchorLiteral`] argues for the anchor's value.
    #[serde(default)]
    answer_label: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnchorDoc {
    range: TimeRange,
    value: AnchorLiteral,
}

impl AnchorDoc {
    /// Into the domain type a metric carries. Same shape as `SuturaAnchor::into_domain`.
    fn into_domain(self) -> Result<Anchor, InvalidDimensionValue> {
        Ok(Anchor::new(self.range, self.value.into_value()?))
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricDoc {
    #[expect(
        dead_code,
        reason = "the tag is read by KindProbe; it is declared here so deny_unknown_fields does \
                  not reject the document it dispatched on"
    )]
    kind: DocumentKind,
    name: MetricName,
    /// The label an answer carries this metric under. Absent means its name. A metric named like
    /// the time bucket's label, `period`, loads only with a label of another spelling. Parsed in
    /// [`Self::into_domain`], for the reason [`DimensionDoc::answer_label`] states.
    #[serde(default)]
    answer_label: Option<String>,
    model: ModelName,
    /// The domain's [`Measure`], deserialized directly rather than restated by a local `*Doc` shape.
    ///
    /// The one departure from this module's rule that the file format is its own thing, and it is
    /// chosen rather than inherited. [`sutura_domain::measure`] already derives `Deserialize` with
    /// exactly the representation this format wants, and each part of that is load-bearing here:
    /// the shape is externally tagged, so `simple:` or `ratio:` is a word an author writes rather
    /// than something inferred from which fields are present; `deny_unknown_fields` holds at every
    /// depth, on the variant and on the struct behind a term, so a misspelled key nested inside
    /// `simple:` is still an error naming the typo; and `zero_denominator` has no default, so its
    /// absence is a missing-field error naming the field instead of a silent pick between two
    /// defensible behaviours. A mirror would be two shapes, two terms and four operators of
    /// restatement, and its failure mode is the expensive one: a shape or a term added to the domain
    /// and forgotten here is one no document can express, with nothing anywhere failing to say so.
    ///
    /// The rule still holds for everything else. `Model`, `Relationship`, `Metric` and `Dimension`
    /// derive only `Serialize`, and that asymmetry is the domain saying which of its types it also
    /// intends as a wire format. When a catalog file needs to spell a measure differently from the
    /// domain, this field grows a `MeasureDoc` and a conversion, and that diff is the discussion.
    ///
    /// `singleton_map` is the one thing this costs, and it is a YAML fact rather than a design
    /// choice. An externally tagged enum in `serde_norway` is a YAML *tag*: `measure: !simple {..}`.
    /// Nobody writing a catalog file spells a shape with a `!`, and the failure without this
    /// adapter is `invalid type: map, expected a YAML tag starting with '!'`, which tells an author
    /// nothing about the document they wrote. `singleton_map` reads the one-key mapping form that
    /// the rest of the format already looks like, and leaves every field inside it, including
    /// `deny_unknown_fields`, to the ordinary derive.
    ///
    /// Non-recursive, and that is now a statement about the shapes rather than an accident. The two
    /// enums nested inside a measure need no adapter: a term is a flat mapping read through a
    /// `try_from` struct, and `zero_denominator` is a unit variant, which `serde_norway` already
    /// spells as a plain scalar. `singleton_map_recursive` would reach into both and is not needed
    /// by either.
    /// Optional only while the sibling `authored_sql` key is considered. [`Computation::assemble`]
    /// refuses both absence and coexistence before a domain metric exists.
    #[serde(default, with = "serde_norway::with::singleton_map")]
    measure: Option<Measure>,
    /// The named escape hatch, kept as a sibling of `measure` so a review can see which path a
    /// metric chose. **This adapter stores the fragment and does not compile it**: it may not reach
    /// `sutura-sql` (`cargo xtask check-boundaries` forbids the edge, because a SQL generator in a
    /// metadata crate's tree is one in every shipped binary's), so what is checked here is what
    /// [`sutura_domain::expression::SqlFragment::parse`] checks and nothing more. A bundle carrying
    /// one is refused at startup by every adapter this workspace ships; `docs/adr/0004` is the record.
    #[serde(default)]
    authored_sql: Option<AuthoredSql>,
    /// Predicates that are part of the definition, applied to every question about the metric.
    ///
    /// Defaulted to empty, because most metrics have none and requiring the key on every document
    /// would make the common case noisy. The direction that must never be defaulted is the other
    /// one: absent means "no predicate", never "not yet decided".
    ///
    /// `singleton_map_recursive` rather than `singleton_map` because the enum is inside a sequence,
    /// and the non-recursive adapter applies to the value it is attached to. Recursion is safe here:
    /// a [`RequiredFilter`] payload holds a column name and a value, both of them newtypes over one
    /// scalar with a `try_from`, so there is no nested enum for it to reinterpret.
    #[serde(default, with = "serde_norway::with::singleton_map_recursive")]
    required_filters: Vec<RequiredFilter>,
    time_column: ColumnName,
    grains: BTreeSet<Grain>,
    #[serde(default)]
    dimensions: Vec<DimensionDoc>,
    #[serde(default)]
    anchor: Option<AnchorDoc>,
    /// Who may see this metric - `docs/adr/0028`. **No default**: a missing key is a parse error
    /// naming the metric, never a silent `open`. `singleton_map` for `measure`'s own reason:
    /// `restricted:` is a YAML mapping, and the default externally-tagged form for that needs a
    /// `!Tag` nobody authoring a catalog file spells; the unit variant `open` needs no adapter.
    #[serde(with = "serde_norway::with::singleton_map")]
    audience: AudienceDoc,
    /// The conformed calendar models a cross-model ratio buckets its facts through, one per data
    /// system a fact lives on - [`Metric::with_shared_calendars`], checked at load by the domain.
    /// A list: a bare model name is a type error, not a one-calendar shorthand. Absent on a
    /// one-model metric.
    #[serde(default)]
    shared_calendar: Option<Vec<ModelName>>,
}

/// Why a metric document cannot become a metric.
///
/// Only what belongs to the DOCUMENT: the conversions this file performs that the domain's own
/// constructors can refuse. Everything about whether a metric holds together is checked in
/// [`sutura_domain::catalog`], once, for every adapter - **including the duplicated dimension this
/// enum used to carry.** That variant existed because `Metric::new` took a map, so the domain could
/// not see the pair; it takes a vector now, and the refusal is
/// [`InconsistentDefinitions::DuplicateDimension`], which [`Self::Inconsistent`] carries. A copy of
/// a check in one adapter is a check the other adapter does not have, which is exactly what
/// happened.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidMetricDocument {
    /// The document wrote neither computation key, or wrote both.
    #[error(transparent)]
    Computation(InvalidComputation),
    /// The domain refused the metric this document describes.
    ///
    /// Transparent, because the domain's own message names the metric and the fault and this layer
    /// has nothing to add - what it adds is the path, and `LocalCatalogError::Metric` is where that
    /// is attached. Reaching `LocalCatalogError::Inconsistent` instead would drop the path, which is
    /// the one thing a reader of a directory of files needs.
    ///
    /// **Boxed, and the box is what buys the path.** `clippy::result_large_err` is denied here for
    /// the reason `sutura_domain::plan::tables` states, and unboxing this reported
    /// `LocalCatalogError` at *at least 128 bytes* against a threshold of 128 in seven of its own
    /// signatures - because `InconsistentDefinitions`'s widest variants carry four name newtypes,
    /// and a `PathBuf` plus that plus two discriminants does not fit. The house remedy is to trim
    /// the variant rather than allow the lint, and there is nothing here to trim: the path is the
    /// point of this variant and the cause is a type the domain owns. So it is boxed instead - much
    /// larger than every other variant, and the alternative was losing information. The typed cause
    /// survives, which is what separates this from a `Box<dyn Error>`.
    #[error(transparent)]
    Inconsistent(Box<InconsistentDefinitions>),
    /// The anchor's `value:` is not text a number can be checked against.
    ///
    /// The metric is named here and the character fault is the `source`, which is the arrangement
    /// `sutura_domain::pinned::NotValidated::AnchorNotExecuted` already uses: this variant says
    /// which document to open, and whoever renders it walks the chain for which character to look
    /// for. Reported per metric rather than per field because a metric document declares one anchor.
    #[error("metric {metric}'s anchor value is not usable as one")]
    AnchorValue {
        metric: MetricName,
        #[source]
        cause: InvalidDimensionValue,
    },
    /// The metric's `answer_label:` is not a usable label.
    #[error("metric {metric}'s answer label is not usable")]
    AnswerLabel {
        metric: MetricName,
        #[source]
        cause: InvalidAnswerLabel,
    },
    /// A dimension's `answer_label:` is not a usable label.
    #[error("metric {metric}'s dimension {dimension} declares an answer label that is not usable")]
    DimensionAnswerLabel {
        metric: MetricName,
        dimension: DimensionName,
        #[source]
        cause: InvalidAnswerLabel,
    },
    /// The metric is named like the time bucket's label and declares no label of its own. A label
    /// never spells it, so this is the only way the domain's refusal arises from a document. The
    /// dimension's twin is [`LocalCatalogError::DimensionShadowsTimeBucket`](crate::LocalCatalogError::DimensionShadowsTimeBucket), because the
    /// domain checks a dimension against the bucket only once the whole catalog is assembled.
    #[error(
        "metric {metric} is named {TIME_BUCKET_LABEL}, which is the label the time bucket is projected under; declare an `answer_label:` to keep the name"
    )]
    MetricShadowsTimeBucket { metric: MetricName },
    /// The `audience:` declaration is not a usable one - `docs/adr/0028`.
    #[error("metric {metric}'s audience declaration is not usable as one")]
    Audience {
        metric: MetricName,
        #[source]
        cause: InvalidAudienceDeclaration,
    },
    /// The `shared_calendar:` list is empty or names a model twice.
    #[error("metric {metric}'s shared calendar list is not usable")]
    SharedCalendars {
        metric: MetricName,
        #[source]
        cause: InvalidSharedCalendars,
    },
    /// A dimension's `via:` chain names nothing.
    ///
    /// The domain's `ViaChain::of` refuses the empty chain; this is where the refusal learns which
    /// document to open, the same arrangement `Self::AnchorValue` uses. The refused chain is the
    /// `source`, though `ViaChain::of` has one reason to refuse and this is it - so the chain
    /// carries what the renderers walk without naming what is already spelled in the message.
    #[error("metric {metric}'s dimension {dimension} declares a via chain with no relationship in it")]
    EmptyChain {
        metric: MetricName,
        dimension: DimensionName,
        #[source]
        cause: InvalidViaChain,
    },
}

impl MetricDoc {
    pub fn into_domain(self, description: Description) -> Result<Metric, InvalidMetricDocument> {
        let shared_calendars = self
            .shared_calendar
            .map(SharedCalendars::parse)
            .transpose()
            .map_err(|cause| InvalidMetricDocument::SharedCalendars {
                metric: self.name.clone(),
                cause,
            })?;
        // A vector, handed on as a vector. This loop used to build a map and refuse a repeat in it,
        // which was a check the DataHub adapter did not have - see `InvalidMetricDocument`.
        let mut dimensions: Vec<Dimension> = Vec::with_capacity(self.dimensions.len());
        for doc in self.dimensions {
            let via = match doc.via.map(ViaDoc::into_chain) {
                Some(chain) => Some(chain.map_err(|cause| InvalidMetricDocument::EmptyChain {
                    metric: self.name.clone(),
                    dimension: doc.name.clone(),
                    cause,
                })?),
                None => None,
            };
            let label = doc
                .answer_label
                .as_deref()
                .map(AnswerLabel::parse)
                .transpose()
                .map_err(|cause| InvalidMetricDocument::DimensionAnswerLabel {
                    metric: self.name.clone(),
                    dimension: doc.name.clone(),
                    cause,
                })?;
            let dimension = Dimension::new(doc.name, doc.column, via, doc.values, doc.description);
            dimensions.push(match label {
                Some(label) => dimension.with_answer_label(label),
                None => dimension,
            });
        }
        let label = self
            .answer_label
            .as_deref()
            .map(AnswerLabel::parse)
            .transpose()
            .map_err(|cause| InvalidMetricDocument::AnswerLabel {
                metric: self.name.clone(),
                cause,
            })?;
        let anchor = self
            .anchor
            .map(AnchorDoc::into_domain)
            .transpose()
            .map_err(|cause| InvalidMetricDocument::AnchorValue {
                metric: self.name.clone(),
                cause,
            })?;
        let audience = self.audience.into_domain().map_err(|cause| InvalidMetricDocument::Audience {
            metric: self.name.clone(),
            cause,
        })?;
        let computation = Computation::assemble(self.measure, self.authored_sql).map_err(InvalidMetricDocument::Computation)?;
        let identity = MetricIdentity::from(self.name);
        Metric::new(
            match label {
                Some(label) => identity.answered_as(label),
                None => identity,
            },
            self.model,
            computation,
            self.required_filters,
            self.time_column,
            self.grains,
            dimensions,
            anchor,
            description,
            audience,
        )
        .map(|metric| match shared_calendars {
            Some(calendars) => metric.with_shared_calendars(calendars),
            None => metric,
        })
        .map_err(InvalidMetricDocument::from_domain)
    }
}

impl InvalidMetricDocument {
    /// The domain's refusal, with the time-bucket one worded for a document: it can only come from a
    /// metric with no `answer_label:`, because a label parses only if it does not spell the bucket's.
    fn from_domain(cause: InconsistentDefinitions) -> Self {
        match cause {
            InconsistentDefinitions::MetricShadowsTimeBucket { metric } => Self::MetricShadowsTimeBucket { metric },
            other => Self::Inconsistent(Box::new(other)),
        }
    }
}

#[cfg(test)]
#[path = "document/tests.rs"]
mod tests;

#[cfg(test)]
#[path = "document/relationship_tests.rs"]
mod relationship_tests;

#[cfg(test)]
mod raw_prefilter_tests;

#[cfg(test)]
mod collation_tests;

#[cfg(test)]
mod cube_case_tests;
