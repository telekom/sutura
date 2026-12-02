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

use serde::ser::SerializeMap as _;
use serde::{Deserialize, Serialize, ser};

use sutura_domain::calendar::TimeRange;
use sutura_domain::catalog::{Anchor, AnchorValue, Description, Dimension, DimensionValue, InvalidViaChain, ViaChain};
use sutura_domain::measure::{Measure, RequiredFilter};
use sutura_domain::model::{ColumnName, DimensionName, Grain, RelationshipName};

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

/// What `schemaMetadata.fields[]` says about one column beyond its `fieldPath`: its
/// `nativeDataType` and its own `description`, both optional per field.
///
/// A canonical, flat shape rather than `DataHub`'s own tagged `SchemaFieldDataType` union - the
/// same simplification [`DatasetAspect`] already makes for the aspect as a whole, and the reason is
/// the same: a real `nativeDataType` is already the flat string a dictionary's own `data_type`
/// would be (`"VARCHAR(255)"`, `"BIGINT"`), so nothing here needs the union to read it.
///
/// Identical in shape to `openmetadata::document::ColumnMetadata` and `rdbms::ColumnMetadata`,
/// and kept separate for the reason the latter's own doc gives: each is one adapter's reading of
/// a wire shape none of the others should depend on.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnMetadata {
    #[serde(default)]
    data_type: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

impl ColumnMetadata {
    pub const fn new(data_type: Option<String>, description: Option<String>) -> Self {
        Self { data_type, description }
    }

    #[inline]
    pub fn data_type(&self) -> Option<&str> {
        self.data_type.as_deref()
    }

    #[inline]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
}

/// A `DataHub` dataset urn: `urn:li:dataset:(urn:li:dataPlatform:<platform>,<name>,<env>)`.
///
/// Parsed, not carried as `String` - this is the identifier a status or `describe_catalog` surface
/// would show back to a caller as `DataHub`'s own urn, as opposed to [`crate::model_name`]'s derived
/// identifier ([`crate::report::Skip`]'s own doc names the gap this closes, and still names what it
/// does not: [`crate::report::Skip::subject`] itself is not yet this type).
/// [`Self::parse`] refuses anything that is not this shape; [`Self::derive`] recomputes the same
/// shape from a platform and a name for a fixture or test call site that never had a wire urn to
/// parse, so [`DatasetAspect::new`] and every existing call site keep compiling with no urn to
/// supply, per the coordinator's "derive, don't touch every call site" direction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetUrn(String);

impl DatasetUrn {
    /// Parses `urn:li:dataset:(urn:li:dataPlatform:<platform>,<name>,<env>)`, refusing anything
    /// that is not this shape.
    pub fn parse(raw: &str) -> Result<Self, InvalidDatasetUrn> {
        let malformed = || InvalidDatasetUrn { urn: raw.to_owned() };
        let inner = raw
            .strip_prefix("urn:li:dataset:(")
            .and_then(|rest| rest.strip_suffix(')'))
            .ok_or_else(malformed)?;
        let mut parts = inner.splitn(3, ',');
        let platform = parts.next().ok_or_else(malformed)?;
        if !platform.starts_with("urn:li:dataPlatform:") {
            return Err(malformed());
        }
        let name = parts.next().ok_or_else(malformed)?;
        if name.is_empty() || parts.next().is_none() {
            return Err(malformed());
        }
        Ok(Self(raw.to_owned()))
    }

    /// Recomputes `DataHub`'s dataset urn shape from a platform and a name, with the environment
    /// segment defaulted to `PROD` - for a fixture or test call site with no wire urn to parse. This
    /// is the same shape a real read of that platform/name pair would carry, not a fabricated one.
    #[must_use]
    pub fn derive(platform: &str, name: &str) -> Self {
        Self(format!("urn:li:dataset:(urn:li:dataPlatform:{platform},{name},PROD)"))
    }

    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for DatasetUrn {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for DatasetUrn {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// [`DatasetUrn::parse`]'s refusal: `urn` is not the
/// `urn:li:dataset:(urn:li:dataPlatform:<platform>,<name>,<env>)` shape.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{urn} is not a usable dataset urn")]
pub struct InvalidDatasetUrn {
    urn: String,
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
        })
    }
}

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

/// What a `metric` entity's `MetricInfo.expression` carries: a raw string in a dialect `DataHub`
/// names.
///
/// A metric that also carries the deployment-defined [`SuturaContent`] becomes a **certified**
/// metric here; one that does not stays the promotion candidate whose measure is `expression` and
/// is never converted. The two are the same entity and the distinction is an `Option` because which
/// one a given metric is depends on what the deployment defined, not on anything this adapter
/// decides.
///
/// Carries no [`DatasetUrn`]: a `metric` entity's own urn is `urn:li:metric:...`, a different urn
/// kind this type does not model, and this aspect names no dataset for [`DatasetUrn::derive`] to
/// recompute one from either. Stated here rather than fabricated, per `AGENTS.md`'s "state the
/// limit next to the claim" - nothing on the read path reads a metric back by urn today (see the
/// crate header: a metric is read and reported, never converted), so no accessor is missing a
/// caller.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricAspect {
    name: String,
    dialect: String,
    expression: String,
    /// The deployment-defined certified content, in the shape `DataHub` can actually store: one
    /// scalar structured property. `None` for a metric that carries no custom shape.
    sutura: Option<SuturaProperty>,
}

impl MetricAspect {
    /// A promotion-candidate metric aspect, whose measure is a raw expression string.
    pub const fn new(name: String, dialect: String, expression: String) -> Self {
        Self {
            name,
            dialect,
            expression,
            sutura: None,
        }
    }

    /// A certified metric aspect: the expression string beside a deployment-defined content.
    ///
    /// The two are both carried because `docs/adr/0016`'s *reconcile, never assume* rule still
    /// applies - the raw expression is a promotion candidate's other half and remains readable even
    /// where the structured property is what this adapter certifies. The content is serialized into
    /// the scalar form [`SuturaProperty`] stores, which is the shape the wire and the recorded
    /// fixtures carry.
    #[expect(
        clippy::expect_used,
        reason = "serializing a value of plain serde data cannot fail; keep in hand so a malformed \
                  serial output would be a visible panic rather than a silently embedded document"
    )]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "a constructor takes its content by value; serializing then discarding it is the shape \
                  that releases the caller's owned content rather than borrowing it"
    )]
    pub fn with_sutura(name: String, dialect: String, expression: String, sutura: SuturaContent) -> Self {
        let json = serde_json::to_string(&sutura).expect("a metric's certified content is plain data and always serializes");
        Self {
            name,
            dialect,
            expression,
            sutura: Some(SuturaProperty::new(json)),
        }
    }

    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The promotion candidate's other half - the raw expression string in a dialect nothing here
    /// renders.
    ///
    /// One consumer today, outside the read path: `crate::test_support`'s `metric_page` builder
    /// reads it (and [`Self::dialect`]) to make its fake serve the recorded fixture's OWN content,
    /// so the wire page cannot drift from the corpus it certifies against. `docs/adr/0016` still
    /// says the read path never converts it: the aspect is decoded and a metric without the
    /// `sutura` property is set aside. These accessors are the readable shape a future reporter
    /// would use.
    #[inline]
    pub fn expression(&self) -> &str {
        &self.expression
    }

    /// The dialect the raw expression string is written in.
    ///
    /// Part of the promotion candidate's other half; read by the same `test_support` page builder
    /// `expression` is, and nowhere on the read path.
    #[inline]
    pub fn dialect(&self) -> &str {
        &self.dialect
    }

    /// The deployment-defined certified content, when the metric carries it.
    #[inline]
    pub const fn sutura(&self) -> Option<&SuturaProperty> {
        self.sutura.as_ref()
    }
}

/// `DataHub`'s view of the deployment-defined metric content: ONE structured property, whose single
/// scalar value is the JSON document below.
///
/// **This is what makes the scalar-only constraint literal rather than prose.** `DataHub`'s
/// `structuredProperty` has no nested or record value type, so a deployment cannot define a nested
/// object at all; what it can define is one string-valued property, and [`Self::assemble`] is the
/// step that turns that scalar into the nested [`SuturaContent`] - the issue #202 mechanism,
/// implemented here and exercised by a fixture recorded in this flat form rather than left to a
/// sentence.
///
/// **The property's NAME is the deployment's and does not appear here.** `sutura` is the field
/// [`MetricAspect`] carries this under on the adapter's own canonical shape; which structured
/// property a reader maps onto it is `docs/adr/0016` decision 7's *not ours to say*, and
/// `tests/provisioned.rs` registers one whose name shares nothing with this field precisely so the
/// independence is measured.
///
/// The scalar payload is bounded by the value-type limits a deployment's `DataHub` enforces - the
/// platform names its own as `structuredProperties.keywordMaxLength`, because the value is indexed
/// as an Elasticsearch keyword, so the bound is an index setting rather than a constant here.
/// What is measured is that the refusal NAMES that setting; nothing has raised it and retried,
/// so whether a deployment can move it is `DataHub`'s documentation and not this repository's
/// measurement. This crate adds no bound of its own.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuturaProperty {
    /// The scalar value of the deployment's structured property: the metric content as JSON text.
    string_value: String,
}

impl SuturaProperty {
    /// A structured property whose string value is `json`.
    pub const fn new(string_value: String) -> Self {
        Self { string_value }
    }

    /// The deployment-defined metric content, decoded from the scalar.
    ///
    /// The one place `DataHub`'s scalar store becomes this adapter's nested statement of what the
    /// deployment meant. A malformed value - which cannot arise from `with_sutura`, but can from
    /// any wire - is a refusal naming nothing, which is why the conversion maps it into a typed
    /// `DataHubError` rather than letting it fall through as a serde string.
    pub fn assemble(&self) -> Result<SuturaContent, serde_json::Error> {
        serde_json::from_str(&self.string_value)
    }

    #[inline]
    pub fn string_value(&self) -> &str {
        &self.string_value
    }
}

/// What a metric needs to be certified, in the JSON document a deployment's `sutura` property
/// carries.
///
/// [`SuturaProperty`] is why the deployment's view is one scalar and this is the reader's decoded
/// statement of what that scalar means.
///
/// **Everything a markdown metric can carry arrives here, over the domain's own closed
/// vocabularies.** The `measure` is the `sutura-domain` [`Measure`] type itself - the closed set,
/// written exactly as this repository writes it - the `grains` and `required_filters` are the
/// closed `Grain` and `RequiredFilter` enums, and a `dimension` and an `anchor` mirror the markdown
/// document's shapes. `deny_unknown_fields` sits on this document, on the measure and on the term
/// inside it, on a filter, on a dimension, on the anchor and on the range inside the anchor, and
/// refuses a property this adapter does not recognise rather than guessing. An aggregate out of the
/// closed set, an unknown operator, an unparseable value, an unknown grain, an unknown key at any of
/// those levels - all fail the decode before the conversion sees them, naming the key.
///
/// **The range is where that used to stop**, which is worth recording because the claim read *at
/// every depth* while it was one depth short: `sutura_domain::calendar::TimeRangeInput` carried no
/// `deny_unknown_fields`, so a key written INSIDE the range object was discarded in silence rather
/// than named, and the metric was certified from a document nobody had read in full. The attribute
/// is on that domain shape now, which closes the same hole on the markdown catalog and question
/// paths that decode the same type, and
/// `a_key_inside_an_anchor_range_is_refused_through_the_load_path` is what holds it here.
///
/// The three free strings - `model`, `time_column`, and each nested `column` - are the one thing
/// this shape cannot close, and they are parsed as domain identifier types during the conversion
/// (through the same `try_from` every catalog identifier uses) rather than at decode, which is what
/// turns an unparseable name into a typed `DataHubError::Identifier` naming the metric.
///
/// The original issue #202 scope carried the measure, the time column and the grains, and this
/// container of the rest of a metric is the closure of that scope: definitional filters, dimensions
/// with their allowlists, an anchor and prose all arrive the same way a markdown document carries
/// them, because `docs/adr/0011` closes the route by which any OTHER source could add them to a
/// metric this adapter defines. The one absence that stays is `cardinality`, which `DataHub`
/// carries but this adapter refuses to represent (see the crate header).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct SuturaContent {
    /// The model the metric measures - a `model` this snapshot also carries, so a metric naming a
    /// model that is absent is refused by `Definitions::assemble` as `UnknownModel`.
    model: String,
    /// The closed-vocabulary measure. This is what a certified metric is built from; `expression`
    /// is the promotion candidate's other half.
    measure: Measure,
    /// The column the metric is asked along.
    time_column: String,
    /// The grains the metric may be asked at. Non-empty, enforced by `Definitions::assemble`.
    grains: Vec<Grain>,
    /// Prose about the metric, exactly as a markdown metric carries it.
    #[serde(default)]
    description: String,
    /// Predicates that are part of what the metric MEANS, applied to every question about it.
    #[serde(default)]
    required_filters: Vec<RequiredFilter>,
    /// The dimensions the metric may be grouped by, named the way a markdown metric names them.
    ///
    /// A sequence rather than a map, and for the same reason the markdown document's is: a map made
    /// of two entries under one name would silently keep the last, where a sequence survives to
    /// `Definitions::assemble` to be refused.
    #[serde(default)]
    dimensions: Vec<SuturaDimension>,
    /// The number this metric is expected to produce, so the anchor mechanism can re-run it.
    #[serde(default)]
    anchor: Option<SuturaAnchor>,
}

impl SuturaContent {
    /// The certified content of a metric, with the optional shapes defaulted to absent.
    pub const fn new(model: String, measure: Measure, time_column: String, grains: Vec<Grain>) -> Self {
        Self {
            model,
            measure,
            time_column,
            grains,
            description: String::new(),
            required_filters: Vec::new(),
            dimensions: Vec::new(),
            anchor: None,
        }
    }

    /// The certified content of a metric in full, optional shapes included.
    pub const fn full(
        model: String,
        measure: Measure,
        time_column: String,
        grains: Vec<Grain>,
        description: String,
        required_filters: Vec<RequiredFilter>,
        dimensions: Vec<SuturaDimension>,
        anchor: Option<SuturaAnchor>,
    ) -> Self {
        Self {
            model,
            measure,
            time_column,
            grains,
            description,
            required_filters,
            dimensions,
            anchor,
        }
    }

    #[inline]
    pub fn model(&self) -> &str {
        &self.model
    }

    #[inline]
    pub const fn measure(&self) -> &Measure {
        &self.measure
    }

    #[inline]
    pub fn time_column(&self) -> &str {
        &self.time_column
    }

    #[inline]
    pub fn grains(&self) -> &[Grain] {
        &self.grains
    }

    #[inline]
    pub fn description(&self) -> &str {
        &self.description
    }

    #[inline]
    pub fn required_filters(&self) -> &[RequiredFilter] {
        &self.required_filters
    }

    #[inline]
    pub fn dimensions(&self) -> &[SuturaDimension] {
        &self.dimensions
    }

    /// The certified number, when the deployment declared one.
    #[inline]
    pub const fn anchor(&self) -> Option<&SuturaAnchor> {
        self.anchor.as_ref()
    }
}

/// One dimension, spelled exactly as a markdown metric's dimension is.
///
/// A list entry with its own `name`, so a deployment declaring one name twice survives to
/// `Definitions::assemble` to be refused rather than silently collapsing.
///
/// **`via` is the same scalar-or-seq shape the markdown document spells, in and out.** The custom
/// `Serialize` writes a scalar when the chain has one hop and a sequence otherwise, and the input
/// side accepts both, so a stored chain reads the same as a stored hop.
///
/// **The byte-stability that buys holds in ONE direction.** A deployment that stored a scalar gets a
/// scalar back, which is the case that matters because it is what every document in the field already
/// holds. A deployment that stored a one-element SEQUENCE gets a scalar back instead - same meaning,
/// different bytes - because the writer is keyed on the chain's length rather than on what was read.
/// Round-tripping is therefore idempotent but not byte-preserving, and nothing here records the
/// original spelling to make it so.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuturaDimension {
    name: DimensionName,
    column: ColumnName,
    #[serde(default)]
    via: Option<ViaDoc>,
    /// The values a filter may use. Absent means "group by this, do not filter on it".
    #[serde(default)]
    allowed_values: Option<std::collections::BTreeSet<DimensionValue>>,
    #[serde(default)]
    description: Description,
}

impl Serialize for SuturaDimension {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        // `serialize_with` takes `&Option<&T>` by serde's contract, and that shape makes
        // `ref_option_ref` fire on any derive that carries the field - the lint reads macro
        // output, so no attribute can reach it. The map is therefore written by hand: field order
        // and the scalar-or-seq `via` shape are what the recorded fixtures hold byte-stable, and
        // `serialize_via` writes the one field whose shape serde cannot be told.
        let via = self.via.as_ref().map(|doc| match doc {
            ViaDoc::Chain(hops) => hops.as_slice(),
            ViaDoc::One(name) => std::slice::from_ref(name),
        });
        let mut map = serializer.serialize_map(Some(if via.is_some() { 5 } else { 4 }))?;
        map.serialize_entry(&"name", &self.name)?;
        map.serialize_entry(&"column", &self.column)?;
        if let Some(hops) = via {
            map.serialize_key(&"via")?;
            serialize_via(hops, &mut map)?;
        }
        map.serialize_entry(&"allowed_values", &self.allowed_values)?;
        map.serialize_entry(&"description", &Some(&self.description))?;
        map.end()
    }
}

/// The wire shape for a chain: one name, or the sequence of them.
///
/// An empty slice means `via` was absent on the value being written, and serializes as nothing -
/// the same `skip_serializing_if` outcome the other borrowed fields get from serde.
fn serialize_via<M>(hops: &[RelationshipName], map: &mut M) -> Result<(), M::Error>
where
    M: ser::SerializeMap,
{
    match hops {
        [only] => map.serialize_value(only),
        hops => map.serialize_value(hops),
    }
}

/// The hops a dimension is reached through, as the property spells them.
///
/// One name, or a sequence of them. The same untagged shape the markdown adapter's `via:` takes, so
/// the two adapters agree on what a stored chain means - #266's one-content-one-meaning rule, at
/// this field.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(untagged)]
pub enum ViaDoc {
    One(RelationshipName),
    Chain(Vec<RelationshipName>),
}

impl TryFrom<ViaDoc> for ViaChain {
    type Error = InvalidViaChain;

    /// One name is a one-hop chain; the sequence is the chain as spelled.
    ///
    /// The match arms name the enum explicitly rather than `Self`: `Self` here is `ViaChain`, the
    /// target, and the lint that asks for it cannot see past the impl's target type.
    #[expect(
        clippy::use_self,
        reason = "Self in this impl is ViaChain, the conversion's target, not the ViaDoc the arms \
                  match on; the suggested rewrite does not compile"
    )]
    fn try_from(doc: ViaDoc) -> Result<Self, Self::Error> {
        match doc {
            ViaDoc::One(name) => ViaChain::of(vec![name]),
            ViaDoc::Chain(hops) => ViaChain::of(hops),
        }
    }
}

impl SuturaDimension {
    /// A dimension, in the order `Definitions::assemble` wants it.
    pub fn new(
        name: DimensionName,
        column: ColumnName,
        via: Option<ViaChain>,
        allowed_values: Option<std::collections::BTreeSet<DimensionValue>>,
        description: Description,
    ) -> Self {
        Self {
            name,
            column,
            via: via.map(|chain| ViaDoc::Chain(chain.as_slice().to_vec())),
            allowed_values,
            description,
        }
    }

    /// The dimension's name.
    pub const fn name(&self) -> &DimensionName {
        &self.name
    }

    /// Into the domain type `Definitions::assemble` holds.
    ///
    /// `via` is decoded from the string `DataHub` returns, and an empty `ViaDoc::Chain` survives
    /// that decode, so the refusal of `ViaChain::try_from` is returned rather than panicked on.
    pub fn into_domain(self) -> Result<Dimension, InvalidViaChain> {
        let via = self.via.map(ViaChain::try_from).transpose()?;
        Ok(Dimension::new(
            self.name,
            self.column,
            via,
            self.allowed_values,
            self.description,
        ))
    }
}

/// The number a metric is expected to produce, spelled exactly as a markdown metric's anchor is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct SuturaAnchor {
    range: TimeRange,
    /// The certified value, read as text whatever the deployment wrote - the anchor comparison is
    /// over text.
    ///
    /// An [`AnchorValue`] rather than a `String`, so the deployment-defined property is held to the
    /// domain's character rule where it is deserialized rather than after conversion. A property
    /// carrying an unparseable value therefore fails as a `DataHubError::Sutura` naming the metric,
    /// which is the same refusal an unparseable `DimensionValue` in the same property already gives.
    value: AnchorValue,
}

impl SuturaAnchor {
    /// An anchor.
    pub const fn new(range: TimeRange, value: AnchorValue) -> Self {
        Self { range, value }
    }

    #[inline]
    pub const fn range(&self) -> TimeRange {
        self.range
    }

    #[inline]
    pub fn value(&self) -> &str {
        self.value.as_str()
    }

    /// Into the domain type `Definitions::assemble` holds.
    pub fn into_domain(self) -> Anchor {
        Anchor::new(self.range, self.value)
    }
}
