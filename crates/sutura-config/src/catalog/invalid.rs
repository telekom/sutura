use super::{
    DataHubPlatform, InvalidDataHubPlatform, InvalidDefinitionsByteBound, InvalidDomainUrn, InvalidEntropyCatalog,
    InvalidEnvironmentToken, InvalidFoundryCatalog, InvalidPlatformInstanceKey, InvalidPlatformScope, InvalidRdbmsCatalog,
    InvalidTagUrn, PlatformInstanceKey, SourceName,
};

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
    /// A `DataHub` audience declaration is invalid.
    #[error("`catalogs.{name}.audience` is not usable")]
    InvalidAudience {
        name: SourceName,
        #[source]
        cause: crate::audience::InvalidCatalogAudience,
    },
    /// A catalog of another kind wrote an rdbms-only key - a key nothing would read, which is a
    /// configuration nobody can see, so it is refused the way `deny_unknown_fields` refuses one.
    #[error("`catalogs.{name}.{key}` is read only when `kind` is `rdbms` - remove it, or write `kind: rdbms`")]
    RdbmsKeyOnOtherKind { name: SourceName, key: &'static str },
    /// A catalog wrote a key its kind never reads - a reader key on a kind that opens no service, or
    /// `metric_property` on a kind with no metric document - so it would sit in the file doing nothing.
    #[error("`catalogs.{name}.{key}` is not read when `kind` is `{kind}` - remove it")]
    KeyNotReadByKind {
        name: SourceName,
        key: &'static str,
        kind: &'static str,
    },
    /// A reader's `token_file` is a relative path, which resolves against the process working
    /// directory - a different file on every host.
    #[error("`catalogs.{name}.token_file` is `{path}`, which is not an absolute path")]
    RelativeTokenFile { name: SourceName, path: String },
    /// A catalog of another kind wrote the `DataHub` audience key.
    #[error("`catalogs.{name}.audience` is read only when `kind` is `datahub`, `rdbms` or `entropy`")]
    AudienceOnOtherKind { name: SourceName },
    /// A `catalog.kind: foundry` entry's own keys are not usable.
    #[error("`catalogs.{name}` is `kind: foundry` and is not usable")]
    Foundry {
        name: SourceName,
        #[source]
        cause: InvalidFoundryCatalog,
    },
    /// A catalog of another kind wrote the `foundry:` block, which nothing would read.
    #[error("`catalogs.{name}.foundry` is read only when `kind` is `foundry` - remove it, or write `kind: foundry`")]
    FoundryOnOtherKind { name: SourceName },
    /// A `catalog.kind: datahub` entry maps a platform to a source nobody declared under `sources:`.
    #[error("`catalogs.{name}.platforms.{platform}` names source `{source_alias}`, which `sources:` does not declare")]
    UnknownPlatformSource {
        name: SourceName,
        platform: DataHubPlatform,
        source_alias: String,
    },
    /// A discovery-only `DataHub` catalog also declared a source binding.
    #[error("`catalogs.{name}` is metadata_only and cannot declare platforms or platform_instances")]
    MetadataOnlyWithBindings { name: SourceName },
    #[error("`catalogs.{name}.platform_scope` {cause}")]
    InvalidPlatformScope {
        name: SourceName,
        #[source]
        cause: InvalidPlatformScope,
    },
    #[error("`catalogs.{name}.database_sources` is empty, malformed, or names an undeclared source: {written}")]
    InvalidDatabaseSource { name: SourceName, written: String },
    #[error("`catalogs.{name}.database_sources` is read only when `kind` is `datahub`")]
    DatabaseSourcesOnOtherKind { name: SourceName },
    /// A catalog of another kind wrote the DataHub-only `metadata_only` key.
    #[error("`catalogs.{name}.metadata_only` is read only when `kind` is `datahub`")]
    MetadataOnlyOnOtherKind { name: SourceName },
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
    /// A `catalog.kind: entropy` entry's own keys are not usable.
    #[error("`catalogs.{name}` is `kind: entropy` and is not usable")]
    Entropy {
        name: SourceName,
        #[source]
        cause: InvalidEntropyCatalog,
    },
    /// A catalog of another kind wrote an entropy-only key, a key nothing would read.
    #[error("`catalogs.{name}.{key}` is read only when `kind` is `entropy` - remove it, or write `kind: entropy`")]
    EntropyKeyOnOtherKind { name: SourceName, key: &'static str },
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
    #[error("`catalogs.{name}.platform_instances.{platform}` writes an instance twice, as {first:?} and {second:?} - keep one")]
    DuplicatePlatformInstance {
        name: SourceName,
        platform: DataHubPlatform,
        // `first`/`second` are the two written tokens, not `PlatformInstanceKey::parse(first)`
        // boxed up - that parse is redundant (it always equals `first` once trimmed) and the
        // typed key never reaches the message, so there is nothing here to box.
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
    /// A catalog of another kind wrote a datahub-only scope, search or lineage key - a key nothing would read.
    #[error("`catalogs.{name}.{key}` is read only when `kind` is `datahub` - remove it, or write `kind: datahub`")]
    ScopeFilterOnOtherKind { name: SourceName, key: &'static str },
    /// A catalog of another kind wrote a datahub-only facet or structured-property key - a key nothing would read.
    #[error("`catalogs.{name}.{key}` is read only when `kind` is `datahub` - remove it, or write `kind: datahub`")]
    FacetKeyOnOtherKind { name: SourceName, key: &'static str },
    /// An `environments`/`exclude_environments` entry cannot be an `<env>` token.
    #[error("`catalogs.{name}.{key}` has the value `{written}`, which is not an `<env>` token: {cause}")]
    InvalidEnvironmentToken {
        name: SourceName,
        key: &'static str,
        written: String,
        #[source]
        cause: InvalidEnvironmentToken,
    },
    /// A `domains`/`exclude_domains` entry cannot be a domain urn.
    #[error("`catalogs.{name}.{key}` has the value `{written}`, which is not a domain urn: {cause}")]
    InvalidDomainFilter {
        name: SourceName,
        key: &'static str,
        written: String,
        #[source]
        cause: InvalidDomainUrn,
    },
    /// A `tags`/`exclude_tags` entry cannot be a tag urn.
    #[error("`catalogs.{name}.{key}` has the value `{written}`, which is not a tag urn: {cause}")]
    InvalidTagFilter {
        name: SourceName,
        key: &'static str,
        written: String,
        #[source]
        cause: InvalidTagUrn,
    },
    #[error("`catalogs.{name}.owners` is not usable: {reason}")]
    InvalidOwners { name: SourceName, reason: String },
    #[error("`catalogs.{name}.{key}` is not usable: {reason}")]
    InvalidStructuredProperties {
        name: SourceName,
        key: &'static str,
        reason: String,
    },
    #[error("`catalogs.{name}.max_view_definition_bytes` is not usable: {cause}")]
    InvalidViewDefinitionCap {
        name: SourceName,
        #[source]
        cause: sutura_domain::catalog::InvalidViewDefinitionCap,
    },
    #[error("`catalogs.{name}.offenders_per_reason` is not usable: {cause}")]
    InvalidOffenderLimit {
        name: SourceName,
        #[source]
        cause: sutura_domain::pinned::InvalidOffenderLimit,
    },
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
