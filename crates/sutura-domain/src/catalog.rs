//! What a catalog says: models, the relationships between them, and the metrics defined over them.
//!
//! These are the types every `SemanticCatalog` adapter produces, and [`Definitions::assemble`] is
//! the one place their cross-references are checked. That matters more than it looks: a directory of
//! files and a metadata service over HTTP disagree about almost everything except this, so a check
//! that lived in an adapter would be a check the other adapter did not have. Two adapters reading
//! the same content must produce the same [`Definitions`] or one of them is wrong, and the golden
//! suite asserts exactly that.
//!
//! Nothing here parses or renders SQL. A [`Computation`] may hold catalog-authored text as written;
//! the compile that would validate it lives in `sutura-sql`, and nothing published calls it - a
//! bundle carrying such a metric is refused at boot. See `docs/adr/0001-first-party-semantic-models.md`
//! and `docs/adr/0004-a-named-escape-hatch-for-authored-sql.md`.

use std::collections::{BTreeMap, BTreeSet};

// Three files rather than one, because `cargo xtask max-lines` fails at a thousand lines under
// `crates/` and cannot be exempted. `authored` holds the character-level parse of the fields in this
// module that are prose rather than structure, `consistency` holds the cross-reference checks and
// the assembled `Definitions` they gate, and this file holds the declarations. The names stay where
// they were - a caller still writes `sutura_domain::catalog::DimensionValue` - because the module is
// the unit of API and the files are not.
mod answer_label;
mod audience;
mod authored;
mod bigquery_database_id;
mod bounds;
mod calendar;
mod collation;
mod consistency;
mod datahub_platform;
#[cfg(feature = "fixtures")]
mod discovery_fixture;
mod view_facets;
#[cfg(feature = "fixtures")]
pub use discovery_fixture::metadata_bundle;
mod facets;
pub use facets::{ForeignKey, IncidentCount, IncidentKind, ModelFacets};
#[cfg(feature = "fixtures")]
mod answer_label_fixture;
#[cfg(feature = "fixtures")]
pub use answer_label_fixture::answer_label_bundle;
#[cfg(feature = "fixtures")]
mod lineage_fixture;
#[cfg(feature = "fixtures")]
pub use lineage_fixture::lineage_bundle;
mod lineage;
pub use lineage::{
    ColumnLineage, Confidence, InvalidConfidence, Lineage, LineageField, LineageKind, Sibling, Siblings, UpstreamModel,
};
mod labels;
mod metric;
pub mod metric_document;
mod pattern;
mod platform_instance;
mod precedence;
mod prefilter_eligibility;
mod raw_prefilter;
mod relationship;
mod search;
mod structured_property;
mod text;
mod unlinked;
pub use datahub_platform::{DataHubPlatform, InvalidDataHubPlatform};
pub use platform_instance::{InvalidPlatformInstanceKey, PlatformInstanceKey};
pub use prefilter_eligibility::{PrefilterIneligible, eligible, preserves};
pub use raw_prefilter::{PrefilterCapability, RawPrefilter};
pub use relationship::{InvalidComparison, InvalidJoinKeys, InvalidViaChain, JoinKey, JoinKeys, Relationship, ViaChain};
pub use search::{
    CatalogSearch, CatalogSearchError, CatalogSearchFacet, CatalogSearchFacetCounts, CatalogSearchFacetCoverage,
    CatalogSearchFilter, CatalogSearchHit, CatalogSearchPage, CatalogSearchRefusal, CatalogSearchRequest, CatalogSearchScore,
    CatalogSearchSubtype, MAX_CATALOG_SEARCH_PAGE_SIZE, MAX_CATALOG_SEARCH_QUERY_BYTES,
};
pub use structured_property::{
    InvalidStructuredPropertyName, InvalidStructuredPropertyPolicy, MAX_STRUCTURED_PROPERTY_NAME_BYTES, StructuredProperty,
    StructuredPropertyName, StructuredPropertyPolicy,
};
pub use text::{InvalidTextPolicy, MaxTextBytes, Redaction, TextPolicy};
pub use view_facets::{
    ContainerRef, DEFAULT_VIEW_DEFINITION_BYTES, InvalidViewDefinitionCap, MAX_CUSTOM_PROPERTIES, MAX_CUSTOM_PROPERTY_KEY_BYTES,
    MAX_FACET_TEXT_BYTES, VIEW_DEFINITION_BYTES_CEILING, ViewDefinition, ViewDefinitionCap, ViewFacet, ViewFacetPolicy,
    ViewFacets,
};

pub use answer_label::{AnswerLabel, InvalidAnswerLabel};
pub use audience::{Audience, AudienceGrant, GrantedAudiences, InvalidAudienceGrant};
pub use authored::{
    AnchorValue, ColumnType, Description, DimensionValue, InvalidColumnType, InvalidDescription, InvalidDimensionValue,
    MAX_COLUMN_TYPE_CHARS, MAX_DESCRIPTION_BYTES, MAX_DESCRIPTION_LINES, MAX_DIMENSION_VALUE_CHARS,
};
pub use bigquery_database_id::{BigQueryDatabaseId, InvalidBigQueryDatabaseId};
pub use bounds::{DEFAULT_DEFINITIONS_BYTES, DEFINITIONS_BYTES_CEILING, DefinitionsByteBound, InvalidDefinitionsByteBound};
pub use calendar::{InvalidSharedCalendars, SharedCalendars};
pub use collation::{COLLATION_METADATA_KEY, Collation, CollationName, InvalidCollationName, MAX_COLLATION_NAME_CHARS};
pub use consistency::{Definitions, InconsistentDefinitions};
pub use metric::MetricIdentity;
pub use pattern::{
    DictionaryInclude, DictionaryPattern, DictionarySelection, EmptyTablePolicy, InvalidDictionaryPattern,
    InvalidDictionarySelection, UnsupportedColumnPolicy,
};
pub use precedence::CatalogPrecedence;
pub use unlinked::UnlinkedContribution;

use crate::calendar::TimeRange;
use crate::expression::Computation;
use crate::measure::RequiredFilter;
use crate::model::{
    ColumnName, DimensionName, Grain, MetricName, ModelName, ModelTable, RelationshipName, SourceName, TableName,
};

/// The label a generated projection gives the truncated time column.
///
/// It lives here rather than in the compiler because it is part of the result schema, which is a
/// contract, and because [`Definitions::assemble`] has to know it: a dimension by this name would
/// produce two columns with one label, and a caller reading a result by name would get whichever
/// the data system listed first.
pub const TIME_BUCKET_LABEL: &str = "period";

/// The most values one dimension may declare.
///
/// **Measured before it was chosen, and it is the count that was missing rather than the length.**
/// The largest allowlist in this repository's example catalog is `region`, with five values, and the
/// next largest is `product_family` with four. Nothing here declares more than five, and the
/// question this bound answers is what a REVIEWED allowlist can plausibly be: 64 is twelve times the
/// largest one written here and four times the sixteen German federal states, which is the largest
/// enumeration a person writes out by hand in one line of a document. A dimension needing two
/// hundred country codes is not an allowlist somebody read; it is a lookup table, and it wants a
/// mechanism that does not put every entry into an agent's prompt.
///
/// Argued the way [`crate::query::MAX_RANGE_DAYS`] is argued, including about what it does not bound.
/// **The number that matters is the product of this and [`MAX_DIMENSION_VALUE_CHARS`]**, because
/// `sutura_app::prompt` lists every declared value of a dimension on one line of the document an
/// agent reads: 64 values of 64 characters is 4 KiB, the same order as
/// [`crate::knowledge::MAX_NOTE_BODY_BYTES`], so one dimension's value list is bounded by about what
/// one note body is. Per-value caps alone let N conforming values do what one oversized value cannot,
/// which is the same argument [`crate::knowledge::MAX_KNOWLEDGE_BYTES`] makes for notes.
///
/// What it does not bound, said plainly. It bounds ONE dimension: nothing here caps how many
/// dimensions a metric declares or how many metrics a catalog holds. [`DefinitionsByteBound`] is
/// the fix for that other half.
pub const MAX_VALUES_PER_DIMENSION: usize = 64;

/// Retired name for [`DEFAULT_DEFINITIONS_BYTES`], kept so base-pinned tests still resolve it.
pub const MAX_DEFINITIONS_BYTES: usize = DEFAULT_DEFINITIONS_BYTES;

/// One column a [`Model`] exposes: its name, and what a source's own dictionary says about it.
///
/// `data_type` and `description` are independent of each other and both optional - a database
/// dictionary types every column and comments few of them, a Table Schema descriptor may type a
/// field and describe none. `nullable` is likewise a source's own claim, read and stored, never
/// derived from anything else here.
///
/// **`data_type` is descriptive text.** It is a quote of what the source called the column -
/// `"STRING"`, `"character varying"`, `"NUMERIC(38,9)"` - for a person reading the catalog. The one
/// branch on it is `LinkKind::declared`, which reads it only to REFUSE a federated join or a pair of
/// shared calendars across kinds; `sutura_sql` has its own closed vocabulary for what a statement may execute, and
/// [`ColumnType`]'s own doc names review as what holds "never a cast", not the type system, because
/// nothing here stops another reader of [`Self::data_type`] from treating it as one.
///
/// **Column prose is parsed and pinned.** The opt-in physical-schema listing quotes it under
/// `prompt.catalog_prose`; a deployment omitting catalog prose omits it on both prompt and tool.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Column {
    name: ColumnName,
    data_type: Option<ColumnType>,
    description: Description,
    nullable: Option<bool>,
    #[serde(skip_serializing_if = "TextPolicy::is_empty")]
    text: TextPolicy,
    #[serde(skip_serializing_if = "Collation::is_unknown")]
    collation: Collation,
}

/// A column [`Column::from_metadata`] refused: the name it was handed, returned beside the
/// [`InvalidDescription`] that refused it, so a caller that reports the column keeps no copy of the
/// name aside for it.
#[derive(Debug, thiserror::Error)]
#[error("column {column}'s description is not usable")]
pub struct ColumnRefusal {
    column: ColumnName,
    #[source]
    cause: InvalidDescription,
}

impl ColumnRefusal {
    /// The name and the refusal, owned - for a caller that reports both in an error of its own.
    #[inline]
    #[must_use]
    pub fn into_parts(self) -> (ColumnName, InvalidDescription) {
        (self.column, self.cause)
    }
}

impl Column {
    pub const fn new(name: ColumnName, data_type: Option<ColumnType>, description: Description, nullable: Option<bool>) -> Self {
        Self {
            name,
            data_type,
            description,
            nullable,
            text: TextPolicy::empty(),
            collation: Collation::Unknown,
        }
    }

    /// Records how the source compares this column's text. [`Collation::Unknown`] unless a reader or
    /// an author said otherwise, and Unknown is never binary.
    #[must_use]
    pub fn with_collation(mut self, collation: Collation) -> Self {
        self.collation = collation;
        self
    }

    #[inline]
    pub const fn collation(&self) -> &Collation {
        &self.collation
    }

    #[must_use]
    pub fn with_text_policy(mut self, text: TextPolicy) -> Self {
        self.text = text;
        self
    }

    pub const fn text_policy(&self) -> &TextPolicy {
        &self.text
    }

    #[inline]
    pub const fn name(&self) -> &ColumnName {
        &self.name
    }

    #[inline]
    pub const fn data_type(&self) -> Option<&ColumnType> {
        self.data_type.as_ref()
    }

    #[inline]
    pub fn description(&self) -> &str {
        self.description.as_str()
    }

    #[inline]
    pub const fn nullable(&self) -> Option<bool> {
        self.nullable
    }

    /// Builds a column from raw type/description text an adapter read off its own source, so the
    /// "a type is dropped rather than refused, a description still refuses" rule lives once rather
    /// than once per catalog adapter.
    ///
    /// **The two fields are held to different rules on purpose, and this is where that shows.** A
    /// type that fails [`ColumnType::parse`] is dropped - `data_type` becomes `None`, the load
    /// continues - per that type's own doc: nothing renders it, so refusing the whole catalog over
    /// text nothing reads would cost more than it protects. A description that fails
    /// [`Description::parse`] still refuses: it is prose a person or an agent may eventually read,
    /// held to the same rule every other quoted description in this crate is.
    ///
    /// `nullable` is carried through unchanged - there is nothing to parse or drop, only
    /// `sutura-catalog-local`'s long column form has a source for it, and every other caller passes
    /// `None`.
    ///
    /// # Errors
    ///
    /// [`ColumnRefusal`], if `description` is `Some` and not usable: the [`InvalidDescription`] with
    /// `name` handed back beside it.
    pub fn from_metadata(
        name: ColumnName,
        data_type: Option<&str>,
        description: Option<&str>,
        nullable: Option<bool>,
    ) -> Result<Self, ColumnRefusal> {
        let data_type = data_type.and_then(|raw| ColumnType::parse(raw).ok());
        let description = match description.map(Description::parse).transpose() {
            Ok(parsed) => parsed.unwrap_or_default(),
            Err(cause) => return Err(ColumnRefusal { column: name, cause }),
        };
        Ok(Self::new(name, data_type, description, nullable))
    }
}

/// A bare column: a name with no type, no prose and no nullability claim.
///
/// What every caller that has only ever named a column set means, and what lets [`Model::new`]
/// accept a plain `BTreeSet<ColumnName>` unchanged.
impl From<ColumnName> for Column {
    fn from(name: ColumnName) -> Self {
        Self::new(name, None, Description::default(), None)
    }
}

/// One physical table, and what the catalog knows about it.
///
/// `columns` is keyed by name because it is only ever asked "does this column exist, and what does
/// it look like" - declaring it at all is what lets a dimension naming a column that is not there be
/// a refusal from the pinned bundle instead of an error from the data system, which is the difference
/// between a governed answer and a stack trace.
///
/// `primary_key` is evidence a source's own dictionary supplied, not a cardinality rule: no join
/// type is inferred from it, and [`Relationship`]'s own `JoinType` is unaffected either way.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Model {
    name: ModelName,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<SourceName>,
    table: ModelTable,
    columns: BTreeMap<ColumnName, Column>,
    primary_key: BTreeSet<ColumnName>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    tags: BTreeSet<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    terms: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    owners: Vec<String>,
    #[serde(flatten)]
    facets: ModelFacets,
    #[serde(skip_serializing_if = "Lineage::is_empty")]
    lineage: Lineage,
    #[serde(skip_serializing_if = "Siblings::is_empty")]
    siblings: Siblings,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    structured_properties: Vec<StructuredProperty>,
    #[serde(flatten)]
    view_facets: ViewFacets,
    description: Description,
    #[serde(skip_serializing_if = "Option::is_none")]
    audience: Option<Audience>,
}

impl Model {
    /// A model over one physical table, wherever that table lives.
    ///
    /// A metadata-only table never receives a source binding, even when passed to this
    /// constructor. An adapter that needs to reject such input before construction can parse
    /// it as an [`ExecutableModelTable`](crate::model::ExecutableModelTable).
    ///
    /// **`columns` takes anything a [`Column`] comes from, not a `Vec<Column>`.** A
    /// `BTreeSet<ColumnName>` is still what most callers here have, and [`Column`]'s `From<ColumnName>`
    /// is what lets it keep compiling unchanged. A duplicate column name silently keeps the last
    /// entry rather than refusing - unlike [`Metric::new`]'s dimensions, a model's columns come from a
    /// physical dictionary rather than an author's declaration, and a real table cannot have two
    /// columns with one name.
    pub fn new<C>(
        name: ModelName,
        source: SourceName,
        table: impl Into<ModelTable>,
        columns: impl IntoIterator<Item = C>,
        description: Description,
    ) -> Self
    where
        C: Into<Column>,
    {
        let mut model = Self::discovery_only(name, table, columns, description);
        if model.table.as_metadata_only_name().is_none() {
            model.source = Some(source);
        }
        model
    }

    /// A physical model discovered for catalog browsing, with no executable data source.
    #[must_use]
    pub fn discovery_only<C>(
        name: ModelName,
        table: impl Into<ModelTable>,
        columns: impl IntoIterator<Item = C>,
        description: Description,
    ) -> Self
    where
        C: Into<Column>,
    {
        Self {
            name,
            source: None,
            table: table.into(),
            columns: columns
                .into_iter()
                .map(Into::into)
                .map(|column: Column| (column.name.clone(), column))
                .collect(),
            primary_key: BTreeSet::new(),
            tags: BTreeSet::new(),
            terms: Vec::new(),
            owners: Vec::new(),
            facets: ModelFacets::default(),
            lineage: Lineage::default(),
            siblings: Siblings::default(),
            structured_properties: Vec::new(),
            view_facets: ViewFacets::default(),
            description,
            audience: None,
        }
    }

    /// Declares who may see this model: in an opted-in physical-schema listing, and in a glossary
    /// entry that names the model or one of its columns. The second does not depend on
    /// `prompt.list_physical_schema`. A model that declares none is shown to no caller-scoped view.
    #[must_use]
    pub fn with_audience(mut self, audience: Audience) -> Self {
        self.audience = Some(audience);
        self
    }

    #[inline]
    pub const fn audience(&self) -> Option<&Audience> {
        self.audience.as_ref()
    }

    /// Declares which of this model's columns a source's own dictionary marks as its primary key.
    ///
    /// Evidence only, per the type's own doc: refused if it names a column this model does not
    /// declare, checked here rather than later in [`Definitions::assemble`] so a `Model` with a
    /// dangling key cannot be built at all - the same "unrepresentable over checked" argument
    /// [`Metric::new`]'s own duplicate-dimension check makes, applied one level down.
    ///
    /// **What this does NOT check: that the key is actually unique in the source's data.** A
    /// database dictionary's own constraint is checked by the database; an author writing this by
    /// hand in a markdown document is not, and never was - a key can name real columns and still be
    /// wrong about which of them are unique together. `crates/sutura-domain` opens no data system
    /// and reads no rows, so there is nothing here that could check that, and stating so is the
    /// whole of what this note can do about it.
    ///
    /// # Errors
    ///
    /// [`InconsistentDefinitions::UnknownPrimaryKeyColumn`], naming the first column that is not
    /// one of this model's own.
    pub fn with_primary_key(
        mut self,
        primary_key: impl IntoIterator<Item = ColumnName>,
    ) -> Result<Self, InconsistentDefinitions> {
        let primary_key: BTreeSet<ColumnName> = primary_key.into_iter().collect();
        for column in &primary_key {
            if !self.has_column(column) {
                return Err(InconsistentDefinitions::UnknownPrimaryKeyColumn {
                    model: self.name,
                    column: column.clone(),
                });
            }
        }
        self.primary_key = primary_key;
        Ok(self)
    }

    /// Declares the catalog tags attached to this model.
    #[must_use]
    pub fn with_tags(mut self, tags: impl IntoIterator<Item = String>) -> Self {
        self.tags = tags.into_iter().collect();
        self
    }

    #[inline]
    pub fn tags(&self) -> impl Iterator<Item = &str> {
        self.tags.iter().map(String::as_str)
    }

    #[must_use]
    pub fn with_discovery_annotations(
        mut self,
        terms: impl IntoIterator<Item = String>,
        owners: impl IntoIterator<Item = String>,
    ) -> Self {
        self.terms = terms.into_iter().collect();
        self.owners = owners.into_iter().collect();
        self
    }

    /// Declares what this model is derived from and which models hold the same data. Descriptive
    /// only - see [`Lineage`].
    #[must_use]
    pub fn with_lineage(mut self, lineage: Lineage, siblings: Siblings) -> Self {
        self.lineage = lineage;
        self.siblings = siblings;
        self
    }

    #[must_use]
    pub const fn lineage(&self) -> &Lineage {
        &self.lineage
    }

    #[must_use]
    pub const fn siblings(&self) -> &Siblings {
        &self.siblings
    }

    #[must_use]
    pub fn with_facets(mut self, facets: ModelFacets) -> Self {
        self.facets = facets;
        self
    }

    #[must_use]
    pub const fn facets(&self) -> &ModelFacets {
        &self.facets
    }

    #[must_use]
    pub fn with_view_facets(mut self, view_facets: ViewFacets) -> Self {
        self.view_facets = view_facets;
        self
    }

    #[must_use]
    pub const fn view_facets(&self) -> &ViewFacets {
        &self.view_facets
    }

    #[must_use]
    pub fn terms(&self) -> &[String] {
        &self.terms
    }

    #[must_use]
    pub fn owners(&self) -> &[String] {
        &self.owners
    }

    #[must_use]
    pub fn with_structured_properties(mut self, properties: Vec<StructuredProperty>) -> Self {
        self.structured_properties = properties;
        self
    }

    #[must_use]
    pub fn structured_properties(&self) -> &[StructuredProperty] {
        &self.structured_properties
    }

    #[inline]
    pub const fn name(&self) -> &ModelName {
        &self.name
    }

    #[inline]
    pub const fn source(&self) -> Option<&SourceName> {
        self.source.as_ref()
    }

    /// Where the table lives: a database path, or a file inside a files source's root - see
    /// [`ModelTable`] for the two shapes and why they are not one type.
    ///
    /// Read [`Self::table_name`] instead wherever what is wanted is the name a column is qualified by
    /// or the name a file-registering engine registers under - that reading is the same for both
    /// variants. A caller that needs the database path specifically, and must refuse an
    /// object-store model rather than render its key into a `FROM` clause, matches
    /// [`ModelTable::as_qualified`].
    #[inline]
    pub const fn table(&self) -> &ModelTable {
        &self.table
    }

    /// The original dataset name for a discovery-only model.
    #[inline]
    pub const fn metadata_name(&self) -> Option<&crate::model::MetadataName> {
        self.table.as_metadata_only_name()
    }

    /// Field paths retained outside queryable column identifiers.
    #[inline]
    pub fn metadata_columns(&self) -> &[crate::model::MetadataColumn] {
        self.table.metadata_columns()
    }

    /// One exact metadata field path, if retained.
    #[inline]
    pub fn metadata_column(&self, name: &str) -> Option<&crate::model::MetadataColumn> {
        self.metadata_columns().iter().find(|column| column.name().as_str() == name)
    }

    /// The table's own name, without whatever sits above it.
    #[inline]
    pub const fn table_name(&self) -> &TableName {
        self.table.name()
    }

    /// Every column this model exposes, each with whatever a source claimed about it.
    #[inline]
    pub fn columns(&self) -> impl ExactSizeIterator<Item = &Column> {
        self.columns.values()
    }

    /// One column by name, if this model declares it.
    #[inline]
    pub fn column(&self, name: &ColumnName) -> Option<&Column> {
        self.columns.get(name)
    }

    /// Which of this model's columns a source's own dictionary marked as its primary key. Evidence
    /// only - see [`Self::with_primary_key`].
    #[inline]
    pub const fn primary_key(&self) -> &BTreeSet<ColumnName> {
        &self.primary_key
    }

    #[inline]
    pub fn description(&self) -> &str {
        self.description.as_str()
    }

    #[inline]
    pub fn has_column(&self, column: &ColumnName) -> bool {
        self.columns.contains_key(column)
            || (self.source.is_none()
                && self
                    .table
                    .metadata_columns()
                    .iter()
                    .any(|field| field.name().as_str() == column.as_str()))
    }
}

/// An attribute a metric declares it can be broken down by.
///
/// `via` is `None` for a column on the metric's own model and `Some` for one reached through one
/// declared relationship - or through a chain of them, in the order the author wrote them. The
/// order is load-bearing: hop N's origin must be hop N-1's target, so a chain is a single path and
/// not a set of relationships, and the planner renders the joins in that order rather than choosing
/// one. **Every hop is refused if it could duplicate rows, and a chain crosses a data system
/// boundary at most once, at any hop**: the hops before the crossing join on the metric's own
/// source, the crossing hop is the one link the federated plan carries, and the hops after it join
/// inside the lookup leg's statement on the system the chain crossed to. A later hop that lands
/// anywhere else - back on the metric's own source or on a third - is refused. So an accepted chain
/// is wholly local or crosses once and stays, which are the shapes the plan layer can render, and no
/// accepted hop changes what a measure sees. **The limit next to the claim:** that is
/// [`Definitions::assemble`]'s check, so it holds for a bundle that was assembled here;
/// `sutura_semantic`'s plan stage asks the same question again over the resolved chain, because a
/// load check alone is one edit away from being bypassed.
///
/// `allowed_values` is what makes a dimension filterable. `None` means it can be grouped by and not
/// filtered: a filter needs an allowlist, because the alternative is comparing against a value the
/// caller supplied, and the pinned bundle is the only thing entitled to say which values exist.
///
/// **Every entry is a [`DimensionValue`], and how many there may be is
/// [`MAX_VALUES_PER_DIMENSION`].** Both are new, and both close the same hole: this was
/// `Option<BTreeSet<String>>` read straight out of a YAML document, and `sutura_app::prompt`
/// interpolates the whole list into the line of an agent-facing document that tells an agent what it
/// may filter on. A value with an invisible code point in it made that line read as something other
/// than what it said; an unbounded count made it as long as an author liked. The character rule is
/// the type's and the count rule is [`Definitions::assemble`]'s, because a count is not a fact about
/// one value.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Dimension {
    name: DimensionName,
    column: ColumnName,
    via: Option<ViaChain>,
    allowed_values: Option<BTreeSet<DimensionValue>>,
    description: Description,
    /// The label an answer carries this dimension under when it is not the name. Absent from the
    /// serialized form when `None`, so a definition that declares none keeps its digest.
    #[serde(skip_serializing_if = "Option::is_none")]
    answer_label: Option<AnswerLabel>,
}

impl Dimension {
    pub const fn new(
        name: DimensionName,
        column: ColumnName,
        via: Option<ViaChain>,
        allowed_values: Option<BTreeSet<DimensionValue>>,
        description: Description,
    ) -> Self {
        Self {
            name,
            column,
            via,
            allowed_values,
            description,
            answer_label: None,
        }
    }

    /// The same dimension, answered under `label` while still asked for by its name.
    ///
    /// [`Metric::new`] and [`Definitions::assemble`] refuse a label that collides with a neighbour,
    /// because only they see the neighbours.
    #[must_use]
    pub fn with_answer_label(mut self, label: AnswerLabel) -> Self {
        self.answer_label = Some(label);
        self
    }

    #[inline]
    pub const fn name(&self) -> &DimensionName {
        &self.name
    }

    /// The label this dimension is projected under in an answer: the declared one, else the name.
    #[inline]
    pub fn answer_label(&self) -> &str {
        self.answer_label.as_ref().map_or(self.name.as_str(), AnswerLabel::as_str)
    }

    /// The answer label, only where it differs from the name. See [`Metric::renamed_answer_label`].
    #[inline]
    pub fn renamed_answer_label(&self) -> Option<&str> {
        Some(self.answer_label()).filter(|label| *label != self.name.as_str())
    }

    #[inline]
    pub const fn column(&self) -> &ColumnName {
        &self.column
    }

    /// The chain the dimension is reached through, in declared order, or nothing for a column on
    /// the metric's own model. Read the hops off the slice - a `&[RelationshipName]` is what every
    /// consumer of this field walks, and nothing else in the field is theirs. Not a `const fn`:
    /// `ViaChain::as_slice` returns a reference out of a `Vec`, which `const` cannot do.
    #[inline]
    pub fn via(&self) -> Option<&[RelationshipName]> {
        self.via.as_ref().map(ViaChain::as_slice)
    }

    #[inline]
    pub const fn allowed_values(&self) -> Option<&BTreeSet<DimensionValue>> {
        self.allowed_values.as_ref()
    }

    #[inline]
    pub fn description(&self) -> &str {
        self.description.as_str()
    }

    /// May this dimension be filtered on at all?
    ///
    /// Read from the presence of an allowlist rather than from a separate flag, so the two cannot
    /// disagree: a `filterable: true` beside an empty allowlist would be a dimension that permits
    /// filtering and permits no value.
    #[inline]
    pub const fn is_filterable(&self) -> bool {
        self.allowed_values.is_some()
    }

    /// Is `value` one the bundle declares?
    ///
    /// A dimension with no allowlist answers `false` for everything, which is the safe direction:
    /// the caller gets `DimensionNotFilterable` rather than a query.
    ///
    /// Takes a [`DimensionValue`] rather than a `&str`, so the two sides of the comparison are the
    /// same type: a caller's value is parsed by [`DimensionValue::parse`] at the wire boundary the way
    /// their metric name is parsed by [`MetricName::parse`](crate::model::MetricName::parse), and text
    /// that could not have been declared never reaches this comparison to be found absent from it.
    pub fn permits(&self, value: &DimensionValue) -> bool {
        self.allowed_values.as_ref().is_some_and(|values| values.contains(value))
    }
}

/// A number a metric is expected to produce, so that "it still means what it claimed" is checkable.
///
/// The value is text rather than a float on purpose. It is compared against the canonical rendering
/// of what the data system returned, and a float would make the comparison depend on how two
/// languages happen to print the same bits.
///
/// **Text, and now parsed text.** It was a `String` behind a `const` constructor written by both
/// catalog adapters, which made it the one authored scalar that entered this crate with no character
/// rule on it - see [`AnchorValue`] for the channel that closes and what it deliberately still does
/// not check. No `Deserialize`: nothing deserializes an `Anchor`, because each adapter deserializes
/// its own document shape and converts, so the derive was a public surface with no caller and one
/// more path into a private field.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Anchor {
    range: TimeRange,
    value: AnchorValue,
}

impl Anchor {
    pub const fn new(range: TimeRange, value: AnchorValue) -> Self {
        Self { range, value }
    }

    #[inline]
    pub const fn range(&self) -> TimeRange {
        self.range
    }

    /// The certified number as text.
    ///
    /// A `&str` rather than a `&AnchorValue`, because every caller either compares it against a
    /// rendered cell or prints it - and both want the text. **Whoever prints it uses `{:?}`**, for
    /// the reason [`RequiredFilter`]'s `Display` gives: quoting is what makes spacing visible in a
    /// line a person reads to decide whether a metric still means what it claimed.
    #[inline]
    pub fn value(&self) -> &str {
        self.value.as_str()
    }
}

/// A certified metric: one computation over one model, and the shapes of question it will answer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Metric {
    name: MetricName,
    /// The label an answer carries this metric under when it is not the name. Absent from the
    /// serialized form when `None`, so a definition that declares none keeps its digest.
    #[serde(skip_serializing_if = "Option::is_none")]
    answer_label: Option<AnswerLabel>,
    model: ModelName,
    #[serde(flatten)]
    computation: Computation,
    /// Predicates that are part of what this metric MEANS, applied to every question about it.
    ///
    /// A caller cannot see, choose or remove one. `mrr` means revenue from active subscriptions, and
    /// a statement that omits that predicate returns a different number under the same name.
    required_filters: Vec<RequiredFilter>,
    time_column: ColumnName,
    grains: BTreeSet<Grain>,
    /// Keyed, because every reader asks it "is this dimension declared, and what is it". The
    /// CONSTRUCTOR takes a vector - see [`Metric::new`] for why the two differ, and for the two
    /// refusals that are only askable before the keying.
    dimensions: BTreeMap<DimensionName, Dimension>,
    anchor: Option<Anchor>,
    description: Description,
    /// Who may see this metric - `docs/adr/0028`. Under the digest, like everything else here: a
    /// classification change moves it exactly as a rename would.
    audience: Audience,
    /// The conformed time dimensions a cross-model ratio buckets its facts through
    /// (`telekom/sutura#780`, `docs/adr/0002`'s sixth amendment), one per data system a fact model
    /// lives on.
    ///
    /// `None` for a one-model metric, which buckets through its own `time_column`. `Some` lists
    /// calendar models; the consistency check at load requires, for the metric's own model and
    /// every cross-model ratio term's model, exactly one listed calendar on that model's source,
    /// reached through a declared relationship from the model. The bucket column is the metric's
    /// own `time_column` resolved against that calendar's table, so a `month`-grain question over
    /// two fact tables joined to one `dim_calendar` groups both legs by the calendar's `day`
    /// truncated to a month, and the combiner joins them on the link AND the bucket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shared_calendars: Option<SharedCalendars>,
}

#[cfg(test)]
mod object_store_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod prefilter_capability_tests;
#[cfg(test)]
mod raw_prefilter_tests;
