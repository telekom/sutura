#![forbid(unsafe_code)]
//! A [`SemanticCatalog`] over `DataHub`'s entity aspects: the canonical **declaring** source.
//!
//! `docs/adr/0016-what-datahub-can-carry.md` is the measurement that decides what this adapter is,
//! taken against the then-pinned `DataHub` 1.7.0 and not re-measured against the later 1.9.1 pin.
//! `DataHub` holds a measure as a raw expression string in a dialect set that does not intersect
//! this repository's, and its physical relationships default cardinality to many-to-many - so it
//! supplies the physical model, the descriptions and the join columns, and supplies no measure this
//! adapter will execute **unless the deployment defines the metric itself**, no reliable cardinality,
//! no definitional filter, no grain, no value allowlist and no anchor. That is the shape of a
//! **declaring** adapter, and it is measured against its own declaration rather than against the
//! golden adapters' oracle. **The excluded half is the knowledge kinds, declared empty below** -
//! every one of the eleven [`DefinitionKind`]s is covered, either provided unconditionally or as a
//! declared-and-empty may-provide kind, so there is no definition kind this adapter declares itself
//! out of.
//!
//! **Issue #202 is the exception the previous paragraph stops at, and it lives in this crate.**
//! `DataHub`'s `structuredProperty` is scalar-only, so a deployment cannot define a nested metric
//! object; what it CAN define is one string-valued structured property - under a name of its own,
//! `sutura` being the field this adapter's canonical shape carries it under rather than a urn this
//! crate dictates - and the
//! reader decodes its scalar value into the closed-vocabulary content a certified metric needs -
//! the flat-to-nested assembly `document::SuturaProperty::assemble` implements and the recorded
//! fixture is kept in. Where that shape is present, this adapter reads it into a certified
//! `Metric`, turning `provides no
//! metrics` into `provides metrics for a metric that carries the custom shape`. Where it is absent,
//! the metric stays the promotion candidate `docs/adr/0016` describes. The shape is closed - the
//! measure and filter vocabularies are `sutura_domain`'s own, and `deny_unknown_fields` refuses a
//! property this adapter does not recognise rather than guessing.
//!
//! # What is built here, and what is NOT
//!
//! This crate contains everything [`DataHubCatalog`] DECIDES about the aspects it reads, and it is
//! tested against a fake reader that serves recorded documents - the port gets a fake, not mocked
//! HTTP. [`AspectReader`] is the seam a real reader over `DataHub`'s versioned `OpenAPI` v3 entity
//! surface implements, and since issue #202's HTTP reader, one now does: [`http::HttpAspectReader`],
//! behind this crate's default-off `http` feature, with a personal access token as a bearer. Its own
//! module header states what is measured against a live `DataHub` and what is not - the `metric`
//! entity's wire shape and the `semanticModel` entity's relationship shape are BOTH measured live
//! (the latter on the docker tier, 2026-09-16), and the `dataset` entity's field list is not; the
//! `dataset` and `semanticModel` pages have live cells that do not drive this reader - the
//! golden cell does. The recorded fixture source in [`fixture`] and the two
//! test doubles (`tests::Stub`, the acceptance suite's `Composed`) remain what every other test in
//! this crate reads against. **A composition root now serves it, behind `sutura-cli`'s default-off
//! `datahub` feature:** that feature links this crate (with `http`) and opens `catalog.kind: datahub`,
//! reading the entry's token file once at boot and carrying its PAT as the bearer on every request.
//! The only live reads through this reader are in the
//! `e2e-datahub-adbc` venue (run 37105272807, push adea454b3, job 111152847768), which passes
//! `served_datahub_metric_executes_through_adbc_bigquery`; that venue needs a `BigQuery` secret, so
//! it skips on forks and the merge queue, and its seeds carry no per-field `description` or
//! `isPartOfKey` - and `tests/provisioned/golden.rs`, which reads the golden catalog back through
//! this reader in `ci-datahub-tier` (no secret; minus its named `NOT_CARRIED` rows; evidence only
//! of a run of it). The platform is read from each
//! served URN; the composition root maps `catalogs[].platforms` (the single `bigquery` platform when
//! none is written). An unmapped platform, and every other dataset/metric/relationship defect this
//! reader can localise, is by default skipped and reported rather than refused (`github.com/telekom/sutura#2138`
//! part a) - `with_strict(true)` restores a hard refusal by name (`DataHubError::UnknownPlatform`
//! and friends) on the first such defect, at any grain. The *Built and not wired* register in
//! `.agents/skills/sutura/query-surface/SKILL.md` keeps those limits; it no longer records "no
//! composition root".
//!
//! **What that register no longer says is that the cost is unmeasured.** `docs/adr/0016`'s
//! *Revision, 2026-09-04* has the numbers, off a provisioned instance: a bundle's metric half is ONE
//! paged request carrying `structuredProperties` and `metricInfo` inline, not a request per metric -
//! **and that surface is search-backed, so it is not read-your-writes.** A reader written against it
//! pages an eventually-consistent view; the by-urn form is the immediate one. The limit belongs
//! beside the cost rather than after it.
//!
//! # The declaration, and what it means for the bundle
//!
//! [`SemanticCatalog::KIND`] is [`CatalogKind::Declaring`]. [`SemanticCatalog::capabilities`]
//! provides `Structure`, `Descriptions` and `Relationships` unconditionally, and declares
//! `Metrics`, `Grains`, `RequiredFilters`, `AllowedValues` and `Anchors` as **declared-and-empty
//! may-provide kinds** - the 0011 state [`DefinitionCapabilities::of_may_provide`] adds, whose whole
//! job is exactly this: a `DataHub` metric's measure, grains, filters, dimension allowlists and anchor
//! all arrive from the deployment-defined `sutura` structured property, so whether a bundle carries
//! any of them is the deployment's decision and absence is a faithful bundle, not an aspirational
//! claim. A `DataHub`-only deployment therefore uses the physical model, the prose, the join columns
//! and whatever metrics and definitions the deployment wrote as structured properties, and a bundle
//! with none of the deployment-authored kinds still loads and validates, because
//! `Definitions::assemble` has no minimum-metric refusal.
//!
//! **The knowledge half is empty on purpose, and why is worth stating rather than glossed.**
//! `DataHub` keeps its glossary-like synonym content on a separate entity (`AiContext`), and nothing
//! here reads it - so a standalone bundle carries no `Knowledge` referent for a phrase or a caveat to
//! attach to, and the declaration says no knowledge rather than advertising a capability this crate
//! cannot satisfy alone.
//!
//! # The one nuance that is the point
//!
//! `Cardinality` arrives in `DataHub` as an unreliable default (relationships default to
//! many-to-many), so this adapter refuses a relationship it cannot vouch for rather than reading
//! one: absent or many-to-many cardinality is refused naming the relationship, not defaulted in
//! either direction. What the adapter WILL carry is a cardinality the deployment DECLARES a
//! dimension through - a dimension with a `via` is observed as *a dimension reached through a
//! relationship*, which is the only way `Cardinality` is produced here, and the declaration marks
//! it declared-and-empty for exactly that reason. A metric whose measure is a raw expression string
//! is read - [`document::MetricAspect`] is decoded - and never converted into a `Measure`,
//! because that is the promotion-candidate half; only a metric carrying the deployment-defined
//! [`document::SuturaProperty`] becomes a certified one.

mod avro_field_path;
mod convert;
pub mod document;
pub mod fixture;
#[cfg(feature = "http")]
pub mod http;
pub mod report;
pub mod scope;
mod settle;
#[cfg(feature = "fake")]
pub mod test_support;

use std::collections::{BTreeMap, BTreeSet};
#[cfg(feature = "http")]
use std::sync::Arc;

use parking_lot::Mutex;
#[cfg(feature = "http")]
use parking_lot::RwLock;

use convert::DroppedModelKind;
pub use convert::{MODEL_NAME_LIMIT, model_name};
pub use report::{
    ElementPath, LoadReport, MAX_RETAINED_OFFENDERS, OFFENDERS_PER_REASON, Platform, REPORTED_SKIP_REASON_COUNT, RawUrn, Skip,
    SkipReason, SkippedEntity,
};
pub use scope::ScopeFilterError;

use sutura_domain::capabilities::{DeclarableKind, DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
pub use sutura_domain::catalog::{
    Audience, DataHubPlatform, InvalidDataHubPlatform, InvalidPlatformInstanceKey, PlatformInstanceKey,
};
#[cfg(feature = "http")]
use sutura_domain::catalog::{CatalogSearch, CatalogSearchPage, CatalogSearchRequest};
use sutura_domain::catalog::{
    Definitions, DefinitionsByteBound, InconsistentDefinitions, InvalidAnswerLabel, InvalidDescription,
};
use sutura_domain::definitions::NotDigestible;
use sutura_domain::knowledge::KnowledgeCapabilities;
use sutura_domain::knowledge::{InconsistentKnowledge, Knowledge, KnowledgeInput};
use sutura_domain::model::{ColumnName, DimensionName, ModelName, SourceName};
use sutura_domain::pinned::{
    CatalogKind, Contribution, ContributionManifest, DefinitionVersion, OffenderLimit, PinnedDefinitions, SemanticCatalog,
};

use crate::document::Snapshot;
use crate::settle::Exclusions;

/// The two halves of a bundle, read and checked but not yet pinned.
///
/// An alias because the pair appears in a signature and `clippy.toml` tightens
/// `type-complexity-threshold`, and because it is the better name: this is what a catalog IS.
type Content = (Definitions, Knowledge);

/// Where a snapshot's aspects come from.
///
/// **The fake seam.** Everything above this trait is decided and tested against recorded documents;
/// a real implementor speaks to `DataHub`'s versioned `OpenAPI` v3 entity surface, decodes into
/// [`document::Snapshot`], and maps its own failures into [`DataHubError::Read`]. Since issue #202
/// one does: [`http::HttpAspectReader`], behind the `http` feature. Every other test in this crate
/// still reads against the recorded source in [`fixture`] - the RESPONSE SHAPE a real implementor has
/// to map, and the surface's consistency, were measured rather than guessed before it was written -
/// see the crate header, and `http`'s own module header for which of the three entity shapes that
/// measurement actually covers.
///
/// A [`Snapshot`] alongside the [`Skip`]s a non-strict [`AspectReader::read_with_skips`] localised
/// a wire-level defect to instead of refusing the whole read.
pub type SkippedSnapshot = Result<(Snapshot, Vec<Skip>), DataHubError>;

/// A port rather than a method on [`DataHubCatalog`] for the same reason the warehouse port exists:
/// a catalog that could be swapped for a live source without the conversion changing is the point.
pub trait AspectReader {
    /// The aspects this deployment's `DataHub` carries, as a snapshot.
    fn read(&self) -> Result<Snapshot, DataHubError>;

    /// Like [`Self::read`], but lets a reader that can localise a wire-level defect below a whole
    /// entity ([`http::HttpAspectReader`]) skip-and-report it instead of refusing the whole read,
    /// when `strict` is `false` (`github.com/telekom/sutura#2138` part a). `strict: true` must
    /// still refuse on the first such defect, exactly as [`Self::read`] does.
    ///
    /// Default: delegates to [`Self::read`], which always refuses - a reader with nothing finer
    /// than a whole snapshot to localise a defect to has no skip to report either way.
    fn read_with_skips(&self, _strict: bool) -> SkippedSnapshot {
        self.read().map(|snapshot| (snapshot, Vec::new()))
    }
}

/// Why a record could not be read as a catalog.
///
/// Every variant is a typed contract rather than a message; the message is for a human and the
/// variant is what a caller can branch on. The mapping variants carry the entity name they were
/// refused on, because a catalog is many entities and "invalid identifier" with no name sends a
/// reader back to all of them.
#[derive(Debug, thiserror::Error)]
pub enum DataHubError {
    /// The source did not produce a snapshot.
    ///
    /// An owned boxed cause, the `ErasedCause` shape this repository's boundary errors use: the
    /// concrete failure belongs to whichever reader is installed, and the chain still walks.
    #[error("the DataHub source could not be read")]
    Read {
        #[source]
        cause: Box<dyn core::error::Error + Send + Sync>,
    },
    /// A model named a platform this deployment declared no `sources.<alias>` for.
    ///
    /// A `sources.<alias>` entry per platform is what lets a model's data system be opened at all -
    /// `docs/adr/0016` decision 7 - and the mapping is the deployment's, not this adapter's. A model
    /// on an unmapped platform is refused rather than guessed. `urn` names the specific entity that
    /// carried the unmapped platform, the same reason [`Self::NoFields`] carries one.
    #[error("model {model} (urn {urn}) lives on platform {platform}, and no source is declared for it")]
    UnknownPlatform { model: String, platform: String, urn: String },
    /// A dataset path carried an unmapped platform-instance segment, either a database path
    /// (`<instance>.<db>.<schema>.<table>`) or an object-store path when no direct platform source
    /// mapping can receive the full browse path.
    #[error(
        "model {model} (urn {urn}) names platform instance {instance:?} (platform {platform}), and no platform_instances entry is declared for it"
    )]
    UnknownPlatformInstance {
        model: String,
        platform: String,
        instance: String,
        urn: String,
    },
    /// A relationship carries no cardinality, or one this adapter cannot represent.
    ///
    /// `docs/adr/0016` decision 5: a relationship reaches a dimension only where cardinality is
    /// declared and representable, and absent or many-to-many is refused naming the relationship
    /// rather than defaulted in either direction - `ManyToOne` as a default assumes the fan-out away,
    /// and `OneToMany` refuses every dimension.
    #[error("relationship {name} has {cardinality}, which this adapter does not provide")]
    CardinalityUnrepresentable { name: String, cardinality: &'static str },
    /// A name on a snapshot did not parse as the identifier kind it claims to be.
    #[error("{kind} {value} on {on} is not a usable identifier")]
    Identifier {
        kind: &'static str,
        value: String,
        on: String,
        #[source]
        cause: sutura_domain::model::InvalidIdentifier,
    },
    /// A dataset's name is not a table path: a table, `dataset.table` or `project.dataset.table`.
    #[error("table {value} on {on} is not a usable table path")]
    Table {
        value: String,
        on: String,
        #[source]
        cause: sutura_domain::model::InvalidQualifiedTable,
    },
    /// An external metadata name exceeded the bounded display-only representation.
    #[error("metadata name on {on} cannot be retained")]
    MetadataName {
        on: String,
        #[source]
        cause: sutura_domain::model::MetadataNameError,
    },
    /// A source was selected for a discovery-only location.
    #[error("metadata-only location on {on} cannot be bound to a data source")]
    MetadataOnlyBound { on: String },
    /// An object-store dataset path is not a safe root-relative key.
    #[error("object key {value} on {on} is not a usable root-relative path")]
    ObjectKey {
        value: String,
        on: String,
        #[source]
        cause: sutura_domain::model::InvalidObjectKey,
    },
    /// The `sutura` structured property's scalar value is not the metric content it claims to be.
    #[error("the sutura content of metric {metric} is not a usable metric definition")]
    Sutura {
        metric: String,
        #[source]
        cause: serde_json::Error,
    },
    /// A dimension's `via` chain is empty, which `DataHub` can carry but no `ViaChain` can hold.
    ///
    /// `SuturaDimension` deserializes `via` as a `ViaDoc`, whose untagged `Chain` arm accepts an
    /// empty sequence, so a property value such as `{"dimensions":[{"name":"x","column":"y","via":[]}]}`
    /// reaches the conversion. `ViaChain::try_from` refuses it; this variant carries that refusal
    /// out naming the metric and the dimension, as [`DataHubError::ColumnDescription`] names both of
    /// its coordinates.
    #[error("dimension {dimension} of metric {metric} has an empty via chain")]
    EmptyViaChain {
        metric: String,
        dimension: DimensionName,
        #[source]
        cause: sutura_domain::catalog::InvalidViaChain,
    },
    /// Prose on a snapshot is not a usable description.
    #[error("the description of {on} is not usable")]
    Description {
        on: String,
        #[source]
        cause: InvalidDescription,
    },
    /// A metric's answer label property is text that is not an answer label.
    #[error("the answer label of metric {metric} is not usable")]
    AnswerLabel {
        metric: String,
        #[source]
        cause: InvalidAnswerLabel,
    },
    /// A column's own description did not pass the authored-prose rule.
    #[error("the description of column {column} on {on} is not usable")]
    ColumnDescription {
        on: String,
        column: ColumnName,
        #[source]
        cause: InvalidDescription,
    },
    /// The models, relationships and columns did not hold together.
    #[error("the DataHub content does not hold together")]
    Inconsistent {
        #[source]
        cause: InconsistentDefinitions,
    },
    /// The load assembled one more time than its snapshot has metrics and relationships and the
    /// consistency check still refused over one. `cause` is what the check named last. No cell
    /// covers it.
    #[error("the consistency check still refused after as many rounds as the snapshot has records")]
    Reassembly {
        #[source]
        cause: InconsistentDefinitions,
    },
    /// The bundle's knowledge does not hold together.
    ///
    /// This adapter declares no knowledge capability, so any knowledge content it were handed would
    /// be refused here (the `UndeclaredContent` guard) rather than dropped or forwarded. Today no
    /// snapshot produces knowledge - a [`Snapshot`] has no knowledge aspect to read at all - so
    /// this stays the wiring for content that cannot occur in the standalone deployment. Since
    /// issue #202 the reason is no longer that no metric exists for a `Referent` to name: a
    /// standalone bundle carries a certified metric.
    #[error("the DataHub content's knowledge does not hold together")]
    Knowledge {
        #[source]
        cause: InconsistentKnowledge,
    },
    #[error("the definitions could not be hashed")]
    Digest {
        #[source]
        cause: NotDigestible,
    },
    /// A dataset had no readable field left once every unusable one was accounted for - the
    /// finest-grain degradation `github.com/telekom/sutura#2138` asks for bottoms out here: there
    /// is nothing left on this dataset to keep, so `strict: true` refuses it by this name rather
    /// than silently modelling a columnless table.
    #[error("model {model} (urn {urn}, platform {platform}) has no readable fields")]
    NoFields { model: String, urn: String, platform: String },
}

/// A catalog read from `DataHub`'s entity aspects.
///
/// Generic in its reader rather than holding a boxed one, matching the warehouse adapters: there is
/// one per composition and a generic keeps the chosen reader visible. It carries the deployment's
/// source mapping - which `dataPlatform` answers to which `SourceName` - and the declared name and
/// version it is recorded under, the same way `sutura-catalog-local` carries its own.
/// `catalogs[].platform_instances`, keyed by `dataset.platform()` and then by the instance token -
/// see the field doc on [`DataHubCatalog::platform_instances`].
pub type PlatformInstances = BTreeMap<DataHubPlatform, BTreeMap<PlatformInstanceKey, SourceName>>;

#[derive(Debug)]
pub struct DataHubCatalog<R> {
    name: SourceName,
    version: DefinitionVersion,
    sources: BTreeMap<String, SourceName>,
    source_identifier_dialects: BTreeMap<SourceName, sutura_domain::model::IdentifierDialect>,
    metadata_only: bool,
    /// Explicit catalog-wide visibility for models. Absence stays invisible to caller-scoped
    /// views; `DataHub` has no trusted per-dataset audience mapping yet.
    audience: Option<sutura_domain::catalog::Audience>,
    database_sources: BTreeMap<sutura_domain::catalog::BigQueryDatabaseId, SourceName>,
    /// `catalogs[].platform_instances` - `github.com/telekom/sutura#2141`/`#2146`: a
    /// platform-instance segment that selects its own source, keyed by `dataset.platform()` and
    /// then by the instance token - so the same token on two platforms resolves only on its own
    /// platform. Database paths use `<instance>.<db>.<schema>.<table>`. Object-store dataset names
    /// use `<instance>.<bucket>/<key>`; only a prefix matching a declared instance is stripped, so
    /// a dotted bucket remains part of the full browse path for a direct `platforms` mapping.
    platform_instances: PlatformInstances,
    reader: R,
    #[cfg(feature = "http")]
    loaded_search: RwLock<Option<Arc<LoadedSearchMap>>>,
    definitions_bound: DefinitionsByteBound,
    offender_limit: OffenderLimit,
    /// `catalogs[].strict` - refuse on the first dropped element of any grain, rather than
    /// degrade and report (`github.com/telekom/sutura#2138` part a).
    strict: bool,
    /// The four `catalogs[].*` scope filters, parsed - `#2138` part c. Empty on every axis means
    /// every dataset loads.
    scope_filters: scope::ScopeFilters,
    scoped_dataset_search: bool,
    /// The [`LoadReport`] from the most recent [`SemanticCatalog::load`], read back by
    /// [`Self::last_report`].
    last_report: Mutex<Option<LoadReport>>,
}

#[cfg(feature = "http")]
#[derive(Debug, Clone)]
pub(crate) struct LoadedSearchModel {
    name: ModelName,
    summary: String,
    facets: http::search::LoadedFacets,
}
#[cfg(feature = "http")]
pub(crate) type LoadedSearchMap = BTreeMap<String, LoadedSearchModel>;

/// Bundle content and dropped rows.
type AssembledOutcome = Result<(Content, LoadReport), DataHubError>;

/// Bundle content and the skips one assembly found.
type Assembly = Result<(Content, Vec<Skip>), DataHubError>;

#[expect(
    clippy::multiple_inherent_impl,
    reason = "conversion helpers are a concern of their own, split into convert.rs to stay under the line cap"
)]
impl<R: AspectReader> DataHubCatalog<R> {
    /// Opens a catalog over a `DataHub` reader.
    ///
    /// `sources` is the deployment's mapping from a data platform to the `sources.<alias>` a model
    /// on that platform reads from. A model on a platform with no entry is refused at load (see
    /// [`DataHubError::UnknownPlatform`]) rather than guessed, which is what makes opening the model's
    /// data system the deployment's decision rather than this adapter's.
    pub const fn new(name: SourceName, version: DefinitionVersion, sources: BTreeMap<String, SourceName>, reader: R) -> Self {
        Self {
            name,
            version,
            sources,
            source_identifier_dialects: BTreeMap::new(),
            metadata_only: false,
            audience: None,
            database_sources: BTreeMap::new(),
            platform_instances: BTreeMap::new(),
            reader,
            #[cfg(feature = "http")]
            loaded_search: RwLock::new(None),
            definitions_bound: DefinitionsByteBound::DEFAULT,
            offender_limit: OffenderLimit::DEFAULT,
            strict: false,
            scope_filters: scope::ScopeFilters::empty(),
            scoped_dataset_search: false,
            last_report: Mutex::new(None),
        }
    }

    /// Marks discovered models as metadata-only, leaving them without an executable source.
    #[must_use]
    pub const fn with_metadata_only(mut self, metadata_only: bool) -> Self {
        self.metadata_only = metadata_only;
        self
    }

    /// Applies a declared audience to every discovered model. `None` preserves fail-closed
    /// visibility for caller-scoped discovery.
    #[must_use]
    pub fn with_audience(mut self, audience: Option<sutura_domain::catalog::Audience>) -> Self {
        self.audience = audience;
        self
    }

    /// Supplies the configured bound-source identifier limits. An absent source uses the
    /// conservative domain parser limit.
    #[must_use]
    pub fn with_source_identifier_dialects(
        mut self,
        dialects: &BTreeMap<SourceName, sutura_domain::model::IdentifierDialect>,
    ) -> Self {
        self.source_identifier_dialects = dialects.clone();
        self
    }

    /// Opts a metadata-only catalog into exact `BigQuery` project/dataset bindings.
    #[must_use]
    pub fn with_database_sources(
        mut self,
        database_sources: &BTreeMap<sutura_domain::catalog::BigQueryDatabaseId, SourceName>,
    ) -> Self {
        self.database_sources = database_sources.clone();
        self
    }

    /// Declares `catalogs[].max_definitions_bytes` - `github.com/telekom/sutura#2071` - rather than
    /// [`DefinitionsByteBound::DEFAULT`].
    #[must_use]
    pub const fn with_definitions_bound(mut self, definitions_bound: DefinitionsByteBound) -> Self {
        self.definitions_bound = definitions_bound;
        self
    }

    /// Declares `catalogs[].offenders_per_reason`, the examples a load report keeps per skip reason.
    #[must_use]
    pub const fn with_offender_limit(mut self, offender_limit: OffenderLimit) -> Self {
        self.offender_limit = offender_limit;
        self
    }

    /// Declares `catalogs[].platform_instances` - `github.com/telekom/sutura#2141`/`#2146`: maps
    /// `dataset.platform()` to its own instance-token-to-source map (the leading segment of an
    /// `<instance>.<db>.<schema>.<table>` table path), so the same instance token resolves only on
    /// its own platform. A dataset whose table path carries an instance segment with no entry here
    /// (for its platform) is [`SkipReason::UnmappedPlatformInstance`] (strict:
    /// [`DataHubError::UnknownPlatformInstance`]), naming the instance rather than falling through
    /// to the generic [`SkipReason::InvalidTablePath`].
    #[must_use]
    pub fn with_platform_instances(mut self, platform_instances: &PlatformInstances) -> Self {
        self.platform_instances = platform_instances.clone();
        self
    }

    /// Declares `catalogs[].strict` - refuse on the first unusable field, aspect, relationship or
    /// metric of any grain, rather than drop it and keep the rest
    /// (`github.com/telekom/sutura#2138` part a). Off by default. `strict: true` is not a byte for
    /// byte replay of the pre-#2138 refusals: it also refuses elements that code accepted
    /// silently, for example `fields: []`, which is now [`report::SkipReason::NoFields`] rather
    /// than passing through unflagged.
    #[must_use]
    pub const fn with_strict(mut self, strict: bool) -> Self {
        self.strict = strict;
        self
    }

    /// Declares the four `catalogs[].*` scope filters (`environments`, `exclude_environments`,
    /// `urn_prefixes`, `exclude_urn_prefixes`) - `github.com/telekom/sutura#2138` part c.
    /// This catalog applies these checks to the snapshot even if its reader already narrowed
    /// the request or filtered entities before reading their aspects. A dataset a filter
    /// excludes is never offered as a model candidate, the same whether `strict` is set or not,
    /// but - unlike a dropped or skipped element - it is counted in the returned
    /// [`LoadReport`] under [`SkipReason::OutOfScope`] rather than silently absent.
    /// `domains`/`tags` filters are out of scope here.
    ///
    /// Refuses ([`ScopeFilterError`]) an empty prefix or environment, or one that is both
    /// allowed and excluded (`environments` matches case-insensitively, so `PROD` and `prod`
    /// count as the same environment for this check) - see [`scope::ScopeFilters::parse`].
    pub fn with_scope_filters(
        self,
        environments: Vec<String>,
        exclude_environments: Vec<String>,
        urn_prefixes: Vec<String>,
        exclude_urn_prefixes: Vec<String>,
    ) -> Result<Self, ScopeFilterError> {
        let filters = scope::ScopeFilters::parse(environments, exclude_environments, urn_prefixes, exclude_urn_prefixes)?;
        Ok(self.with_parsed_scope(filters, false))
    }

    /// Attaches validated filters. An explicit scoped search returns only a subset of datasets,
    /// so in non-strict mode a metric anchored outside that result is recorded and dropped.
    #[must_use]
    pub fn with_parsed_scope(mut self, filters: scope::ScopeFilters, scoped_dataset_search: bool) -> Self {
        self.scope_filters = filters;
        self.scoped_dataset_search = scoped_dataset_search;
        self
    }

    /// Whether a dataset passes the configured environment and URN filters.
    pub(crate) fn in_scope(&self, dataset: &document::DatasetAspect) -> bool {
        self.scope_filters.matches_urn(dataset.urn())
    }

    /// The [`LoadReport`] from the most recent [`SemanticCatalog::load`], if one has completed.
    #[must_use]
    pub fn last_report(&self) -> Option<LoadReport> {
        self.last_report.lock().clone()
    }

    /// The declaration pinned by an actual load - `github.com/telekom/sutura#2151`, generalising
    /// `#2142`'s zero-model special case to `Descriptions` and `Relationships` individually.
    ///
    /// `<Self as SemanticCatalog>::capabilities` names `Structure`, `Descriptions` and
    /// `Relationships` unconditional because a healthy `DataHub` deployment carries all three, but
    /// "unconditional" is that declaration's claim about the adapter, not a guarantee about any one
    /// load - a deployment can hold models with every description empty, or no cross-model
    /// relationship at all, or (the `#2142` case) find no loadable dataset at all. `Descriptions`
    /// and `Relationships` are each checked here against what THIS load's own
    /// `definitions`/`knowledge` actually produced ([`MetadataCapabilities::produced`]): one
    /// carried stays unconditional, one absent drops to may-provide. **That demotion is the limit of
    /// this function**: a load that stops producing descriptions or relationships for a reason
    /// worth a defect is no longer caught here - only a regression in `Structure` still is.
    ///
    /// `Structure` is pinned unconditional whenever `definitions` holds at least one model,
    /// decided from `definitions.models()` directly rather than through the same `produced`/
    /// `carried` check used for the other two: `Structure` is carried precisely when a model
    /// loaded ([`sutura_domain::capabilities`]'s private `carried` function defines it that way),
    /// so routing it through that check too would make its unconditional-ness track whatever that
    /// function already agrees with - a future change that decouples the two (a model loaded but
    /// `produced` stops reporting `Structure` for it) would then silently demote `Structure`
    /// alongside the kind that broke, rather than tripping `checked_against`'s `Unprovided`
    /// refusal. Deciding it independently keeps that refusal live.
    ///
    /// Shares [`REQUIRED_OR_MAY_PROVIDE`] with [`Self::capabilities`] rather than naming the eight
    /// kinds twice - a ninth kind added to one without the other would silently narrow whichever
    /// was missed.
    fn pin_capabilities(definitions: &Definitions, knowledge: &Knowledge) -> MetadataCapabilities {
        const DEMOTABLE_CANDIDATES: [DefinitionKind; 2] = [DefinitionKind::Descriptions, DefinitionKind::Relationships];

        let produced = MetadataCapabilities::produced(definitions, knowledge);
        let carried = |kind: DefinitionKind| produced.declares(DeclarableKind::Definition(kind));
        let has_structure = !definitions.models().is_empty();

        let unconditional = DefinitionCapabilities::of(
            DEMOTABLE_CANDIDATES
                .into_iter()
                .filter(|kind| carried(*kind))
                .chain(has_structure.then_some(DefinitionKind::Structure)),
        );
        let conditional = DEMOTABLE_CANDIDATES
            .into_iter()
            .filter(|kind| !carried(*kind))
            .chain((!has_structure).then_some(DefinitionKind::Structure));
        MetadataCapabilities::of(
            unconditional
                .and_may_provide(conditional)
                .and_may_provide(REQUIRED_OR_MAY_PROVIDE),
            KnowledgeCapabilities::none(),
        )
    }

    /// Records a fresh [`LoadReport`], logging only what changed since the previous one.
    fn report_load(&self, report: LoadReport) {
        let mut guard = self.last_report.lock();
        match guard.as_ref() {
            Some(previous) => report.log_refresh(&self.name, previous),
            None => report.log_startup(&self.name),
        }
        *guard = Some(report);
    }

    /// The conversion: a snapshot into the two halves of a bundle.
    ///
    /// Kept as a method that takes a [`Snapshot`] so the whole decision half is testable against a
    /// reader that returns one, and a reader's only job is to produce a snapshot. `reader_skips`
    /// seeds the returned [`LoadReport`] with whatever [`AspectReader::read_with_skips`] already
    /// localised below the snapshot - the domain-level skips this method finds itself are appended
    /// to the same list, one report either way.
    fn assemble(
        &self,
        snapshot: &Snapshot,
        mut reader_skips: Vec<Skip>,
        #[cfg(feature = "http")] loaded: &mut LoadedSearchMap,
    ) -> AssembledOutcome {
        let (content, found) = settle::settle(
            self,
            snapshot,
            &reader_skips,
            #[cfg(feature = "http")]
            loaded,
        )?;
        reader_skips.extend(found);
        Ok((content, LoadReport::new(reader_skips, self.offender_limit)))
    }

    /// One assembly of `snapshot`, without the metrics and relationships `excluded` names. The skips
    /// it found, not including `reader_skips`, come back with the bundle.
    fn assemble_once(
        &self,
        snapshot: &Snapshot,
        reader_skips: &[Skip],
        excluded: &Exclusions,
        #[cfg(feature = "http")] loaded: &mut LoadedSearchMap,
    ) -> Assembly {
        let mut skips = Vec::new();

        // Non-strict only, and computed before any dataset converts: a model name two or more
        // datasets would map to must skip ALL of them, not keep whichever happened to be first in
        // `snapshot.datasets()`'s order - "first wins" is itself an arbitrary, order-dependent
        // choice this adapter does not get to make silently. That needs every colliding name known
        // up front, so this is a dedicated look-ahead pass rather than the single insert-and-check
        // `convert_model` used to do inline.
        let duplicate_models = self.duplicate_model_names(snapshot);

        let mut models = Vec::with_capacity(snapshot.datasets().len());
        for dataset in snapshot.datasets() {
            // `#2138` part c: a dataset a declared scope filter excludes is never offered as a
            // model candidate at all, in either mode - see `Self::in_scope`'s own note. It is
            // still counted (`SkipReason::OutOfScope`), the same in strict and non-strict mode,
            // since scoping out is not a defect `strict: true` has any reason to refuse on.
            if !self.in_scope(dataset) {
                let subject = model_name(dataset.platform(), dataset.table());
                skips.push(Skip::dataset(subject, dataset, None, SkipReason::OutOfScope));
                continue;
            }
            let Some(model) = self.convert_model(dataset, &duplicate_models, &mut skips)? else {
                continue;
            };
            #[cfg(feature = "http")]
            drop(loaded.insert(
                dataset.urn().as_str().to_owned(),
                LoadedSearchModel {
                    name: model.name().clone(),
                    summary: model.description().chars().take(240).collect(),
                    facets: http::search::LoadedFacets::from_model(&model, dataset),
                },
            ));
            models.push(model);
        }

        let kept_models: BTreeSet<ModelName> = models.iter().map(|model| model.name().clone()).collect();
        let models = convert::facets::attach_foreign_keys(self, models, snapshot);

        // Non-strict only: every model name an in-scope dataset in `snapshot` would carry, minus
        // the ones `convert_model` actually kept - i.e. a name that was a real dataset and lost it
        // (collision, unmapped platform, an unusable name/table, or no readable field), told apart
        // from a name no dataset ever offered. Deliberately `dropped_candidate_name`, not
        // `candidate_model_name`: the latter is `None` for an unmapped platform too, which is
        // `github.com/telekom/sutura#2138`'s own reported scenario (a relationship naming a model
        // on a platform this catalog never declared). A name that WAS a real dataset is skipped
        // below under its own reason; a name no dataset ever offered reaches
        // `Definitions::assemble_bounded` and is left out by `settle::settle` (`UnknownModel`,
        // `RelationshipFromUnknownModel`, ...), counted as `inconsistent_metric` or
        // `invalid_relationship` with the model as the element.
        let dropped_models: BTreeSet<ModelName> = if self.strict {
            BTreeSet::new()
        } else {
            snapshot
                .datasets()
                .iter()
                .filter_map(|dataset| self.dropped_candidate_name(dataset))
                .filter(|name| !kept_models.contains(name))
                .collect()
        };

        // Non-strict only: the scope-filter half of the same cascade - a model name a declared
        // scope filter excluded. `#2138` part c: a relationship or metric naming this model is
        // dropped and recorded exactly like `dropped_models` above, told apart in the report by
        // its own `SkipReason` variant rather than being folded into `RelationshipDroppedModel`/
        // `MetricDroppedModel`.
        let out_of_scope_models: BTreeSet<ModelName> = if self.strict {
            BTreeSet::new()
        } else {
            snapshot
                .datasets()
                .iter()
                .filter_map(|dataset| self.out_of_scope_model_name(dataset))
                .chain(
                    reader_skips
                        .iter()
                        .chain(&skips)
                        .filter_map(|skip| self.scoped_skip_model_name(skip)),
                )
                .filter(|name| !kept_models.contains(name))
                .collect()
        };

        let model_dialects: BTreeMap<_, _> = models
            .iter()
            .filter_map(|model| {
                let dialect = self.source_identifier_dialects.get(model.source()?)?;
                Some((model.name().as_str().to_owned(), *dialect))
            })
            .collect();

        let mut relationships = Vec::with_capacity(snapshot.relationships().len());
        for relationship in snapshot.relationships() {
            match Self::convert_relationship(relationship, &model_dialects) {
                Ok(converted) => {
                    if !self.strict
                        && let Some((field, model, kind)) =
                            Self::dangling_model_reference(&converted, &dropped_models, &out_of_scope_models)
                    {
                        let reason = match kind {
                            DroppedModelKind::Dropped => SkipReason::RelationshipDroppedModel { field, model },
                            DroppedModelKind::OutOfScope => SkipReason::RelationshipOutOfScopeModel { field, model },
                        };
                        skips.push(Skip::relationship(relationship.name().to_owned(), relationship, None, reason));
                        continue;
                    }
                    if let Some(skip) = excluded.relationship_skip(converted.name(), relationship) {
                        skips.push(skip);
                        continue;
                    }
                    relationships.push(converted);
                }
                Err(_) if !self.strict => {
                    skips.push(Skip::relationship(
                        relationship.name().to_owned(),
                        relationship,
                        None,
                        SkipReason::InvalidRelationship,
                    ));
                }
                Err(error) => return Err(error),
            }
        }

        let via_target_dialects: BTreeMap<_, _> = relationships
            .iter()
            .filter_map(|relationship| {
                let dialect = model_dialects.get(relationship.target_model().as_str())?;
                Some((relationship.name().clone(), *dialect))
            })
            .collect();

        // A metric is converted only where the deployment defined the `sutura` structured property
        // that a certified metric needs. A metric without it is the promotion candidate `docs/adr/0016`
        // decision 4 describes - its raw expression string is decoded and set aside, never converted -
        // while one carrying the closed shape becomes a certified `Metric`. Both are the same entity
        // and which half applies is the deployment's declaration, not this adapter's guess.
        let mut metrics = Vec::with_capacity(snapshot.metrics().len());
        for metric in snapshot.metrics() {
            let Some(property) = metric.sutura() else {
                continue;
            };
            let dialect = property
                .model_name()
                .ok()
                .and_then(|model| model_dialects.get(model.as_str()).copied())
                .unwrap_or(sutura_domain::model::IdentifierDialect::Conservative);
            let Some(converted) = Self::convert_metric(
                metric,
                property,
                dialect,
                &model_dialects,
                &via_target_dialects,
                self.strict,
                &mut skips,
            )?
            else {
                continue;
            };
            let converted = match &self.audience {
                Some(audience) => converted.with_audience(audience.clone()),
                None => converted,
            };
            if !self.strict && dropped_models.contains(converted.model()) {
                skips.push(Skip::metric(
                    metric.name().to_owned(),
                    metric,
                    None,
                    SkipReason::MetricDroppedModel {
                        model: converted.model().clone(),
                    },
                ));
                continue;
            }
            if !self.strict
                && (out_of_scope_models.contains(converted.model())
                    || (self.scoped_dataset_search && !kept_models.contains(converted.model())))
            {
                skips.push(Skip::metric(
                    metric.name().to_owned(),
                    metric,
                    None,
                    SkipReason::MetricOutOfScopeModel {
                        model: converted.model().clone(),
                    },
                ));
                continue;
            }
            if let Some(element) = excluded.element(converted.name()) {
                skips.push(Skip::metric(
                    metric.name().to_owned(),
                    metric,
                    Some(element.clone()),
                    SkipReason::InconsistentMetric,
                ));
                continue;
            }
            metrics.push(converted);
        }

        // Everything the cascade above did not catch reaches the check, and `settle::settle` leaves
        // out the one metric or relationship it names and assembles again. What it cannot leave out
        // is a bound over the whole set (`DefinitionsTooLarge`), which refuses the load.
        let definitions = Definitions::assemble_bounded(models, relationships, metrics, self.definitions_bound)
            .map_err(|cause| DataHubError::Inconsistent { cause })?;
        // No knowledge: a snapshot has no knowledge aspect to read (see the crate header), so the
        // bundle carries none and the declaration agrees - not because no metric exists for a
        // `Referent` to name, which stopped being true when a certified metric arrived. The
        // `Knowledge::assemble` call is what would refuse undeclared content the day a snapshot
        // produced any.
        let knowledge =
            Knowledge::assemble(&definitions, KnowledgeInput::none()).map_err(|cause| DataHubError::Knowledge { cause })?;
        Ok(((definitions, knowledge), skips))
    }
}

/// The eight kinds [`DataHubCatalog::capabilities`] and [`DataHubCatalog::pin_capabilities`] both
/// declare may-provide - every kind beyond the three otherwise-unconditional ones, shared so the
/// two declarations cannot drift out of step with each other.
const REQUIRED_OR_MAY_PROVIDE: [DefinitionKind; 8] = [
    DefinitionKind::Cardinality,
    DefinitionKind::Metrics,
    DefinitionKind::Grains,
    DefinitionKind::RequiredFilters,
    DefinitionKind::AllowedValues,
    DefinitionKind::Anchors,
    DefinitionKind::ColumnTypes,
    DefinitionKind::ColumnDescriptions,
];

impl<R> SemanticCatalog for DataHubCatalog<R>
where
    R: AspectReader,
{
    type Error = DataHubError;

    /// A **declaring** adapter, measured against its own declaration rather than the golden oracle.
    const KIND: CatalogKind = CatalogKind::Declaring;

    /// Provides `Structure`, `Descriptions` and `Relationships` unconditionally, and the kinds that
    /// arrive from the deployment-defined `sutura` structured property
    /// (`Metrics`, `Grains`, `RequiredFilters`, `AllowedValues`, `Anchors`) **plus `Cardinality`,
    /// `ColumnTypes` and `ColumnDescriptions`** as **declared-and-empty may-provide kinds** - the
    /// first use of [`DefinitionCapabilities::of_may_provide`]'s 0011 *declared-and-empty* state.
    /// `ColumnTypes`/`ColumnDescriptions` belong here rather than beside the unconditional half
    /// because `schemaMetadata.fields[].nativeDataType`/`.description` are both per-field optional -
    /// a deployment's own schema evolution, not this adapter's decision.
    ///
    /// That distinction is the whole of this declaration, and it is why a metric-free `DataHub`
    /// deployment stays servable: whether a bundle carries any of the may-provide kinds is the
    /// deployment's decision (it defined the `sutura` property or it did not), so absence is
    /// faithful rather than an aspirational declaration - `checked_against`'s `Unprovided` direction
    /// exempts them - while presence is still covered by the declared half. `Cardinality` is among
    /// them because it is observed only as *a dimension reached through a relationship*, which
    /// happens exactly when a deployment declares a dimension with a `via`; a bundle whose
    /// dimensions are all local carries none, lawfully.
    ///
    /// A deployment that defined no metric content therefore loads a bundle with models, prose and
    /// joins and no metrics, which is `docs/adr/0016` decision 3's narrow deployment rather than a
    /// boot failure.
    ///
    /// Written as `of([..])` plus `and_may_provide([..])` with two explicit lists, the way an
    /// adapter over a fixed external schema must, so a tenth definition kind or a fifth knowledge
    /// capability leaves this declaration alone rather than silently widening it. Why the knowledge
    /// half is empty is the crate header's subject.
    fn capabilities() -> MetadataCapabilities {
        MetadataCapabilities::of(
            DefinitionCapabilities::of([
                DefinitionKind::Structure,
                DefinitionKind::Descriptions,
                DefinitionKind::Relationships,
            ])
            .and_may_provide(REQUIRED_OR_MAY_PROVIDE),
            KnowledgeCapabilities::none(),
        )
    }

    fn load(&self) -> Result<PinnedDefinitions, Self::Error> {
        let (snapshot, reader_skips) = self.reader.read_with_skips(self.strict)?;
        #[cfg(feature = "http")]
        let mut loaded = LoadedSearchMap::new();
        let ((definitions, knowledge), report) = self.assemble(
            &snapshot,
            reader_skips,
            #[cfg(feature = "http")]
            &mut loaded,
        )?;
        self.report_load(report);
        // `github.com/telekom/sutura#2142`/`#2151`: the static `<Self as
        // SemanticCatalog>::capabilities` is this adapter's aspirational declaration, not a
        // promise about any one load - a zero-model deployment (`#2142`) and a models-with-no-
        // relationship deployment (`#2151`) both carry less than that. `Self::pin_capabilities`
        // checks `Descriptions` and `Relationships` against what THIS load actually produced and
        // demotes the ones absent to may-provide, so `assemble_weighted`'s fidelity check
        // (`sutura-app/src/assemble.rs`) sees a declaration this bundle matches either way; a
        // regression in either of those two kinds alone is not caught here, only its absence is
        // tolerated. `Structure` is decided from whether a model loaded at all, not from what was
        // produced for it, so a load that kept its models still pins `Structure` unconditional and
        // a genuine `Structure` regression is still an `Unprovided` refusal.
        let capabilities = Self::pin_capabilities(&definitions, &knowledge);
        let pinned = PinnedDefinitions::pin(
            self.version.clone(),
            definitions,
            knowledge,
            ContributionManifest::single(self.name.clone(), Contribution::of(capabilities)),
        )
        .map_err(|cause| DataHubError::Digest { cause })?;
        #[cfg(feature = "http")]
        {
            *self.loaded_search.write() = Some(Arc::new(loaded));
        }
        Ok(pinned)
    }

    fn definitions_bound(&self) -> DefinitionsByteBound {
        self.definitions_bound
    }

    /// Reduces [`Self::last_report`] to the generic summary - `github.com/telekom/sutura#2138`
    /// part d. **Empty before the first [`Self::load`]**: a catalog asked for its status before it
    /// has ever loaded answers [`sutura_domain::pinned::CatalogLoadStatus::default`], the same
    /// answer the trait's own default method gives every other adapter.
    fn load_status(&self) -> sutura_domain::pinned::CatalogLoadStatus {
        self.last_report().as_ref().map_or_else(
            sutura_domain::pinned::CatalogLoadStatus::default,
            sutura_domain::pinned::CatalogLoadStatus::from,
        )
    }
}

#[cfg(feature = "http")]
mod search_provider;
#[cfg(feature = "http")]
pub use search_provider::{DataHubSearchError, DataHubSearchProvider};

#[cfg(test)]
mod tests;
