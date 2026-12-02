#![forbid(unsafe_code)]
//! A [`SemanticCatalog`] over `DataHub`'s entity aspects: the canonical **declaring** source.
//!
//! `docs/adr/0016-what-datahub-can-carry.md` is the measurement that decides what this adapter is.
//! `DataHub` 1.7.0 holds a measure as a raw expression string in a dialect set that does not intersect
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

pub mod document;
pub mod fixture;
#[cfg(feature = "http")]
pub mod http;
pub mod report;
#[cfg(feature = "fake")]
pub mod test_support;

use std::collections::{BTreeMap, BTreeSet};

use parking_lot::Mutex;

pub use report::{DEFAULT_OFFENDER_LIMIT, ElementPath, LoadReport, Platform, RawUrn, Skip, SkipReason, SkippedEntity};

use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use sutura_domain::catalog::{
    Audience, Column, ColumnType, Definitions, DefinitionsByteBound, Description, InconsistentDefinitions, InvalidDescription,
    JoinKey, JoinKeys, Metric, Model, Relationship,
};
use sutura_domain::definitions::NotDigestible;
use sutura_domain::knowledge::KnowledgeCapabilities;
use sutura_domain::knowledge::{InconsistentKnowledge, Knowledge, KnowledgeInput};
use sutura_domain::model::{
    ColumnName, DimensionName, JoinType, MetricName, ModelName, QualifiedTable, RelationshipName, SourceName,
};
use sutura_domain::pinned::{
    CatalogKind, Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions, SemanticCatalog,
};

use crate::document::{Cardinality, RelationshipAspect, Snapshot, SuturaAnchor};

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
    /// on an unmapped platform is refused rather than guessed.
    #[error("model {model} lives on platform {platform}, and no source is declared for it")]
    UnknownPlatform { model: String, platform: String },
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
    #[error("model {model} has no readable fields")]
    NoFields { model: String },
}

/// A catalog read from `DataHub`'s entity aspects.
///
/// Generic in its reader rather than holding a boxed one, matching the warehouse adapters: there is
/// one per composition and a generic keeps the chosen reader visible. It carries the deployment's
/// source mapping - which `dataPlatform` answers to which `SourceName` - and the declared name and
/// version it is recorded under, the same way `sutura-catalog-local` carries its own.
#[derive(Debug)]
pub struct DataHubCatalog<R> {
    name: SourceName,
    version: DefinitionVersion,
    sources: BTreeMap<String, SourceName>,
    reader: R,
    definitions_bound: DefinitionsByteBound,
    /// `catalogs[].strict` - refuse on the first dropped element of any grain, rather than
    /// degrade and report (`github.com/telekom/sutura#2138` part a).
    strict: bool,
    /// The [`LoadReport`] from the most recent [`SemanticCatalog::load`], read back by
    /// [`Self::last_report`].
    last_report: Mutex<Option<LoadReport>>,
}

/// A bundle's two halves (its [`Content`] and the [`LoadReport`] of what was dropped reaching it),
/// or the first refusal in `strict` mode.
type AssembledOutcome = Result<(Content, LoadReport), DataHubError>;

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
            reader,
            definitions_bound: DefinitionsByteBound::DEFAULT,
            strict: false,
            last_report: Mutex::new(None),
        }
    }

    /// Declares `catalogs[].max_definitions_bytes` - `github.com/telekom/sutura#2071` - rather than
    /// [`DefinitionsByteBound::DEFAULT`].
    #[must_use]
    pub const fn with_definitions_bound(mut self, definitions_bound: DefinitionsByteBound) -> Self {
        self.definitions_bound = definitions_bound;
        self
    }

    /// Declares `catalogs[].strict` - refuse on the first unusable field, aspect, relationship or
    /// metric of any grain, rather than drop it and keep the rest
    /// (`github.com/telekom/sutura#2138` part a). Off by default: today's existing hard-refusal
    /// behaviour is exactly what `strict: true` reproduces, not a new stricter mode.
    #[must_use]
    pub const fn with_strict(mut self, strict: bool) -> Self {
        self.strict = strict;
        self
    }

    /// The [`LoadReport`] from the most recent [`SemanticCatalog::load`], if one has completed.
    #[must_use]
    pub fn last_report(&self) -> Option<LoadReport> {
        self.last_report.lock().clone()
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
    fn assemble(&self, snapshot: &Snapshot, reader_skips: Vec<Skip>) -> AssembledOutcome {
        let mut skips = reader_skips;

        let mut models = Vec::with_capacity(snapshot.datasets().len());
        let mut seen_models: BTreeSet<ModelName> = BTreeSet::new();
        for dataset in snapshot.datasets() {
            let Some(model) = self.convert_model(dataset, &mut seen_models, &mut skips)? else {
                continue;
            };
            models.push(model);
        }

        let mut relationships = Vec::with_capacity(snapshot.relationships().len());
        for relationship in snapshot.relationships() {
            match Self::convert_relationship(relationship) {
                Ok(converted) => relationships.push(converted),
                Err(_) if !self.strict => {
                    skips.push(Skip::relationship(
                        relationship.name().to_owned(),
                        relationship,
                        SkipReason::InvalidRelationship,
                    ));
                }
                Err(error) => return Err(error),
            }
        }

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
            if let Some(converted) = Self::convert_metric(metric, property, self.strict, &mut skips)? {
                metrics.push(converted);
            }
        }

        // Cross-entity consistency (a relationship or metric naming a model that was itself
        // skipped, a duplicate the pre-pass above missed, ...) is NOT chased further here: this
        // slice covers field/aspect/element-grain degradation and whole-dataset skip, not
        // cascading omission across entities. A `DataHubError` from here still propagates even in
        // non-strict mode - a stated limit, not a silent one.
        let definitions = Definitions::assemble_bounded(models, relationships, metrics, self.definitions_bound)
            .map_err(|cause| DataHubError::Inconsistent { cause })?;
        // No knowledge: a snapshot has no knowledge aspect to read (see the crate header), so the
        // bundle carries none and the declaration agrees - not because no metric exists for a
        // `Referent` to name, which stopped being true when a certified metric arrived. The
        // `Knowledge::assemble` call is what would refuse undeclared content the day a snapshot
        // produced any.
        let knowledge =
            Knowledge::assemble(&definitions, KnowledgeInput::none()).map_err(|cause| DataHubError::Knowledge { cause })?;
        Ok(((definitions, knowledge), LoadReport::new(skips)))
    }

    /// One `dataset` aspect into a [`Model`], degrading at the finest grain in non-strict mode
    /// (`github.com/telekom/sutura#2138` part a): an unusable field is dropped and the rest kept,
    /// a broken description or primary key is dropped and the model kept, and the whole dataset is
    /// skipped only when nothing usable remains (no readable field, an unmapped platform, or an
    /// unusable table/model name).
    ///
    /// **No field read here is security-relevant today** (see the crate header on audience): a
    /// partial keep can only narrow what a caller sees, never widen it. The day a column-level
    /// restriction or an allowlist-relevant property is read from `DataHub`, its own refusal must
    /// drop the whole dataset rather than degrade, and this comment is where that carve-out
    /// belongs.
    fn convert_model(
        &self,
        dataset: &document::DatasetAspect,
        seen_models: &mut BTreeSet<ModelName>,
        skips: &mut Vec<Skip>,
    ) -> Result<Option<Model>, DataHubError> {
        let subject = model_name(dataset.platform(), dataset.table());

        let Some(source) = self.sources.get(dataset.platform()).cloned() else {
            if self.strict {
                return Err(DataHubError::UnknownPlatform {
                    model: subject,
                    platform: dataset.platform().to_owned(),
                });
            }
            skips.push(Skip::dataset(
                subject,
                dataset,
                None,
                SkipReason::UnmappedPlatform {
                    platform: dataset.platform().to_owned(),
                },
            ));
            return Ok(None);
        };

        let name = match ModelName::parse(&subject) {
            Ok(name) => name,
            Err(cause) => {
                if self.strict {
                    return Err(DataHubError::Identifier {
                        kind: "model",
                        value: subject,
                        on: "a dataset".to_owned(),
                        cause,
                    });
                }
                skips.push(Skip::dataset(subject, dataset, None, SkipReason::InvalidModelName));
                return Ok(None);
            }
        };

        // Non-strict only: in strict mode a duplicate model name is not checked at all, matching
        // this method's pre-existing contract. Checked here, right after the name parses and while
        // `dataset` is still in scope, so the skip can name the dataset's own urn and platform -
        // `assemble`'s loop no longer has either once a `Model` is all it is handed back.
        if !self.strict && !seen_models.insert(name.clone()) {
            skips.push(Skip::dataset(
                subject,
                dataset,
                None,
                SkipReason::DuplicateModel { model: name },
            ));
            return Ok(None);
        }

        let table = match QualifiedTable::parse(dataset.table()) {
            Ok(table) => table,
            Err(cause) => {
                if self.strict {
                    return Err(DataHubError::Table {
                        value: dataset.table().to_owned(),
                        on: subject,
                        cause,
                    });
                }
                skips.push(Skip::dataset(subject, dataset, None, SkipReason::InvalidTablePath));
                return Ok(None);
            }
        };

        let columns = self.convert_columns(dataset, subject.as_str(), skips)?;

        if columns.is_empty() {
            if self.strict {
                return Err(DataHubError::NoFields { model: subject });
            }
            skips.push(Skip::dataset(subject, dataset, None, SkipReason::NoFields));
            return Ok(None);
        }

        let description = match Description::parse(dataset.description()) {
            Ok(description) => description,
            Err(cause) => {
                if self.strict {
                    return Err(DataHubError::Description { on: subject, cause });
                }
                skips.push(Skip::dataset(
                    subject.clone(),
                    dataset,
                    Some(ElementPath::new("description")),
                    SkipReason::InvalidDescription,
                ));
                Description::default()
            }
        };

        let primary_key: Vec<ColumnName> = if self.strict {
            dataset
                .primary_key()
                .iter()
                .map(|column| {
                    ColumnName::parse(column).map_err(|cause| DataHubError::Identifier {
                        kind: "column",
                        value: column.clone(),
                        on: subject.clone(),
                        cause,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            let parsed: Result<Vec<_>, _> = dataset.primary_key().iter().map(ColumnName::parse).collect();
            parsed.unwrap_or_else(|_| {
                skips.push(Skip::dataset(
                    subject.clone(),
                    dataset,
                    Some(ElementPath::new("primary_key")),
                    SkipReason::InvalidPrimaryKey,
                ));
                Vec::new()
            })
        };

        let built = Model::new(name, source, table, columns, description);
        if primary_key.is_empty() {
            return Ok(Some(built));
        }
        match built.clone().with_primary_key(primary_key) {
            Ok(with_key) => Ok(Some(with_key)),
            Err(cause) => {
                if self.strict {
                    return Err(DataHubError::Inconsistent { cause });
                }
                skips.push(Skip::dataset(
                    subject,
                    dataset,
                    Some(ElementPath::new("primary_key")),
                    SkipReason::InvalidPrimaryKey,
                ));
                Ok(Some(built))
            }
        }
    }

    /// `dataset`'s columns into [`Column`]s, split out of [`Self::convert_model`] to keep that
    /// method under the workspace's line cap. Strict mode refuses on the first unusable column;
    /// non-strict drops it and keeps going, the same per-column choice `convert_model` made inline
    /// before this split.
    fn convert_columns(
        &self,
        dataset: &document::DatasetAspect,
        subject: &str,
        skips: &mut Vec<Skip>,
    ) -> Result<Vec<Column>, DataHubError> {
        let mut columns = Vec::with_capacity(dataset.columns().len());
        for column in dataset.columns() {
            let column_name = match ColumnName::parse(column) {
                Ok(name) => name,
                Err(cause) => {
                    if self.strict {
                        return Err(DataHubError::Identifier {
                            kind: "column",
                            value: column.clone(),
                            on: subject.to_owned(),
                            cause,
                        });
                    }
                    skips.push(Skip::dataset(
                        format!("{subject}.{column}"),
                        dataset,
                        Some(ElementPath::new(column.clone())),
                        SkipReason::InvalidColumn { column: column.clone() },
                    ));
                    continue;
                }
            };
            let metadata = dataset.column_metadata(column);
            let data_type = metadata.and_then(document::ColumnMetadata::data_type);
            let description = metadata.and_then(document::ColumnMetadata::description);
            let built = match Column::from_metadata(column_name, data_type, description, None) {
                Ok(built) => built,
                Err(refusal) => {
                    let (column_name, cause) = refusal.into_parts();
                    if self.strict {
                        return Err(DataHubError::ColumnDescription {
                            on: subject.to_owned(),
                            column: column_name,
                            cause,
                        });
                    }
                    skips.push(Skip::dataset(
                        format!("{subject}.{column}"),
                        dataset,
                        Some(ElementPath::new(column_name.as_str())),
                        SkipReason::InvalidColumnDescription {
                            column: column_name.clone(),
                        },
                    ));
                    // A column's description is the only thing `from_metadata` can refuse (see
                    // the crate header on identifiers being checked earlier), and dropping it here
                    // can never fail: build it directly with no description rather than carry a
                    // panic path for an unreachable case.
                    Column::new(
                        column_name,
                        data_type.and_then(|raw| ColumnType::parse(raw).ok()),
                        Description::default(),
                        None,
                    )
                }
            };
            columns.push(built);
        }
        Ok(columns)
    }

    /// One `SemanticModelRelationship` into a [`Relationship`].
    fn convert_relationship(relationship: &RelationshipAspect) -> Result<Relationship, DataHubError> {
        let name = Self::identifier(
            relationship.name(),
            |raw| RelationshipName::parse(raw),
            "relationship",
            "a relationship",
        )?;
        let origin_model = Self::identifier(
            relationship.origin_model(),
            |raw| ModelName::parse(raw),
            "model",
            relationship.name(),
        )?;
        let origin_column = Self::identifier(
            relationship.origin_column(),
            |raw| ColumnName::parse(raw),
            "column",
            relationship.name(),
        )?;
        let target_model = Self::identifier(
            relationship.to_model(),
            |raw| ModelName::parse(raw),
            "model",
            relationship.name(),
        )?;
        let target_column = Self::identifier(
            relationship.to_column(),
            |raw| ColumnName::parse(raw),
            "column",
            relationship.name(),
        )?;
        let join_type = match relationship.cardinality() {
            Some(Cardinality::OneOne) => JoinType::OneToOne,
            Some(Cardinality::OneN) => JoinType::OneToMany,
            Some(Cardinality::NOne) => JoinType::ManyToOne,
            Some(Cardinality::NN) => {
                return Err(DataHubError::CardinalityUnrepresentable {
                    name: relationship.name().to_owned(),
                    cardinality: "many-to-many",
                });
            }
            None => {
                return Err(DataHubError::CardinalityUnrepresentable {
                    name: relationship.name().to_owned(),
                    cardinality: "undeclared",
                });
            }
        };
        Ok(Relationship::new(
            name,
            origin_model,
            target_model,
            join_type,
            JoinKeys::single(JoinKey::Equal {
                origin: origin_column,
                target: target_column,
            }),
        ))
    }

    /// One metric aspect carrying the deployment-defined
    /// [`SuturaContent`](crate::document::SuturaContent) into a certified domain [`Metric`].
    ///
    /// The measure ALREADY is the domain's own [`Measure`](sutura_domain::measure::Measure), and
    /// the filters, grains, dimensions and anchor are the domain's own closed vocabularies spelled
    /// as in a markdown metric - which is what makes the document closed: an unknown aggregate, an
    /// unknown operator, an unparseable value, a dimension unreachable through any relationship, a
    /// grainless metric or an unknown property all fail before or at `Definitions::assemble`, never
    /// guessed at. The three free strings (`model`, `time_column`, each nested `column`) are parsed
    /// here as the identifier type each claims to be, which is what turns an unparseable name into
    /// a typed [`DataHubError::Identifier`] naming the metric. `Definitions::assemble` is what
    /// finally decides the metric holds together: an unknown model, a measure or time column the
    /// model does not have, a filter whose column the model lacks, a dimension reachable only
    /// through a relationship whose cardinality is not vouched for, or no grains are all its
    /// refusals, mapped through [`DataHubError::Inconsistent`].
    /// One `metric` aspect into a [`Metric`], degrading at the dimension grain in non-strict mode:
    /// one bad dimension is dropped and the rest kept (`github.com/telekom/sutura#2138` part a). A
    /// broken `sutura` property body, identifier or metric-level structural failure still skips
    /// the whole metric (there is no partial metric), and is reported rather than refused.
    fn convert_metric(
        metric: &document::MetricAspect,
        property: &document::SuturaProperty,
        strict: bool,
        skips: &mut Vec<Skip>,
    ) -> Result<Option<Metric>, DataHubError> {
        let subject = metric.name().to_owned();

        let content = match property.assemble() {
            Ok(content) => content,
            Err(cause) => {
                if strict {
                    return Err(DataHubError::Sutura { metric: subject, cause });
                }
                skips.push(Skip::metric(
                    subject,
                    metric,
                    Some(ElementPath::new("sutura")),
                    SkipReason::InvalidMetric,
                ));
                return Ok(None);
            }
        };

        macro_rules! identifier_or_skip {
            ($raw:expr, $parse:expr, $kind:literal, $on:expr) => {
                match $parse($raw) {
                    Ok(value) => value,
                    Err(cause) => {
                        if strict {
                            return Err(DataHubError::Identifier {
                                kind: $kind,
                                value: $raw.to_owned(),
                                on: $on.to_owned(),
                                cause,
                            });
                        }
                        skips.push(Skip::metric(
                            subject,
                            metric,
                            Some(ElementPath::new($kind)),
                            SkipReason::InvalidMetric,
                        ));
                        return Ok(None);
                    }
                }
            };
        }

        let name = identifier_or_skip!(metric.name(), MetricName::parse, "metric", "a metric");
        let model = identifier_or_skip!(content.model(), ModelName::parse, "model", metric.name());
        let time_column = identifier_or_skip!(content.time_column(), ColumnName::parse, "column", metric.name());

        let grains = content.grains().iter().copied().collect();
        let required_filters = content.required_filters().to_vec();
        // A vector, handed on as a vector. This used to key the sequence by name and `collect`,
        // which kept the LAST of a duplicated pair in silence - the thing `SuturaContent`'s
        // `dimensions` field says a sequence exists to prevent, and the thing the markdown adapter
        // refused. `Metric::new` takes the vector now, so neither adapter can collapse the pair.
        let mut dimensions = Vec::with_capacity(content.dimensions().len());
        for dimension in content.dimensions() {
            match dimension.clone().into_domain() {
                Ok(converted) => dimensions.push(converted),
                Err(cause) => {
                    if strict {
                        return Err(DataHubError::EmptyViaChain {
                            metric: subject,
                            dimension: dimension.name().clone(),
                            cause,
                        });
                    }
                    skips.push(Skip::metric(
                        format!("{subject}.{}", dimension.name()),
                        metric,
                        Some(ElementPath::new(dimension.name().as_str())),
                        SkipReason::InvalidDimension {
                            dimension: dimension.name().clone(),
                        },
                    ));
                }
            }
        }

        let anchor = content.anchor().cloned().map(SuturaAnchor::into_domain);
        let description = match Description::parse(content.description()) {
            Ok(description) => description,
            Err(cause) => {
                if strict {
                    return Err(DataHubError::Description { on: subject, cause });
                }
                skips.push(Skip::metric(
                    subject,
                    metric,
                    Some(ElementPath::new("description")),
                    SkipReason::InvalidMetricDescription,
                ));
                Description::default()
            }
        };

        Metric::new(
            name,
            model,
            content.measure().clone(),
            required_filters,
            time_column,
            grains,
            dimensions,
            anchor,
            description,
            // This adapter reads a DataHub property that carries no audience metadata yet, so
            // every metric it produces is open - the pre-`docs/adr/0028` behaviour, preserved
            // rather than invented. A restricted DataHub-sourced metric needs a property this
            // adapter does not read today.
            Audience::Open,
        )
        .map(Some)
        .map_err(|cause| DataHubError::Inconsistent { cause })
    }

    /// Parses one identifier, mapping the domain refusal into this adapter's typed error.
    fn identifier<T>(
        raw: &str,
        parse: impl Fn(&str) -> Result<T, sutura_domain::model::InvalidIdentifier>,
        kind: &'static str,
        on: &str,
    ) -> Result<T, DataHubError> {
        parse(raw).map_err(|cause| DataHubError::Identifier {
            kind,
            value: raw.to_owned(),
            on: on.to_owned(),
            cause,
        })
    }
}

/// The model a dataset on `platform` over `table` is read as.
///
/// Its platform, then each part of its table path, `__` between them and `_` for every character a
/// model name refuses - `bigquery` and `acme-prod.sales.orders` read as
/// `bigquery__acme_prod__sales__orders`.
///
/// A name past [`MODEL_NAME_LIMIT`] keeps its first 54 characters, then `_` and eight hex digits
/// of the FNV-1a hash of the whole mapped name, so a long path still names a model a data system
/// keeps whole. A metric document names its model by this function's answer.
///
/// A function of the dataset alone, so reading another dataset never renames one. Two datasets it
/// maps to one name - two urns that differ only in their environment, only where a character
/// became `_`, or in a long tail whose hashes collide - are refused as one model declared twice by
/// `Definitions::assemble`.
#[must_use]
pub fn model_name(platform: &str, table: &str) -> String {
    let safe = |part: &str| -> String {
        part.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
            .collect()
    };
    let whole = core::iter::once(platform)
        .chain(table.split('.'))
        .map(safe)
        .collect::<Vec<_>>()
        .join("__");
    if whole.len() <= MODEL_NAME_LIMIT {
        return whole;
    }
    // ponytail: a 32-bit hash, so two long paths sharing a prefix collide about once in 2^32; a
    // collision is refused as a duplicate model rather than merged.
    let hash = whole.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    let kept: String = whole.chars().take(MODEL_NAME_LIMIT - 9).collect();
    format!("{kept}_{hash:08x}")
}

/// The longest name [`model_name`] gives: the domain's identifier limit, which a data system
/// truncates past rather than refuses.
pub const MODEL_NAME_LIMIT: usize = 63;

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
            .and_may_provide([
                DefinitionKind::Cardinality,
                DefinitionKind::Metrics,
                DefinitionKind::Grains,
                DefinitionKind::RequiredFilters,
                DefinitionKind::AllowedValues,
                DefinitionKind::Anchors,
                DefinitionKind::ColumnTypes,
                DefinitionKind::ColumnDescriptions,
            ]),
            KnowledgeCapabilities::none(),
        )
    }

    fn load(&self) -> Result<PinnedDefinitions, Self::Error> {
        let (snapshot, reader_skips) = self.reader.read_with_skips(self.strict)?;
        let ((definitions, knowledge), report) = self.assemble(&snapshot, reader_skips)?;
        self.report_load(report);
        PinnedDefinitions::pin(
            self.version.clone(),
            definitions,
            knowledge,
            ContributionManifest::single(self.name.clone(), Contribution::of(<Self as SemanticCatalog>::capabilities())),
        )
        .map_err(|cause| DataHubError::Digest { cause })
    }

    fn definitions_bound(&self) -> DefinitionsByteBound {
        self.definitions_bound
    }
}

#[cfg(test)]
mod tests;
