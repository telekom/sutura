//! The ingestion shape a [`super::AspectReader`] returns: what this adapter needs from `DataHub`.
//!
//! **These are not literally `DataHub`'s wire documents, and saying which is the point.** `DataHub`
//! serves aspects inside an `OpenAPI` v3 envelope with more fields than any one consumer cares about,
//! and a document that claims to be that envelope while refusing every field it does not name would
//! be a false promise the moment a real response arrived. So the shapes here are the adapter's own
//! canonical statement of the aspect CONTENT a reader must extract and decode - the decision side of
//! `docs/adr/0016`'s transport note - and `deny_unknown_fields` holds over THIS shape and over the
//! recorded fixtures a reader decodes, rather than over `DataHub`'s envelope. A real HTTP reader maps
//! the service's document into one of these, exactly as `sutura-exec-bigquery`'s transport decodes
//! into that crate's own `wire::document` shapes.
//!
//! The fields track the aspects `docs/adr/0016` measured: a `dataset`'s `schemaMetadata` and its
//! description aspects, a `semanticModel`'s relationships with their cardinality, and a `metric`'s
//! expression. Everything an adapter DECIDES below this shape is tested against a fake reader that
//! serves recorded documents, which is the port's own rule.
//!
//! `Cardinality` mirrors `DataHub`'s `ERModelRelationshipCardinality` (declared-and-empty in this
//! adapter, produced only by a deployment-defined dimension with a `via`), and `N_1`-to-`N_1` is
//! refused by the conversion rather than carried, because `JoinType` has no many-to-many shape - a
//! relationship nobody vouched for licenses nothing.
//!
//! The fields are private with constructors and accessors, per the workspace's `check-boundaries`
//! rule that a library crate's types are its contract. The guards are not in the constructors -
//! these are carriers of already-typed values, and where a value is untyped (a `column`, a
//! `model`) it is parsed during the conversion, not here - they are in the typed serde fields and
//! the two closedness claims (an unknown key is refused by `deny_unknown_fields`, a value that is
//! not a usable identifier is refused by the conversion's parse) that a `pub` field would let a
//! struct literal walk past.

use std::collections::BTreeMap;

use serde::Deserialize;

use sutura_domain::catalog::{Lineage, Siblings, StructuredProperty, ViewFacets};

pub use sutura_domain::catalog::metric_document::{SuturaAnchor, SuturaContent, SuturaDimension, ViaDoc};

mod column_metadata;
mod facets;
mod metric;
mod metric_content;
mod urn;
pub use metric_content::SuturaProperty;

pub use column_metadata::ColumnMetadata;
pub use facets::{DatasetFacets, ForeignKeyAspect};
pub use metric::{InvalidMetricUrn, MetricAspect, MetricUrn};
pub use urn::{DatasetUrn, InvalidDatasetUrn};

/// Everything a reader fetched, before any of it is converted.
///
/// `deny_unknown_fields` here too - the three aspect groups are the whole of what a reader must
/// extract, and a snapshot carrying a fourth is a reader this adapter has not been told to expect,
/// which is exactly the silent-acceptance the attribute exists to refuse on the nested shapes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    datasets: Vec<DatasetAspect>,
    relationships: Vec<RelationshipAspect>,
    /// Metric entities are read and reported, never converted - see [`super::DataHubCatalog`].
    metrics: Vec<MetricAspect>,
}

impl Snapshot {
    /// A snapshot assembled from the three kinds of aspect a reader fetched.
    pub const fn new(datasets: Vec<DatasetAspect>, relationships: Vec<RelationshipAspect>, metrics: Vec<MetricAspect>) -> Self {
        Self {
            datasets,
            relationships,
            metrics,
        }
    }

    #[inline]
    pub fn datasets(&self) -> &[DatasetAspect] {
        &self.datasets
    }

    #[inline]
    pub fn relationships(&self) -> &[RelationshipAspect] {
        &self.relationships
    }

    #[inline]
    pub fn metrics(&self) -> &[MetricAspect] {
        &self.metrics
    }
}

/// What a `dataset` entity supplies a model: its own urn, a table, its columns, the platform it
/// lives on, and a description.
///
/// It names no model: [`crate::DataHubCatalog`] reads the model name off the platform and the
/// table, so no reader chooses one.
///
/// `urn` is deserialized by hand (see the [`Deserialize`] impl below) rather than as a plain field,
/// because a recorded fixture that predates it has no `"urn"` key to default from with
/// `#[serde(default)]` alone - that attribute takes no arguments and cannot see the sibling
/// `platform`/`table` fields a derived fallback needs. `column_metadata` and `primary_key` are both
/// additive - see [`Self::with_column_metadata`] and [`Self::with_primary_key`] - rather than
/// [`Self::new`] parameters, so every existing fixture and test in this crate keeps compiling. Both
/// are `#[serde(default)]`, so a recorded document that predates either still deserializes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetAspect {
    urn: DatasetUrn,
    table: String,
    platform: String,
    columns: Vec<String>,
    description: String,
    column_metadata: BTreeMap<String, ColumnMetadata>,
    primary_key: Vec<String>,
    tags: Vec<String>,
    terms: Vec<String>,
    owners: Vec<String>,
    facets: DatasetFacets,
    view_facets: ViewFacets,
    lineage: Lineage,
    siblings: Siblings,
    structured_properties: Vec<StructuredProperty>,
    #[cfg(feature = "http")]
    data_contract: bool,
}

impl DatasetAspect {
    /// A dataset aspect. The urn is derived from `platform`/`table` - see [`DatasetUrn::derive`] -
    /// since no caller of this constructor carries `DataHub`'s own wire urn; a real HTTP read
    /// supplies the literal urn through the `Deserialize` impl below instead.
    #[must_use]
    pub fn new(table: String, platform: String, columns: Vec<String>, description: String) -> Self {
        let urn = DatasetUrn::derive(&platform, &table);
        Self {
            urn,
            table,
            platform,
            columns,
            description,
            column_metadata: BTreeMap::new(),
            primary_key: Vec::new(),
            tags: Vec::new(),
            terms: Vec::new(),
            owners: Vec::new(),
            facets: DatasetFacets::default(),
            view_facets: ViewFacets::default(),
            lineage: Lineage::default(),
            siblings: Siblings::default(),
            structured_properties: Vec::new(),
            #[cfg(feature = "http")]
            data_contract: false,
        }
    }

    /// Attaches per-column `nativeDataType`/`description` evidence, keyed by `fieldPath`.
    #[must_use]
    pub fn with_column_metadata(mut self, metadata: impl IntoIterator<Item = (String, ColumnMetadata)>) -> Self {
        self.column_metadata = metadata.into_iter().collect();
        self
    }

    /// Declares which fields `schemaMetadata` marks `isPartOfKey` - evidence only, the same as
    /// [`sutura_domain::catalog::Model::with_primary_key`], which is where this arrives once
    /// converted.
    #[must_use]
    pub fn with_primary_key(mut self, primary_key: Vec<String>) -> Self {
        self.primary_key = primary_key;
        self
    }

    /// Attaches the tag URNs in `DataHub`'s `globalTags` aspect.
    #[must_use]
    pub fn with_tags(mut self, tags: Vec<String>) -> Self {
        self.tags = tags;
        self
    }

    #[must_use]
    pub fn with_terms(mut self, terms: Vec<String>) -> Self {
        self.terms = terms;
        self
    }

    #[must_use]
    pub fn with_owners(mut self, owners: Vec<String>) -> Self {
        self.owners = owners;
        self
    }

    #[must_use]
    pub fn with_structured_properties(mut self, properties: Vec<StructuredProperty>) -> Self {
        self.structured_properties = properties;
        self
    }

    #[cfg(feature = "http")]
    pub(crate) const fn with_data_contract(mut self, present: bool) -> Self {
        self.data_contract = present;
        self
    }

    #[cfg(feature = "http")]
    pub(crate) const fn data_contract(&self) -> bool {
        self.data_contract
    }

    #[cfg(feature = "http")]
    pub(crate) fn set_owners(&mut self, owners: Vec<String>) {
        self.owners = owners;
    }

    #[must_use]
    pub fn with_facets(mut self, facets: DatasetFacets) -> Self {
        self.facets = facets;
        self
    }

    pub const fn facets(&self) -> &DatasetFacets {
        &self.facets
    }

    #[must_use]
    pub fn with_lineage(mut self, lineage: Lineage, siblings: Siblings) -> Self {
        self.lineage = lineage;
        self.siblings = siblings;
        self
    }

    /// Overrides the urn [`Self::new`] derived (always `,PROD)`), additive like
    /// [`Self::with_column_metadata`] - a test call site exercising a non-default `<env>` token or
    /// a specific urn prefix (`github.com/telekom/sutura#2138` part c's scope filters) is the only
    /// caller; a real read never needs it, since its urn already came off the wire.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn with_urn(mut self, urn: DatasetUrn) -> Self {
        self.urn = urn;
        self
    }

    /// `DataHub`'s own urn for this dataset - the literal wire urn when a real read supplied one,
    /// else [`DatasetUrn::derive`]'s recomputation of the same shape from `platform`/`table`.
    #[inline]
    pub const fn urn(&self) -> &DatasetUrn {
        &self.urn
    }

    #[inline]
    pub fn table(&self) -> &str {
        &self.table
    }

    #[inline]
    pub fn platform(&self) -> &str {
        &self.platform
    }

    #[inline]
    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    #[inline]
    pub fn description(&self) -> &str {
        &self.description
    }

    /// One column's type/description evidence, by `fieldPath`.
    #[inline]
    pub fn column_metadata(&self, column: &str) -> Option<&ColumnMetadata> {
        self.column_metadata.get(column)
    }

    /// Which fields `schemaMetadata` marks `isPartOfKey`.
    #[inline]
    pub fn primary_key(&self) -> &[String] {
        &self.primary_key
    }

    #[inline]
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    pub fn terms(&self) -> &[String] {
        &self.terms
    }

    pub fn owners(&self) -> &[String] {
        &self.owners
    }

    pub const fn lineage(&self) -> &Lineage {
        &self.lineage
    }

    pub const fn siblings(&self) -> &Siblings {
        &self.siblings
    }

    pub fn structured_properties(&self) -> &[StructuredProperty] {
        &self.structured_properties
    }
}

impl<'de> Deserialize<'de> for DatasetAspect {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            #[serde(default)]
            urn: Option<String>,
            table: String,
            platform: String,
            columns: Vec<String>,
            description: String,
            #[serde(default)]
            column_metadata: BTreeMap<String, ColumnMetadata>,
            #[serde(default)]
            primary_key: Vec<String>,
            #[serde(default)]
            tags: Vec<String>,
            #[serde(default)]
            terms: Vec<String>,
            #[serde(default)]
            owners: Vec<String>,
            #[serde(default)]
            facets: DatasetFacets,
            #[serde(default)]
            structured_properties: Vec<StructuredProperty>,
        }
        let raw = Raw::deserialize(deserializer)?;
        let urn = match raw.urn {
            Some(urn) => DatasetUrn::parse(&urn).map_err(serde::de::Error::custom)?,
            None => DatasetUrn::derive(&raw.platform, &raw.table),
        };
        Ok(Self {
            urn,
            table: raw.table,
            platform: raw.platform,
            columns: raw.columns,
            description: raw.description,
            column_metadata: raw.column_metadata,
            primary_key: raw.primary_key,
            tags: raw.tags,
            terms: raw.terms,
            owners: raw.owners,
            facets: raw.facets,
            view_facets: ViewFacets::default(),
            lineage: Lineage::default(),
            siblings: Siblings::default(),
            structured_properties: raw.structured_properties,
            #[cfg(feature = "http")]
            data_contract: false,
        })
    }
}

mod view_facets;

/// What one `SemanticModelRelationship` supplies: the two endpoints and their columns, plus a
/// cardinality this adapter may or may not be able to represent.
///
/// `from_urn`/`to_urn` are additive, like [`DatasetAspect::with_column_metadata`]: `None` for every
/// existing [`Self::new`] call site, `Some` only where [`Self::with_urns`] attaches a real wire
/// read's endpoint urns (`crate::http`'s `harvest_relationship`). `from_model`/`to_model` cannot
/// supply this themselves even where a real read is behind them - `crate::model_name` is lossy
/// (hash-truncating past its length limit), so the model name alone cannot be parsed back into the
/// urn that produced it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationshipAspect {
    name: String,
    from_model: String,
    #[serde(default)]
    from_urn: Option<DatasetUrn>,
    from_column: String,
    to_model: String,
    #[serde(default)]
    to_urn: Option<DatasetUrn>,
    to_column: String,
    /// `None` is "not declared", which is not the same as a declared value - see the enum.
    cardinality: Option<Cardinality>,
}

impl RelationshipAspect {
    /// A `SemanticModelRelationship` aspect.
    pub const fn new(
        name: String,
        from_model: String,
        from_column: String,
        to_model: String,
        to_column: String,
        cardinality: Option<Cardinality>,
    ) -> Self {
        Self {
            name,
            from_model,
            from_urn: None,
            from_column,
            to_model,
            to_urn: None,
            to_column,
            cardinality,
        }
    }

    /// Attaches both endpoints' own urns - evidence a real wire read carries that [`Self::new`]'s
    /// callers (every fixture and test in this crate) have no urn to supply.
    #[must_use]
    pub fn with_urns(mut self, from_urn: Option<DatasetUrn>, to_urn: Option<DatasetUrn>) -> Self {
        self.from_urn = from_urn;
        self.to_urn = to_urn;
        self
    }

    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[inline]
    pub fn origin_model(&self) -> &str {
        &self.from_model
    }

    /// The origin endpoint's own `DataHub` urn, when a real wire read attached one.
    #[inline]
    pub const fn origin_urn(&self) -> Option<&DatasetUrn> {
        self.from_urn.as_ref()
    }

    #[inline]
    pub fn origin_column(&self) -> &str {
        &self.from_column
    }

    #[inline]
    pub fn to_model(&self) -> &str {
        &self.to_model
    }

    /// The target endpoint's own `DataHub` urn, when a real wire read attached one.
    #[inline]
    pub const fn target_urn(&self) -> Option<&DatasetUrn> {
        self.to_urn.as_ref()
    }

    #[inline]
    pub fn to_column(&self) -> &str {
        &self.to_column
    }

    #[inline]
    pub const fn cardinality(&self) -> Option<Cardinality> {
        self.cardinality
    }
}

/// `DataHub`'s `ERModelRelationshipCardinality`, as a closed set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cardinality {
    OneOne,
    OneN,
    NOne,
    /// Many-to-many. Refused by the conversion: there is no `JoinType` for `N_1`-to-`N_1`, and a
    /// many-to-many relationship licenses no join.
    NN,
}

/// The security carve-out `crate::convert`'s `convert_model`, `convert_relationship` and
/// `convert_metric` doc comments state in prose ("no field read here is security-relevant today")
/// held here as a mechanism instead: an exhaustive destructure with no `..` rest pattern, over
/// every shape those conversions read a [`Model`](sutura_domain::catalog::Model) or [`Metric`]'s
/// [`Audience`](sutura_domain::catalog::Audience) from. A field added to any of these structs fails
/// to compile here until this match says it carries no security- or audience-relevant property,
/// rather than silently reaching the existing degrade-on-defect path that assumes one never will,
/// so the carve-out is held by the compiler rather than by a comment.
///
/// [`MetricAspect`]'s own exhaustive destructure lives in `metric.rs` instead, because its fields
/// are private to that module and this one cannot name them.
#[cfg(test)]
mod security_carve_out {
    use super::{BTreeMap, Cardinality, DatasetAspect, RelationshipAspect};

    #[test]
    fn dataset_aspect_fields_are_accounted_for() {
        let aspect = DatasetAspect::new(String::new(), String::new(), Vec::new(), String::new())
            .with_column_metadata(BTreeMap::new())
            .with_primary_key(Vec::new());
        let DatasetAspect {
            urn: _urn,                         // derived from platform/table, not security-relevant
            table: _table,                     // physical path, not security-relevant
            platform: _platform,               // physical path, not security-relevant
            columns: _columns,                 // physical shape, not security-relevant
            description: _description,         // prose, not security-relevant
            column_metadata: _column_metadata, // physical shape evidence, not security-relevant
            primary_key: _primary_key,         // physical shape evidence, not security-relevant
            tags: _tags,                       // catalog tags, not security-relevant
            terms: _terms,
            owners: _owners,
            facets: _facets,           // domains, incident counts and declared references, not security-relevant
            view_facets: _view_facets, // subtypes, view text, custom properties and containers, descriptive only
            lineage: _lineage,         // names of upstream models, descriptive only
            siblings: _siblings,       // names of sibling models, descriptive only
            structured_properties: _structured_properties, // catalog display text, not security-relevant
            #[cfg(feature = "http")]
                data_contract: _data_contract,
        } = aspect;
    }

    /// [`RelationshipAspect`] is what `convert_relationship` reads to build a
    /// [`Relationship`](sutura_domain::catalog::Relationship) - two endpoints, their columns and a
    /// cardinality, none of which carries an audience or a security grant; a join licenses no
    /// access the endpoints' own models did not already have.
    #[test]
    fn relationship_aspect_fields_are_accounted_for() {
        let relationship = RelationshipAspect::new(
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            Some(Cardinality::OneOne),
        );
        let RelationshipAspect {
            name: _name,               // a relationship name, not security-relevant
            from_model: _from_model,   // a model name, not security-relevant
            from_urn: _from_urn,       // the origin endpoint's own urn, reporting only
            from_column: _from_column, // a column name, not security-relevant
            to_model: _to_model,       // a model name, not security-relevant
            to_urn: _to_urn,           // the target endpoint's own urn, reporting only
            to_column: _to_column,     // a column name, not security-relevant
            cardinality: _cardinality, // the closed cardinality vocabulary, not security-relevant
        } = relationship;
    }
}
