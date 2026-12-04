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
use sutura_domain::catalog::{DefinitionsByteBound, InvalidDefinitionsByteBound};
use sutura_domain::model::SourceName;
use sutura_domain::pinned::DefinitionVersion;

pub mod domain_tag;
pub mod environment;
pub mod rdbms;
pub use crate::catalog::domain_tag::{DomainUrn, InvalidDomainUrn, InvalidTagUrn, TagUrn};
pub use crate::catalog::environment::{EnvironmentToken, InvalidEnvironmentToken};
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
pub(crate) use rdbms::RawColumnRule;
pub use sutura_domain::catalog::{DataHubPlatform, InvalidDataHubPlatform, InvalidPlatformInstanceKey, PlatformInstanceKey};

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
    /// EXPERIMENTAL: an HTTP metadata API that a pinned `OpenAPI` document and a mapping file in
    /// `dir` describe, decided by `sutura-catalog-openapi` over its `AnswerReader` port.
    ///
    /// **Openable behind `sutura-cli`'s default-off `openapi` feature; a build without it refuses
    /// this kind by name**, the stand [`Self::Openmetadata`] makes. It takes the same reader fields.
    OpenApi,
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
        "openapi",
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
            "openapi" => Ok(Self::OpenApi),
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
            Self::OpenApi => "openapi",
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
            Self::Datahub | Self::Openmetadata | Self::Cube => CatalogPrecedence::new(40),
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogSettings {
    name: SourceName,
    kind: CatalogKind,
    dir: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    version: DefinitionVersion,
    /// `catalog.kind: datahub` only - see [`Self::with_datahub_reader`]. `None` for every other
    /// kind, and for a `datahub` entry before that step runs.
    endpoint: Option<String>,
    /// `catalog.kind: datahub` only - the settings-declared file a composition root reads the
    /// personal access token from at boot. Never the token itself.
    token_file: Option<PathBuf>,
    /// `catalog.kind: datahub` only - the deployment-chosen structured property name.
    metric_property: Option<String>,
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
    /// `catalog.kind: datahub` only - `github.com/telekom/sutura#2144`. An allow-list of
    /// `urn:li:domain:...` urns. The shape exists for `#2148`, which pushes it into the reader's
    /// server-side search `query=` param; at this head a non-empty value is refused outright
    /// (see [`InvalidCatalogSettings::DatahubSearchFiltersNotYetSupported`]), so it is never
    /// applied, server-side or otherwise.
    domains: Vec<DomainUrn>,
    /// `catalog.kind: datahub` only - the deny-list counterpart to [`Self::domains`].
    exclude_domains: Vec<DomainUrn>,
    /// `catalog.kind: datahub` only - `github.com/telekom/sutura#2144`. An allow-list of
    /// `urn:li:tag:...` urns, the same shape as [`Self::domains`].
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
    /// `github.com/telekom/sutura#2127` - every kind, not one mixed pair alone: which contributor
    /// wins a same-entity collision in a mixed-kind deployment. [`Self::parse_optional`] fills
    /// [`CatalogKind::default_precedence`] for the entry's kind; [`Self::with_precedence`]
    /// overrides it when `catalogs[].precedence` is written.
    precedence: CatalogPrecedence,
}

/// Why a catalog configuration is not usable.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidCatalogSettings {
    /// A required path was empty, which would resolve to the process working directory - a different
    /// directory on every host, and never the one the operator meant.
    #[error("{name} is empty - write the directory, not nothing")]
    EmptyPath { name: &'static str },
    /// No catalog was declared, so there is nothing to serve.
    #[error("no catalog is declared - a deployment serves at least one")]
    EmptyCatalog,
    /// Two catalogs share one declared name, so the contribution manifest could not tell them apart.
    #[error("{name} declares more than one catalog")]
    DuplicateName { name: SourceName },
    /// A `catalog.kind: datahub` entry did not declare a field only that kind needs.
    #[error("catalog.{field} is required when catalog.kind is datahub, and is empty or absent")]
    MissingForDatahub { field: &'static str },
    /// `catalogs[].endpoint` carries an `@`. A catalog endpoint is `scheme://host[:port]`, so an
    /// `@` is userinfo however the URL parser splits it - refused here, before the startup log
    /// prints the resolved settings, and never quoted back.
    #[error("catalogs.{name}.endpoint carries an `@` - credentials in the URL are refused, declare token_file")]
    CredentialsInEndpoint { name: SourceName },
    /// A `catalog.kind: openmetadata`, `cube` or `openapi` entry did not declare a field its reader
    /// needs.
    #[error("catalog.{field} is required when catalog.kind is {kind}, and is empty or absent")]
    MissingForReader { kind: &'static str, field: &'static str },
    /// `catalogs[].refresh_seconds: 0` - `github.com/telekom/sutura#975`. Zero re-reads on every
    /// tick of whatever drives it, which is not a refresh interval; absent is the default
    /// interval, not "never".
    #[error("catalogs.{name}.refresh_seconds is 0 - remove the key for the default, or write a positive interval")]
    ZeroRefresh { name: SourceName },
    /// `catalogs[].max_definitions_bytes` - `github.com/telekom/sutura#2071` - is `0` or above
    /// [`sutura_domain::catalog::DEFINITIONS_BYTES_CEILING`].
    #[error("catalogs.{name}.max_definitions_bytes is not usable: {cause}")]
    InvalidDefinitionsBound {
        name: SourceName,
        #[source]
        cause: InvalidDefinitionsByteBound,
    },
    /// A `catalog.kind: rdbms` entry's own keys are not usable.
    #[error("`catalogs.{name}` is `kind: rdbms` and is not usable")]
    Rdbms {
        name: SourceName,
        #[source]
        cause: InvalidRdbmsCatalog,
    },
    /// A catalog of another kind wrote an rdbms-only key - a key nothing would read, which is a
    /// configuration nobody can see, so it is refused the way `deny_unknown_fields` refuses one.
    #[error("`catalogs.{name}.{key}` is read only when `kind` is `rdbms` - remove it, or write `kind: rdbms`")]
    RdbmsKeyOnOtherKind { name: SourceName, key: &'static str },
    /// A `catalog.kind: datahub` entry maps a platform to a source nobody declared under `sources:`.
    #[error("`catalogs.{name}.platforms.{platform}` names source `{source_alias}`, which `sources:` does not declare")]
    UnknownPlatformSource {
        name: SourceName,
        platform: DataHubPlatform,
        source_alias: String,
    },
    /// A `platforms:` key that is no platform name.
    #[error("`catalogs.{name}.platforms` has the key `{platform}`, which is not a platform name: {cause}")]
    InvalidPlatform {
        name: SourceName,
        platform: String,
        #[source]
        cause: InvalidDataHubPlatform,
    },
    /// Two `platforms:` keys that read as one platform once trimmed, so the second would silently replace
    /// the first.
    #[error("`catalogs.{name}.platforms` writes the platform `{platform}` twice, as {first:?} and {second:?} - keep one")]
    DuplicatePlatform {
        name: SourceName,
        platform: DataHubPlatform,
        first: String,
        second: String,
    },
    /// `platforms` was written with no entry, which would read as the default and so declares nothing.
    #[error("`catalogs.{name}.platforms` is empty - remove the key for the default, or map a platform to a source")]
    EmptyPlatforms { name: SourceName },
    /// A platform was written with no source.
    #[error("`catalogs.{name}.platforms.{platform}` names no source - write a declared `sources:` alias")]
    PlatformWithoutSource { name: SourceName, platform: DataHubPlatform },
    /// A catalog of another kind wrote `platforms`, a key nothing would read.
    #[error("`catalogs.{name}.platforms` is read only when `kind` is `datahub` - remove it, or write `kind: datahub`")]
    PlatformsOnOtherKind { name: SourceName },
    /// A `catalog.kind: datahub` entry maps a platform instance to a source nobody declared under
    /// `sources:` - `#2141`/`#2146`.
    #[error(
        "`catalogs.{name}.platform_instances.{platform}.{instance}` names source `{source_alias}`, which `sources:` does not declare"
    )]
    UnknownPlatformInstanceSource {
        name: SourceName,
        platform: DataHubPlatform,
        instance: PlatformInstanceKey,
        source_alias: String,
    },
    /// `platform_instances` was written with no entry, which would read as the default and so
    /// declares nothing.
    #[error(
        "`catalogs.{name}.platform_instances` is empty - remove the key for the default, or map a platform's instance to a source"
    )]
    EmptyPlatformInstances { name: SourceName },
    /// A `platform_instances.{platform}` entry was written with no instance, which would read as
    /// the default and so declares nothing.
    #[error(
        "`catalogs.{name}.platform_instances.{platform}` is empty - remove the key for the default, or map an instance to a source"
    )]
    EmptyPlatformInstanceMap { name: SourceName, platform: DataHubPlatform },
    /// A `platform_instances` outer key cannot be parsed as a [`DataHubPlatform`].
    #[error("`catalogs.{name}.platform_instances` has the key `{written}`, which is not a platform: {cause}")]
    InvalidPlatformInstancePlatform {
        name: SourceName,
        written: String,
        #[source]
        cause: InvalidDataHubPlatform,
    },
    /// A `platform_instances.{platform}` key cannot be an instance token - not just blank: a `.`
    /// or an unsafe character is refused too, and the key and the reason are both reported rather
    /// than folded into one generic "blank" message.
    #[error("`catalogs.{name}.platform_instances.{platform}` has the key `{written}`, which is not an instance token: {cause}")]
    InvalidPlatformInstanceKey {
        name: SourceName,
        platform: DataHubPlatform,
        written: String,
        #[source]
        cause: InvalidPlatformInstanceKey,
    },
    /// An instance was written with no source.
    #[error("`catalogs.{name}.platform_instances.{platform}.{instance}` names no source - write a declared `sources:` alias")]
    PlatformInstanceWithoutSource {
        name: SourceName,
        platform: DataHubPlatform,
        instance: PlatformInstanceKey,
    },
    /// Two `platform_instances.{platform}` keys parse to the same [`PlatformInstanceKey`] once
    /// trimmed, so the second would silently replace the first.
    #[error(
        "`catalogs.{name}.platform_instances.{platform}` writes the instance `{instance}` twice, as {first:?} and {second:?} - keep one"
    )]
    DuplicatePlatformInstance {
        name: SourceName,
        platform: DataHubPlatform,
        // Boxed: this is the variant that tips `InvalidCatalogSettings` over the
        // `clippy::result_large_err` threshold it is embedded under three levels up
        // (`SettingsError` -> `SettingsLoadError` -> `OperatorSettingsError`) - `first`/`second`
        // stay typed `String`s per review, so the indirection goes on the one field that is not
        // also load-bearing for the `{first:?}`/`{second:?}` message.
        instance: Box<PlatformInstanceKey>,
        first: String,
        second: String,
    },
    /// Two `platform_instances` outer keys parse to the same [`DataHubPlatform`] once trimmed, so
    /// the second would silently replace the first.
    #[error(
        "`catalogs.{name}.platform_instances` writes the platform `{platform}` twice, as {first:?} and {second:?} - keep one"
    )]
    DuplicatePlatformInstancePlatform {
        name: SourceName,
        platform: DataHubPlatform,
        first: String,
        second: String,
    },
    /// A catalog of another kind wrote `platform_instances`, a key nothing would read.
    #[error("`catalogs.{name}.platform_instances` is read only when `kind` is `datahub` - remove it, or write `kind: datahub`")]
    PlatformInstancesOnOtherKind { name: SourceName },
    /// A catalog of another kind wrote `strict`, a key nothing would read.
    #[error("`catalogs.{name}.strict` is read only when `kind` is `datahub` - remove it, or write `kind: datahub`")]
    StrictOnOtherKind { name: SourceName },
    /// A catalog of another kind wrote a datahub-only scope filter key (`environments`,
    /// `exclude_environments`, `urn_prefixes` or `exclude_urn_prefixes`) - a key nothing would read.
    #[error("`catalogs.{name}.{key}` is read only when `kind` is `datahub` - remove it, or write `kind: datahub`")]
    ScopeFilterOnOtherKind { name: SourceName, key: &'static str },
    /// An `environments`/`exclude_environments` entry cannot be an `<env>` token.
    #[error("`catalogs.{name}.{key}` has the value `{written}`, which is not an `<env>` token: {cause}")]
    InvalidEnvironmentToken {
        name: SourceName,
        key: &'static str,
        written: String,
        #[source]
        cause: InvalidEnvironmentToken,
    },
    /// A `datahub` entry wrote a search filter (`domains`, `exclude_domains`, `tags` or
    /// `exclude_tags`) - `#2148` builds the server-side query that would read it.
    #[error("`catalogs.{name}.{key}` is not yet read - remove it until `github.com/telekom/sutura#2148` lands")]
    DatahubSearchFiltersNotYetSupported { name: SourceName, key: &'static str },
    /// `catalogs[].precedence` was overridden on a deployment where every declared catalog shares
    /// one `kind` - `github.com/telekom/sutura#2127`. Precedence resolves a collision between two
    /// *different* kinds; with only one kind declared there is nothing for it to resolve, and a
    /// written weight would silently do nothing, which is the one thing a configuration key must
    /// never do.
    #[error(
        "`catalogs.{name}.precedence` is set, but every declared catalog is `kind: {kind}` - precedence only resolves a \
         collision between catalogs of different kinds, remove the key or declare a second kind"
    )]
    PrecedenceOnSingleKind { name: SourceName, kind: &'static str },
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
        if kind != CatalogKind::Rdbms {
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
            platforms: BTreeMap::new(),
            platform_instances: BTreeMap::new(),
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
            precedence: kind.default_precedence(),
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

    /// Adds the `catalog.kind: datahub`-only platform-to-instance-to-source map - `#2141`/`#2146`.
    /// `parse_catalogs` has already checked that every value names a declared source.
    #[must_use]
    pub fn with_datahub_platform_instances(mut self, platform_instances: PlatformInstances) -> Self {
        self.platform_instances = platform_instances;
        self
    }

    /// The declared platform-to-instance-to-source map; empty means no dataset is expected to
    /// carry a platform-instance segment.
    #[inline]
    pub const fn platform_instances(&self) -> &PlatformInstances {
        &self.platform_instances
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
    /// empty list is the same as absent (no restriction on that axis), so there is nothing here
    /// for `InvalidCatalogSettings` to refuse.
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
    /// [`Self::with_datahub_scope_filters`], and kept as a separate method (rather than widening
    /// that one to eight parameters) to stay under clippy's `too_many_arguments`. Shaped for the
    /// server-side search query `#2148` builds; nothing reads these values yet at this head.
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

    /// The `urn:li:domain:...` allow-list, shaped for the server-side search query `#2148`
    /// builds; empty means every domain loads. Nothing reads this value yet at this head.
    #[inline]
    pub fn domains(&self) -> &[DomainUrn] {
        &self.domains
    }

    /// The domain deny-list counterpart to [`Self::domains`].
    #[inline]
    pub fn exclude_domains(&self) -> &[DomainUrn] {
        &self.exclude_domains
    }

    /// The `urn:li:tag:...` allow-list, shaped for the server-side search query `#2148` builds;
    /// empty means every tag loads (and every dataset, since tags are an intersection filter).
    /// Nothing reads this value yet at this head.
    #[inline]
    pub fn tags(&self) -> &[TagUrn] {
        &self.tags
    }

    /// The tag deny-list counterpart to [`Self::tags`].
    #[inline]
    pub fn exclude_tags(&self) -> &[TagUrn] {
        &self.exclude_tags
    }

    /// Adds the two `catalog.kind: datahub`-only bounds, when the deployment declared either.
    ///
    /// **Infallible, unlike [`Self::with_datahub_reader`], because `None` is a valid value here
    /// rather than a missing required one** - it selects the reader's own recommended default
    /// (`sutura_catalog_datahub::http::{DEFAULT_TIMEOUT_SECONDS, DEFAULT_MAX_RESPONSE_BYTES}`),
    /// which this crate does not depend on that adapter crate to name. The composition root is
    /// where a declared zero is refused - `sutura_catalog_datahub::http::ReadBounds::parse` is the
    /// single owner of that range. This used to cite `BytesBilledCeiling::parse` as the same split
    /// for `BigQuery`'s ceiling; that type is deleted and its range is now owned by nobody, so the
    /// `DataHub` bounds are the only live example of the split.
    #[must_use]
    pub const fn with_datahub_bounds(mut self, deadline_seconds: Option<u64>, max_response_bytes: Option<u64>) -> Self {
        self.deadline_seconds = deadline_seconds;
        self.max_response_bytes = max_response_bytes;
        self
    }

    /// Adds the two reader fields of a `catalog.kind: openmetadata`, `cube` or `openapi` entry.
    ///
    /// A separate step rather than two more parameters on [`Self::parse`], for the same reason
    /// [`Self::with_datahub_reader`] is one: `parse_catalogs` calls it only when `kind` parsed as
    /// [`CatalogKind::Openmetadata`], [`CatalogKind::Cube`] or [`CatalogKind::OpenApi`], so every other kind is unaffected by fields only a reader over
    /// a real deployment needs.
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

    /// Adds the two read bounds of a `catalog.kind: openmetadata` or `cube` entry, when the deployment declared either.
    ///
    /// **Infallible, unlike [`Self::with_http_reader`], because `None` is a valid value
    /// here rather than a missing required one** - it selects the reader's own recommended default
    /// (`sutura_catalog_openmetadata::http::{DEFAULT_TIMEOUT_SECONDS, DEFAULT_MAX_RESPONSE_BYTES}`).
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

    /// The declared catalog directory. Required for every kind except `rdbms`.
    #[inline]
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// The declared data directory. Required for every kind except `rdbms`.
    #[inline]
    pub fn data_dir(&self) -> Option<&Path> {
        self.data_dir.as_deref()
    }

    #[inline]
    pub const fn version(&self) -> &DefinitionVersion {
        &self.version
    }
    /// The declared `DataHub` endpoint, once [`Self::with_datahub_reader`] has run.
    #[inline]
    pub fn endpoint(&self) -> Option<&str> {
        self.endpoint.as_deref()
    }

    /// The declared personal-access-token file, once [`Self::with_datahub_reader`] has run.
    #[inline]
    pub fn token_file(&self) -> Option<&Path> {
        self.token_file.as_deref()
    }

    /// The deployment-chosen structured property name, once [`Self::with_datahub_reader`] has run.
    #[inline]
    pub fn metric_property(&self) -> Option<&str> {
        self.metric_property.as_deref()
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

/// The catalogs a deployment declares, in declaration order.
///
/// **A non-empty, ordered collection, and the empty member is unrepresentable.** Composition -
/// the point of having N - is the metadata assembler in `sutura-app`; this type is the declared
/// configuration it is handed. Order is declaration order, which is content order: the contribution
/// manifest is a `BTreeMap` keyed on each entry's [`CatalogSettings::name`], so this ordering is
/// what a reviewer reads and manifest determinism does not depend on it surviving a rename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalogs {
    entries: Vec<CatalogSettings>,
}

impl Catalogs {
    /// Reads the declared catalogs, refusing an empty list and any duplicated name.
    pub fn parse(entries: Vec<CatalogSettings>) -> Result<Self, InvalidCatalogSettings> {
        if entries.is_empty() {
            return Err(InvalidCatalogSettings::EmptyCatalog);
        }
        let mut seen = std::collections::BTreeSet::new();
        for entry in &entries {
            if !seen.insert(&entry.name) {
                return Err(InvalidCatalogSettings::DuplicateName {
                    name: entry.name.clone(),
                });
            }
        }
        if let Some(first) = entries.first() {
            rdbms::descriptions::check_references(&entries).map_err(|cause| InvalidCatalogSettings::Rdbms {
                name: first.name().clone(),
                cause,
            })?;
            let first_kind = first.kind();
            if entries.iter().all(|entry| entry.kind() == first_kind)
                && let Some(overridden) = entries
                    .iter()
                    .find(|entry| entry.precedence() != first_kind.default_precedence())
            {
                return Err(InvalidCatalogSettings::PrecedenceOnSingleKind {
                    name: overridden.name().clone(),
                    kind: first_kind.as_str(),
                });
            }
        }
        Ok(Self { entries })
    }

    /// The serving contributors, excluding only names explicitly referenced for prose.
    /// References stay resolved against the original registry when readers are opened.
    pub fn structural_catalogs(&self) -> Result<Self, InvalidCatalogSettings> {
        let referenced: std::collections::BTreeSet<_> = self
            .entries
            .iter()
            .filter_map(CatalogSettings::rdbms)
            .flat_map(rdbms::RdbmsSettings::descriptions_from)
            .filter_map(|source| match source {
                rdbms::DescriptionSource::Catalog(name) => Some(name),
                rdbms::DescriptionSource::Table(_) => None,
            })
            .collect();
        let entries: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| !referenced.contains(entry.name()))
            .cloned()
            .collect();
        if entries.is_empty() {
            return Err(InvalidCatalogSettings::EmptyCatalog);
        }
        Ok(Self { entries })
    }

    /// Every catalog, in declaration order.
    pub fn each(&self) -> impl Iterator<Item = &CatalogSettings> {
        self.entries.iter()
    }

    /// How many catalogs are declared.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.entries.len()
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
