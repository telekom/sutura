//! Which catalog the service serves, and where the files it reads live.
//!
//! Two directories rather than one, because they are owned by different people. The catalog is
//! authored and reviewed - it is the definitions somebody certified - and the data directory is
//! wherever the files the engine reads happen to be mounted. Conflating them would make a
//! deployment that moved its data look like a catalog change, which is the one thing a pinned
//! bundle exists to make visible.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub use sutura_domain::catalog::CatalogPrecedence;
use sutura_domain::catalog::{Audience, DefinitionsByteBound, InvalidDefinitionsByteBound, ViewFacetPolicy};
use sutura_domain::model::SourceName;
use sutura_domain::pinned::DefinitionVersion;

mod collection;
mod facet_policy;
pub(crate) mod foundry;
mod invalid;
mod links;
mod owner_policy;
mod platform_scope;
pub use collection::Catalogs;
pub use facet_policy::FacetPolicy;
pub use invalid::InvalidCatalogSettings;
pub use links::LinkPolicy;
pub use owner_policy::{InvalidOwnerPolicy, OwnerPolicy};
pub use platform_scope::{InvalidPlatformScope, PlatformScope};
pub mod domain_tag;
pub mod entropy;
pub mod environment;
pub mod rdbms;
pub use crate::catalog::domain_tag::{DomainUrn, InvalidDomainUrn, InvalidTagUrn, TagUrn};
pub use crate::catalog::entropy::{
    EntropyAuth, EntropyBinding, EntropyOidc, EntropySettings, FieldName, FieldValue, InvalidBinding, InvalidConceptLinkBase,
    InvalidEntropyCatalog, ServerMatch,
};
pub use crate::catalog::environment::{EnvironmentToken, InvalidEnvironmentToken};
pub use crate::catalog::foundry::{FoundryAuth, FoundrySettings, InvalidFoundryCatalog};
// `DataHubPlatform` and `PlatformInstanceKey` live in `sutura-domain`, not here - this crate and
// the `sutura-catalog-datahub` adapter both read and write the same `platforms:`/
// `platform_instances:` maps, and the type must be the SAME one on both sides of that boundary
// (`cargo xtask check-boundaries` forbids the adapter from naming `sutura-config` itself) -
// `github.com/telekom/sutura#2146`.
pub use crate::catalog::rdbms::{
    CatalogConnection, CatalogEnvironment, Dialect, DictionarySource, DocumentationSchema, InvalidConnection,
    InvalidDocumentationSchema, InvalidRdbmsCatalog, LiveRowPredicate, MissingEndpointPolicy, OracleCatalogConnection,
    PostgresCatalogConnection, PredicateOperator, RdbmsSettings,
};
pub use crate::client_credentials::ClientCredentialsSettings;
pub(crate) use rdbms::RawColumnRule;
pub use sutura_domain::catalog::{DataHubPlatform, InvalidDataHubPlatform, InvalidPlatformInstanceKey, PlatformInstanceKey};

type SourceIdentifierDialects = BTreeMap<SourceName, sutura_domain::model::IdentifierDialect>;

/// Which adapter the catalog configuration names, and therefore which one opens it.
///
/// **A closed set of typed declarations, [`crate::sources::SourceKind`]'s shape on the metadata
/// side.** A DATA source's adapter is chosen by `SourceKind` and dispatched by the composition
/// root's exhaustive match with no wildcard arm; a METADATA source has exactly the same need, and
/// until this type existed the settings tree carried a directory and a version and no word an
/// operator could write to say *read the model from somewhere else* - so a second catalog kind
/// could merge complete and silently remain unreachable from any binary.
///
/// Eight variants. [`Self::Datahub`] says which and why, the way `SourceKind::BigQuery` does for
/// data systems: the vocabulary is the vocabulary of adapters this repository has, and an adapter
/// that exists in a record rather than in a linked crate is still a word an operator might write.
/// `#970` added the three declaring adapters that had a crate and no composition root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogKind {
    /// A directory of markdown documents with YAML frontmatter, read by `sutura-catalog-local`.
    ///
    /// The only kind either composition root can OPEN in this build: the markdown adapter is
    /// linked by `sutura serve` and, since issue #970, by `sutura mcp` over the same `catalogs:`
    /// declaration; `sutura query` still puts it behind its own directory argument.
    Markdown,
    /// A metadata service, read through the adapter `docs/adr/0016` specifies and #114 builds.
    ///
    /// **Openable behind `sutura-cli`'s default-off `datahub` feature; a build without it refuses
    /// this kind by name**, for exactly the reason `SourceKind::BigQuery` is refused: an operator
    /// who writes the word must be told the truth (the adapter is not linked) rather than sent
    /// looking for a typo.
    Datahub,
    /// A directory of OKF Frictionless Table Schema descriptors, read by `sutura-catalog-okf`.
    ///
    /// The narrowest of the three declaring adapters `#970` names, and the only one whose reader
    /// needs no service: one YAML document per table, on disk, like [`Self::Markdown`].
    /// `sutura-catalog-okf` is an unconditional dependency of `sutura serve`, so this kind is
    /// openable by every build of this binary.
    Okf,
    /// A directory of Open Data Contract Standard v3 contract documents, read by
    /// `sutura-catalog-datacontract`.
    ///
    /// The on-disk vocabulary used when interface catalogues are exported as data-contract YAML.
    /// `sutura-catalog-datacontract` is an unconditional dependency of `sutura serve`, so this kind
    /// is openable by every build of this binary.
    DataContract,
    /// An `OpenMetadata` deployment, decided by `sutura-catalog-openmetadata` over its own
    /// `SnapshotReader` port.
    ///
    /// **Openable behind `sutura-cli`'s default-off `openmetadata` feature; a build without it
    /// refuses this kind by name**, for exactly the reason `SourceKind::BigQuery` is refused: an
    /// operator who writes the word must be told the truth (the adapter is not linked) rather than
    /// sent looking for a typo. The HTTP reader (`#152`'s follow-up this arm wires) reads the
    /// deployment's `REST` API and maps it into the crate's recorded `Snapshot` shape.
    Openmetadata,
    /// An RDBMS dictionary, decided by `sutura-catalog-rdbms` over a `DictionaryReader` port.
    ///
    /// **A declarable kind that opens only on a build that links the `rdbms` feature** (which
    /// turns on `sutura-catalog-rdbms`'s `live` reader over a Postgres documentation schema); a
    /// build without it refuses the kind by name naming the feature, the same stand
    /// [`Self::Openmetadata`] makes. The composition root decides which, never the settings parse.
    Rdbms,
    /// A Cube metrics serving layer's metadata API, decided by `sutura-catalog-cube` over its
    /// `MetaReader` port.
    ///
    /// **Openable behind `sutura-cli`'s default-off `cube` feature; a build without it refuses this
    /// kind by name**, the stand [`Self::Openmetadata`] makes. It takes the same reader fields.
    Cube,
    /// **Experimental.** A Foundry ontology's metadata API, decided by `sutura-catalog-foundry` over
    /// its `OntologyReader` port, with the `foundry:` block's own keys ([`FoundrySettings`]).
    ///
    /// Openable behind `sutura-cli`'s default-off `foundry` feature, which no release turns on; a
    /// build without it refuses this kind by name.
    Foundry,
    /// EXPERIMENTAL: an HTTP metadata API that a pinned `OpenAPI` document and a mapping file in
    /// `dir` describe, decided by `sutura-catalog-openapi` over its `AnswerReader` port.
    ///
    /// **Openable behind `sutura-cli`'s default-off `openapi` feature; a build without it refuses
    /// this kind by name**, the stand [`Self::Openmetadata`] makes. It takes the same reader fields.
    OpenApi,
    /// A data product marketplace's REST API: data products and the data contracts their ports
    /// name.
    ///
    /// **Declarable, and refused by name by every build**: no build links its reader yet.
    Entropy,
}
/// The configured word did not name a kind of catalog this build has.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{found}` does not name a kind of catalog - one of: {}", CatalogKind::NAMES.join(", "))]
pub struct UnknownCatalogKind {
    found: String,
}

impl CatalogKind {
    /// Every accepted spelling, so a message and the parser cannot disagree.
    pub const NAMES: &'static [&'static str] = &[
        "markdown",
        "datahub",
        "okf",
        "datacontract",
        "openmetadata",
        "rdbms",
        "cube",
        "foundry",
        "openapi",
        "entropy",
    ];

    /// Reads the configured word.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, UnknownCatalogKind> {
        match raw.as_ref().trim() {
            "markdown" => Ok(Self::Markdown),
            "datahub" => Ok(Self::Datahub),
            "okf" => Ok(Self::Okf),
            "datacontract" => Ok(Self::DataContract),
            "openmetadata" => Ok(Self::Openmetadata),
            "rdbms" => Ok(Self::Rdbms),
            "cube" => Ok(Self::Cube),
            "foundry" => Ok(Self::Foundry),
            "openapi" => Ok(Self::OpenApi),
            "entropy" => Ok(Self::Entropy),
            other => Err(UnknownCatalogKind {
                found: String::from(other),
            }),
        }
    }

    /// The spelling, for the startup log.
    #[inline]
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Markdown => "markdown",
            Self::Datahub => "datahub",
            Self::Okf => "okf",
            Self::DataContract => "datacontract",
            Self::Openmetadata => "openmetadata",
            Self::Rdbms => "rdbms",
            Self::Cube => "cube",
            Self::Foundry => "foundry",
            Self::OpenApi => "openapi",
            Self::Entropy => "entropy",
        }
    }

    /// The precedence weight a catalog of this kind opens with when `catalogs[].precedence` is
    /// absent - `github.com/telekom/sutura#2127`.
    ///
    /// **A service-backed kind outranks a document kind, which outranks the local/markdown
    /// fallback**, so a deployment mixing kinds for the first time (nobody wrote `precedence:`
    /// anywhere) keeps today's single-kind behaviour unless two declared catalogs actually
    /// collide on the same entity - an existing config with no collision is unaffected either way.
    /// [`Self::Markdown`] is lowest because it is the one every build can always open, the
    /// fallback/local-override position; [`Self::Rdbms`] sits above the document kinds because a
    /// live dictionary read is closer to ground truth than an authored document. Two kinds sharing
    /// one weight by this default (`Okf`/`DataContract`, and `Datahub`/`Openmetadata`/`Cube`) is
    /// intentional - those pairs are not expected to collide in one deployment, and if they do, the
    /// equal-weight refusal in `sutura-app` fires exactly as it would for any genuinely
    /// undecidable pair.
    #[inline]
    #[must_use]
    pub const fn default_precedence(self) -> CatalogPrecedence {
        match self {
            Self::Markdown => CatalogPrecedence::new(0),
            Self::Okf | Self::DataContract => CatalogPrecedence::new(10),
            Self::Rdbms => CatalogPrecedence::new(20),
            Self::OpenApi => CatalogPrecedence::new(30),
            Self::Datahub | Self::Openmetadata | Self::Cube | Self::Entropy | Self::Foundry => CatalogPrecedence::new(40),
        }
    }
}

/// Where the definitions and the data are, and what the resulting bundle is called.
///
/// Each catalog carries a declared NAME, the way a `sources:` entry carries an alias: the
/// contribution manifest keys on it, and a reviewer reads it in a settings file. It is named by
/// code and not by index so that reordering the list does not silently rename a contributor.
/// `catalog.platform_instances`: a `DataHub` platform mapped to its own instance-to-source map -
/// see the field doc on [`CatalogSettings::platform_instances`].
pub type PlatformInstances = BTreeMap<DataHubPlatform, BTreeMap<PlatformInstanceKey, SourceName>>;
/// Exact `BigQuery` database ids mapped to declared source aliases.
pub type DatabaseSources = BTreeMap<sutura_domain::catalog::BigQueryDatabaseId, SourceName>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogSettings {
    name: SourceName,
    kind: CatalogKind,
    dir: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    version: DefinitionVersion,
    /// `catalog.kind: datahub`, `entropy` and the HTTP readers - see [`Self::with_datahub_reader`].
    /// `None` for every other kind, and for such an entry before that step runs.
    endpoint: Option<String>,
    /// `catalog.kind: datahub` only - the settings-declared file a composition root reads the
    /// personal access token from at boot. Never the token itself.
    token_file: Option<PathBuf>,
    /// `catalog.kind: datahub` and `entropy` - the deployment-chosen property name.
    metric_property: Option<String>,
    data_contract_property: Option<sutura_domain::catalog::StructuredPropertyName>,
    /// `catalog.kind: datahub` only - the structured property of a metric entity read as its answer label.
    answer_label_property: Option<sutura_domain::catalog::StructuredPropertyName>,
    /// `catalog.kind: datahub` only - the example skips a load report keeps per skip reason.
    offenders_per_reason: sutura_domain::pinned::OffenderLimit,
    /// `DataHub` models are discoverable but cannot be planned for execution.
    metadata_only: bool,
    owners: OwnerPolicy,
    facets: FacetPolicy,
    view_facets: ViewFacetPolicy,
    links: LinkPolicy,
    /// `None` is `structured_properties: false`.
    structured_properties: Option<sutura_domain::catalog::StructuredPropertyPolicy>,
    /// Explicit catalog-wide visibility for discovered `DataHub` models. Absence stays invisible
    /// to caller-scoped views; it never becomes `open` implicitly.
    audience: Option<Audience>,
    /// `catalog.kind: datahub` only - each `DataHub` platform mapped to the declared source alias
    /// serving its datasets. Empty means the single `bigquery` platform, served by this catalog's
    /// own name.
    platforms: BTreeMap<DataHubPlatform, SourceName>,
    /// `catalog.kind: datahub` only - `github.com/telekom/sutura#2141`/`#2146`. Maps a `DataHub`
    /// platform to its own instance-token-to-source-alias map (the leading segment of `DataHub`'s
    /// `<instance>.<db>.<schema>.<table>` platform-instance naming), so the same instance token on
    /// two platforms resolves on its own platform only. Empty means no dataset is expected to
    /// carry an instance segment - one that does is a typed skip/refusal naming the instance.
    platform_instances: PlatformInstances,
    /// Source-less metadata search scope; empty means no explicit scope was declared.
    platform_scope: PlatformScope,
    /// Exact `BigQuery` database ids mapped to source aliases. A non-empty map opts out of
    /// platform-wide fallback so every other discovered database stays metadata-only.
    database_sources: DatabaseSources,
    source_identifier_dialects: SourceIdentifierDialects,
    /// `catalog.kind: datahub` only - `github.com/telekom/sutura#2138`. `false` (what
    /// [`Self::parse_optional`] starts at) is the default: a malformed aspect, an unresolvable
    /// relationship endpoint or a same-entity collision is skipped and recorded rather than
    /// refusing the whole load. `true` restores the pre-#2138 refuse-not-guess behaviour, so a
    /// deployment that wants a bad catalog to fail loudly still can.
    strict: bool,
    /// `catalog.kind: datahub` only - `github.com/telekom/sutura#2138` part c. Empty (what
    /// [`Self::parse_optional`] starts at) means every environment loads; non-empty is an
    /// allow-list of urn `<env>` tokens, matched case-insensitively. Filtering happens after the
    /// reader has already fetched every dataset the source has - this is a client-side filter
    /// over that snapshot, not a server-side query parameter - and an excluded dataset is counted
    /// (`out_of_scope`) rather than silently dropped.
    environments: Vec<EnvironmentToken>,
    /// `catalog.kind: datahub` only - the deny-list counterpart to [`Self::environments`].
    /// Applied after the same already-fetched snapshot.
    exclude_environments: Vec<EnvironmentToken>,
    /// `catalog.kind: datahub` only - an allow-list of urn prefixes; empty means every urn loads.
    /// Applied after the reader has already fetched every dataset, like [`Self::environments`].
    urn_prefixes: Vec<String>,
    /// `catalog.kind: datahub` only - the deny-list counterpart to [`Self::urn_prefixes`].
    /// Applied after the same already-fetched snapshot.
    exclude_urn_prefixes: Vec<String>,
    /// `catalog.kind: datahub` only - `github.com/telekom/sutura#2144`. An allow-list of `urn:li:domain:...` urns, pushed by `#2148` into the reader's server-side search `query=`.
    domains: Vec<DomainUrn>,
    /// `catalog.kind: datahub` only - the deny-list counterpart to [`Self::domains`].
    exclude_domains: Vec<DomainUrn>,
    /// `catalog.kind: datahub` only - `github.com/telekom/sutura#2144`, same shape as [`Self::domains`].
    tags: Vec<TagUrn>,
    /// `catalog.kind: datahub` only - the deny-list counterpart to [`Self::tags`].
    exclude_tags: Vec<TagUrn>,
    /// `catalog.kind: datahub` only - the read deadline in seconds, shared across every
    /// request one `read()` makes, pages included. `None` means the reader's own recommended
    /// default.
    deadline_seconds: Option<u64>,
    /// `catalog.kind: datahub` only - the response-size cap in bytes. `None` means the reader's
    /// own recommended default.
    max_response_bytes: Option<u64>,
    /// `github.com/telekom/sutura#975` - every kind, not `datahub` alone: how often a composition
    /// root that DRIVES a refresh re-reads this catalog and re-pins it. A settings file always
    /// yields `Some` - [`Self::DEFAULT_REFRESH_SECONDS`] when the key is absent; `None` means
    /// never and is reachable only by building the settings in code.
    refresh_seconds: Option<u64>,
    /// `github.com/telekom/sutura#2071` - every kind, not `rdbms` alone: the aggregate byte bound
    /// `Definitions::assemble_bounded` checks this catalog's authored content against. Always
    /// resolved - [`DefinitionsByteBound::default`] (1 MiB) when the key is absent, never a second
    /// `None`-means-default the way [`Self::refresh_seconds`] needs, because there is no "never"
    /// reading for this one.
    definitions_bound: DefinitionsByteBound,
    /// `catalog.kind: rdbms` only, all or nothing. `None` for every other kind.
    rdbms: Option<RdbmsSettings>,
    /// `catalog.kind: entropy` only. `None` for every other kind.
    entropy: Option<EntropySettings>,
    /// `github.com/telekom/sutura#2127` - every kind, not one mixed pair alone: which contributor
    /// wins a same-entity collision in a mixed-kind deployment. [`Self::parse_optional`] fills
    /// [`CatalogKind::default_precedence`] for the entry's kind; [`Self::with_precedence`]
    /// overrides it when `catalogs[].precedence` is written.
    precedence: CatalogPrecedence,
    /// `catalog.kind: foundry` only, all or nothing. `None` for every other kind.
    foundry: Option<FoundrySettings>,
}

impl CatalogSettings {
    /// Reads the declared name, kind, directories and version label.
    ///
    /// Existence of the directories is checked when the catalog loads, not here: a directory can
    /// disappear after configuration parsing.
    pub fn parse(
        name: SourceName,
        kind: CatalogKind,
        dir: PathBuf,
        data_dir: PathBuf,
        version: DefinitionVersion,
    ) -> Result<Self, InvalidCatalogSettings> {
        Self::parse_optional(name, kind, Some(dir), Some(data_dir), version)
    }

    /// Allows the live catalog kind to omit directories while requiring them for other kinds.
    pub(crate) fn parse_optional(
        name: SourceName,
        kind: CatalogKind,
        dir: Option<PathBuf>,
        data_dir: Option<PathBuf>,
        version: DefinitionVersion,
    ) -> Result<Self, InvalidCatalogSettings> {
        if dir.as_ref().is_some_and(|path| path.as_os_str().is_empty()) {
            return Err(InvalidCatalogSettings::EmptyPath { name: "catalogs[].dir" });
        }
        if data_dir.as_ref().is_some_and(|path| path.as_os_str().is_empty()) {
            return Err(InvalidCatalogSettings::EmptyPath {
                name: "catalogs[].data_dir",
            });
        }
        if !matches!(kind, CatalogKind::Rdbms | CatalogKind::Entropy | CatalogKind::Foundry) {
            if dir.is_none() {
                return Err(InvalidCatalogSettings::EmptyPath { name: "catalogs[].dir" });
            }
            if data_dir.is_none() {
                return Err(InvalidCatalogSettings::EmptyPath {
                    name: "catalogs[].data_dir",
                });
            }
        }
        Ok(Self {
            name,
            kind,
            dir,
            data_dir,
            version,
            endpoint: None,
            token_file: None,
            metric_property: None,
            data_contract_property: None,
            answer_label_property: None,
            offenders_per_reason: sutura_domain::pinned::OffenderLimit::DEFAULT,
            metadata_only: false,
            owners: OwnerPolicy::Full,
            facets: FacetPolicy::ALL,
            view_facets: ViewFacetPolicy::ALL,
            links: LinkPolicy::new(true, true),
            structured_properties: Some(sutura_domain::catalog::StructuredPropertyPolicy::default()),
            audience: None,
            platforms: BTreeMap::new(),
            platform_instances: BTreeMap::new(),
            platform_scope: BTreeMap::new(),
            database_sources: BTreeMap::new(),
            source_identifier_dialects: BTreeMap::new(),
            strict: false,
            environments: Vec::new(),
            exclude_environments: Vec::new(),
            urn_prefixes: Vec::new(),
            exclude_urn_prefixes: Vec::new(),
            domains: Vec::new(),
            exclude_domains: Vec::new(),
            tags: Vec::new(),
            exclude_tags: Vec::new(),
            deadline_seconds: None,
            max_response_bytes: None,
            refresh_seconds: None,
            definitions_bound: DefinitionsByteBound::default(),
            rdbms: None,
            entropy: None,
            precedence: kind.default_precedence(),
            foundry: None,
        })
    }

    /// Overrides this entry's precedence weight - `#2127`. `None` (what [`Self::parse_optional`]
    /// starts at) keeps [`CatalogKind::default_precedence`] for the declared kind; infallible,
    /// because every `u32` is a usable weight.
    #[must_use]
    pub const fn with_precedence(mut self, precedence: Option<u32>) -> Self {
        if let Some(weight) = precedence {
            self.precedence = CatalogPrecedence::new(weight);
        }
        self
    }

    /// The resolved precedence weight - always a value, defaulted per [`CatalogKind`] when the
    /// deployment wrote none.
    #[inline]
    pub const fn precedence(&self) -> CatalogPrecedence {
        self.precedence
    }

    /// The interval a catalog declared without `refresh_seconds` is re-read at - fifteen minutes.
    /// `defaults.yaml`'s default entry spells the same number, and cells hold each against the
    /// literal 900.
    pub const DEFAULT_REFRESH_SECONDS: u64 = 900;

    /// Declares how often this catalog is re-read and re-pinned - `#975`. `None` (what
    /// [`Self::parse`] starts at) means never; `Some(0)` is refused rather than read as "never" or
    /// "as fast as possible", so an operator who wrote a literal `0` is told rather than silently
    /// ignored.
    pub fn with_refresh_seconds(mut self, refresh_seconds: Option<u64>) -> Result<Self, InvalidCatalogSettings> {
        if refresh_seconds == Some(0) {
            return Err(InvalidCatalogSettings::ZeroRefresh { name: self.name });
        }
        self.refresh_seconds = refresh_seconds;
        Ok(self)
    }

    /// The declared refresh interval, or `None` for never.
    #[inline]
    pub const fn refresh_seconds(&self) -> Option<u64> {
        self.refresh_seconds
    }

    /// Declares the aggregate byte bound this catalog's authored content is checked against -
    /// `github.com/telekom/sutura#2071`. `None` (what [`Self::parse`] starts at) keeps
    /// [`DefinitionsByteBound::default`]; `Some` is parsed and refused the same way a reader builds
    /// one from any other source.
    pub fn with_max_definitions_bytes(mut self, max_definitions_bytes: Option<u64>) -> Result<Self, InvalidCatalogSettings> {
        if let Some(bytes) = max_definitions_bytes {
            // A `u64` that does not fit `usize` (32-bit only) is already above the ceiling -
            // folding it to `usize::MAX` reports that refusal instead of a silent truncation.
            let bytes = usize::try_from(bytes).unwrap_or(usize::MAX);
            self.definitions_bound =
                DefinitionsByteBound::parse(bytes).map_err(|cause| InvalidCatalogSettings::InvalidDefinitionsBound {
                    name: self.name.clone(),
                    cause,
                })?;
        }
        Ok(self)
    }

    /// The resolved aggregate byte bound - always a value, never a second "absent" reading.
    #[inline]
    pub const fn max_definitions_bytes(&self) -> DefinitionsByteBound {
        self.definitions_bound
    }

    /// Adds the `catalog.kind: rdbms`-only settings. `parse_catalogs` calls this only when `kind`
    /// parsed as [`CatalogKind::Rdbms`].
    #[must_use]
    pub fn with_rdbms(mut self, rdbms: RdbmsSettings) -> Self {
        self.rdbms = Some(rdbms);
        self
    }

    /// The rdbms-only settings, `Some` exactly for a `kind: rdbms` entry read from settings.
    #[inline]
    pub const fn rdbms(&self) -> Option<&RdbmsSettings> {
        self.rdbms.as_ref()
    }

    /// Adds a `catalog.kind: entropy` entry's endpoint, metric property, sign-in and bindings.
    /// `parse_catalogs` calls this only when `kind` parsed as [`CatalogKind::Entropy`].
    pub fn with_entropy(
        mut self,
        endpoint: String,
        metric_property: String,
        entropy: EntropySettings,
    ) -> Result<Self, InvalidCatalogSettings> {
        for (field, value) in [("endpoint", &endpoint), ("metric_property", &metric_property)] {
            if value.trim().is_empty() {
                return Err(InvalidCatalogSettings::MissingForReader { kind: "entropy", field });
            }
        }
        if endpoint.contains('@') {
            return Err(InvalidCatalogSettings::CredentialsInEndpoint { name: self.name });
        }
        self.endpoint = Some(endpoint);
        self.metric_property = Some(metric_property);
        self.entropy = Some(entropy);
        Ok(self)
    }

    /// The entropy-only settings, `Some` exactly for a `kind: entropy` entry read from settings.
    #[inline]
    pub const fn entropy(&self) -> Option<&EntropySettings> {
        self.entropy.as_ref()
    }

    /// Adds the Foundry reader settings.
    pub fn with_foundry(mut self, endpoint: String, foundry: FoundrySettings) -> Result<Self, InvalidCatalogSettings> {
        if endpoint.trim().is_empty() {
            return Err(InvalidCatalogSettings::MissingForReader {
                kind: self.kind.as_str(),
                field: "endpoint",
            });
        }
        if endpoint.contains('@') {
            return Err(InvalidCatalogSettings::CredentialsInEndpoint { name: self.name });
        }
        self.endpoint = Some(endpoint);
        self.foundry = Some(foundry);
        Ok(self)
    }

    /// The foundry-only settings, `Some` exactly for a `kind: foundry` entry read from settings.
    #[inline]
    pub const fn foundry(&self) -> Option<&FoundrySettings> {
        self.foundry.as_ref()
    }

    /// The foundry-only settings, to adopt the same-alias source's exclusions at load.
    pub(crate) const fn foundry_mut(&mut self) -> Option<&mut FoundrySettings> {
        self.foundry.as_mut()
    }

    /// Adds the three `catalog.kind: datahub`-only fields to an already-parsed entry.
    ///
    /// A separate step rather than three more parameters on [`Self::parse`], so every existing
    /// caller - every markdown entry, every test that builds one - is unaffected by a kind no
    /// binary in this repository could open until issue #202's reader arrived. `parse_catalogs`
    /// calls this only when `kind` parsed as [`CatalogKind::Datahub`].
    pub fn with_datahub_reader(
        mut self,
        endpoint: String,
        token_file: PathBuf,
        metric_property: String,
    ) -> Result<Self, InvalidCatalogSettings> {
        if endpoint.trim().is_empty() {
            return Err(InvalidCatalogSettings::MissingForDatahub { field: "endpoint" });
        }
        if endpoint.contains('@') {
            return Err(InvalidCatalogSettings::CredentialsInEndpoint { name: self.name });
        }
        if token_file.as_os_str().is_empty() {
            return Err(InvalidCatalogSettings::MissingForDatahub { field: "token_file" });
        }
        if metric_property.trim().is_empty() {
            return Err(InvalidCatalogSettings::MissingForDatahub {
                field: "metric_property",
            });
        }
        self.endpoint = Some(endpoint);
        self.token_file = Some(token_file);
        self.metric_property = Some(metric_property);
        Ok(self)
    }

    #[must_use]
    pub fn with_datahub_platform_instances(mut self, platform_instances: PlatformInstances) -> Self {
        self.platform_instances = platform_instances;
        self
    }

    #[must_use]
    pub const fn with_datahub_metadata_only(mut self, metadata_only: bool) -> Self {
        self.metadata_only = metadata_only;
        self
    }

    pub const fn metadata_only(&self) -> bool {
        self.metadata_only
    }

    #[must_use]
    pub const fn with_datahub_owners(mut self, owners: OwnerPolicy) -> Self {
        self.owners = owners;
        self
    }

    #[must_use]
    pub const fn with_datahub_facets(mut self, facets: FacetPolicy) -> Self {
        self.facets = facets;
        self
    }

    pub const fn facets(&self) -> FacetPolicy {
        self.facets
    }

    #[must_use]
    pub const fn with_datahub_view_facets(mut self, view_facets: ViewFacetPolicy) -> Self {
        self.view_facets = view_facets;
        self
    }

    pub const fn view_facets(&self) -> ViewFacetPolicy {
        self.view_facets
    }

    /// Which of `upstreamLineage` and `siblings` this catalog serves, both by default.
    #[must_use]
    pub const fn with_datahub_links(mut self, links: LinkPolicy) -> Self {
        self.links = links;
        self
    }

    pub const fn links(&self) -> LinkPolicy {
        self.links
    }

    /// What the reader asks `DataHub` for: both aspects feed only a `metadata_only` catalog's
    /// models, so any other catalog asks for neither.
    pub const fn served_links(&self) -> LinkPolicy {
        if self.metadata_only {
            self.links
        } else {
            LinkPolicy::new(false, false)
        }
    }

    #[must_use]
    pub fn with_datahub_structured_properties(
        mut self,
        policy: Option<sutura_domain::catalog::StructuredPropertyPolicy>,
    ) -> Self {
        self.structured_properties = policy;
        self
    }

    pub const fn structured_properties(&self) -> Option<&sutura_domain::catalog::StructuredPropertyPolicy> {
        self.structured_properties.as_ref()
    }

    pub const fn owners(&self) -> (bool, bool) {
        match self.owners {
            OwnerPolicy::Full => (true, true),
            OwnerPolicy::Groups => (false, true),
            OwnerPolicy::Off => (false, false),
        }
    }

    pub const fn platform_instances(&self) -> &PlatformInstances {
        &self.platform_instances
    }

    pub const fn audience(&self) -> Option<&Audience> {
        self.audience.as_ref()
    }

    #[must_use]
    pub fn with_datahub_audience(mut self, audience: Option<Audience>) -> Self {
        self.audience = audience;
        self
    }

    /// Adds the `catalog.kind: datahub`-only platform-to-source map. `parse_catalogs` has already
    /// checked that every value names a declared source.
    #[must_use]
    pub fn with_datahub_platforms(mut self, platforms: BTreeMap<DataHubPlatform, SourceName>) -> Self {
        self.platforms = platforms;
        self
    }

    /// The declared platform-to-source map; empty selects the single `bigquery` platform.
    #[inline]
    pub const fn platforms(&self) -> &BTreeMap<DataHubPlatform, SourceName> {
        &self.platforms
    }

    /// Adds the source-less metadata platform/instance selection.
    #[must_use]
    pub fn with_datahub_platform_scope(mut self, platform_scope: PlatformScope) -> Self {
        self.platform_scope = platform_scope;
        self
    }

    /// The metadata-only platform/instance selection; empty means no explicit selection.
    #[inline]
    pub const fn platform_scope(&self) -> &PlatformScope {
        &self.platform_scope
    }

    #[must_use]
    pub fn with_datahub_database_sources(mut self, database_sources: DatabaseSources) -> Self {
        self.database_sources = database_sources;
        self
    }

    #[inline]
    pub const fn database_sources(&self) -> &DatabaseSources {
        &self.database_sources
    }

    #[must_use]
    pub fn with_datahub_source_identifier_dialects(mut self, dialects: SourceIdentifierDialects) -> Self {
        self.source_identifier_dialects = dialects;
        self
    }

    #[must_use]
    pub const fn source_identifier_dialects(&self) -> &SourceIdentifierDialects {
        &self.source_identifier_dialects
    }

    /// Adds the `catalog.kind: datahub`-only `strict` flag - `#2138`. Infallible: every `bool` is
    /// usable.
    #[must_use]
    pub const fn with_datahub_strict(mut self, strict: bool) -> Self {
        self.strict = strict;
        self
    }

    /// Whether this catalog refuses a malformed aspect, an unresolvable relationship or a
    /// collision instead of skipping and recording it. `false` for every kind but `datahub`.
    #[inline]
    pub const fn strict(&self) -> bool {
        self.strict
    }

    /// Adds the four `catalog.kind: datahub`-only scope filters - `#2138` part c. Infallible: an
    /// empty list is the same as absent (no restriction on that axis).
    #[must_use]
    pub fn with_datahub_scope_filters(
        mut self,
        environments: Vec<EnvironmentToken>,
        exclude_environments: Vec<EnvironmentToken>,
        urn_prefixes: Vec<String>,
        exclude_urn_prefixes: Vec<String>,
    ) -> Self {
        self.environments = environments;
        self.exclude_environments = exclude_environments;
        self.urn_prefixes = urn_prefixes;
        self.exclude_urn_prefixes = exclude_urn_prefixes;
        self
    }

    /// The urn `<env>` allow-list; empty means every environment loads.
    #[inline]
    pub fn environments(&self) -> &[EnvironmentToken] {
        &self.environments
    }

    /// The urn `<env>` deny-list.
    #[inline]
    pub fn exclude_environments(&self) -> &[EnvironmentToken] {
        &self.exclude_environments
    }

    /// The urn-prefix allow-list; empty means every urn loads.
    #[inline]
    pub fn urn_prefixes(&self) -> &[String] {
        &self.urn_prefixes
    }

    /// The urn-prefix deny-list.
    #[inline]
    pub fn exclude_urn_prefixes(&self) -> &[String] {
        &self.exclude_urn_prefixes
    }

    /// Adds the four `catalog.kind: datahub`-only search filters - `#2144`. Infallible like
    /// [`Self::with_datahub_scope_filters`]; kept separate to stay under clippy's
    /// `too_many_arguments`. Built into the server-side search query by `#2148`.
    #[must_use]
    pub fn with_datahub_search_filters(
        mut self,
        domains: Vec<DomainUrn>,
        exclude_domains: Vec<DomainUrn>,
        tags: Vec<TagUrn>,
        exclude_tags: Vec<TagUrn>,
    ) -> Self {
        self.domains = domains;
        self.exclude_domains = exclude_domains;
        self.tags = tags;
        self.exclude_tags = exclude_tags;
        self
    }

    /// The `urn:li:domain:...` allow-list, built into the server-side search query `#2148`
    /// builds; empty means every domain loads.
    #[inline]
    pub fn domains(&self) -> &[DomainUrn] {
        &self.domains
    }

    /// The domain deny-list counterpart to [`Self::domains`].
    #[inline]
    pub fn exclude_domains(&self) -> &[DomainUrn] {
        &self.exclude_domains
    }

    /// The `urn:li:tag:...` allow-list, built into the server-side search query `#2148` builds;
    /// empty means every tag loads (and every dataset, since tags are an intersection filter).
    #[inline]
    pub fn tags(&self) -> &[TagUrn] {
        &self.tags
    }

    /// The tag deny-list counterpart to [`Self::tags`].
    #[inline]
    pub fn exclude_tags(&self) -> &[TagUrn] {
        &self.exclude_tags
    }

    /// Adds the reader fields of an `openmetadata`, `cube` or `openapi` entry.
    pub fn with_http_reader(mut self, endpoint: String, token_file: PathBuf) -> Result<Self, InvalidCatalogSettings> {
        if endpoint.trim().is_empty() {
            return Err(InvalidCatalogSettings::MissingForReader {
                kind: self.kind.as_str(),
                field: "endpoint",
            });
        }
        if endpoint.contains('@') {
            return Err(InvalidCatalogSettings::CredentialsInEndpoint { name: self.name });
        }
        if token_file.as_os_str().is_empty() {
            return Err(InvalidCatalogSettings::MissingForReader {
                kind: self.kind.as_str(),
                field: "token_file",
            });
        }
        self.endpoint = Some(endpoint);
        self.token_file = Some(token_file);
        Ok(self)
    }

    /// Adds optional read bounds for an HTTP reader.
    #[must_use]
    pub const fn with_read_bounds(mut self, deadline_seconds: Option<u64>, max_response_bytes: Option<u64>) -> Self {
        self.deadline_seconds = deadline_seconds;
        self.max_response_bytes = max_response_bytes;
        self
    }

    /// The declared name, which the contribution manifest keys on.
    #[inline]
    pub const fn name(&self) -> &SourceName {
        &self.name
    }

    /// Which adapter opens this catalog.
    #[inline]
    pub const fn kind(&self) -> CatalogKind {
        self.kind
    }

    /// The declared catalog directory. Required for every kind except `rdbms`, `entropy`, and `foundry`.
    #[inline]
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// The declared data directory. Required for every kind except `rdbms`, `entropy`, and `foundry`.
    #[inline]
    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    #[inline]
    pub const fn version(&self) -> &DefinitionVersion {
        &self.version
    }
    /// The declared endpoint, once [`Self::with_datahub_reader`], [`Self::with_http_reader`] or
    /// [`Self::with_entropy`] has run.
    #[inline]
    pub fn endpoint(&self) -> Option<&str> {
        self.endpoint.as_deref()
    }

    /// The declared personal-access-token file, once [`Self::with_datahub_reader`] has run.
    #[inline]
    pub fn token_file(&self) -> Option<&Path> {
        self.token_file.as_deref()
    }

    /// The deployment-chosen property name, once [`Self::with_datahub_reader`] or
    /// [`Self::with_entropy`] has run.
    #[inline]
    pub fn metric_property(&self) -> Option<&str> {
        self.metric_property.as_deref()
    }

    /// Selects the dataset property that `has: data_contract` searches in `DataHub`.
    #[must_use]
    pub fn with_data_contract_property(mut self, name: Option<sutura_domain::catalog::StructuredPropertyName>) -> Self {
        self.data_contract_property = name;
        self
    }

    #[must_use]
    pub const fn data_contract_property(&self) -> Option<&sutura_domain::catalog::StructuredPropertyName> {
        self.data_contract_property.as_ref()
    }

    /// Selects the metric property whose value is the metric's answer label.
    #[must_use]
    pub fn with_answer_label_property(mut self, name: Option<sutura_domain::catalog::StructuredPropertyName>) -> Self {
        self.answer_label_property = name;
        self
    }

    #[must_use]
    pub const fn answer_label_property(&self) -> Option<&sutura_domain::catalog::StructuredPropertyName> {
        self.answer_label_property.as_ref()
    }

    /// Selects how many example skips a load report keeps per skip reason.
    #[must_use]
    pub const fn with_offenders_per_reason(mut self, limit: sutura_domain::pinned::OffenderLimit) -> Self {
        self.offenders_per_reason = limit;
        self
    }

    #[must_use]
    pub const fn offenders_per_reason(&self) -> sutura_domain::pinned::OffenderLimit {
        self.offenders_per_reason
    }

    /// The declared read deadline in seconds, or `None` to use the reader's own recommended
    /// default.
    #[inline]
    pub const fn deadline_seconds(&self) -> Option<u64> {
        self.deadline_seconds
    }

    /// The declared response-size cap in bytes, or `None` to use the reader's own recommended
    /// default.
    #[inline]
    pub const fn max_response_bytes(&self) -> Option<u64> {
        self.max_response_bytes
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod description_relations_tests;

#[cfg(test)]
mod precedence_tests;

#[cfg(test)]
mod bound_tests;
