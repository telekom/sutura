//! Parsing the `catalogs:` list into typed `CatalogSettings`. It is a separate file from
//! `settings.rs` under the unexemptable 1000-line cap that cargo xtask max-lines enforces
//! (`xtask/src/max_lines.rs`), so neither file can grow back over it by adding catalog logic.
//! The function it holds is the only catalog logic the settings module owns - the types it builds
//! live in `crate::catalog`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use sutura_domain::model::SourceName;
use sutura_domain::pinned::DefinitionVersion;

use crate::catalog::{
    CatalogKind, CatalogSettings, Catalogs, DataHubPlatform, DatabaseSources, DomainUrn, EntropySettings, EnvironmentToken,
    FacetPolicy, FoundrySettings, InvalidCatalogSettings, InvalidPlatformScope, PlatformInstanceKey, PlatformInstances,
    PlatformScope, RdbmsSettings, TagUrn,
};
use crate::raw::{RawCatalog, RawSettings};
use crate::sources::SourceRegistry;

use super::SettingsError;

/// Reads every declared catalog into a typed [`Catalogs`], in declaration order.
///
/// `name` and `kind` are required here for the same reason a source's alias is: the contribution
/// manifest keys on the name and the composition root dispatches the kind, so an entry that omits
/// either is a declaration that cannot be opened. `kind` is parsed as a closed set; an absent one
/// was already defaulted by the raw shape. `sources` is the parsed registry an rdbms entry's
/// `source_alias` must name.
pub(super) fn parse_catalogs(raw: &RawSettings, sources: &SourceRegistry) -> Result<Catalogs, SettingsError> {
    let mut entries = Vec::with_capacity(raw.catalogs.len());
    for raw_catalog in &raw.catalogs {
        let name = SourceName::parse(&raw_catalog.name).map_err(|cause| SettingsError::CatalogName {
            written: raw_catalog.name.clone(),
            cause,
        })?;
        let kind = CatalogKind::parse(&raw_catalog.kind).map_err(|cause| SettingsError::CatalogKind {
            catalog: raw_catalog.name.clone(),
            cause,
        })?;
        let version = DefinitionVersion::parse(&raw_catalog.version).map_err(|cause| SettingsError::Version {
            catalog: raw_catalog.name.clone(),
            cause,
        })?;
        let settings = CatalogSettings::parse_optional(
            name,
            kind,
            raw_catalog.dir.as_deref().map(PathBuf::from),
            raw_catalog.data_dir.as_deref().map(PathBuf::from),
            version,
        )
        .map_err(|cause| SettingsError::Catalog { cause })?;
        // `datahub`, `openmetadata` and `rdbms` add their own fields in a separate step so every
        // other kind never has to carry them, and every kind but `rdbms` refuses an rdbms key it
        // would read past. `CatalogKind::parse` already refused any other word, so this match is
        // exhaustive over what `kind` can be at this point.
        if kind != CatalogKind::Rdbms {
            refuse_rdbms_keys(&settings, raw_catalog)?;
        }
        if kind != CatalogKind::Entropy {
            refuse_entropy_keys(&settings, raw_catalog)?;
        }
        refuse_reader_keys(&settings, raw_catalog, kind)?;
        if !matches!(kind, CatalogKind::Rdbms | CatalogKind::Datahub | CatalogKind::Entropy) && raw_catalog.audience.is_some() {
            return Err(SettingsError::Catalog {
                cause: InvalidCatalogSettings::AudienceOnOtherKind {
                    name: settings.name().clone(),
                },
            });
        }
        if kind != CatalogKind::Foundry && raw_catalog.foundry.is_some() {
            return Err(SettingsError::Catalog {
                cause: InvalidCatalogSettings::FoundryOnOtherKind {
                    name: settings.name().clone(),
                },
            });
        }
        if kind != CatalogKind::Datahub && raw_catalog.platforms.is_some() {
            return Err(SettingsError::Catalog {
                cause: InvalidCatalogSettings::PlatformsOnOtherKind {
                    name: settings.name().clone(),
                },
            });
        }
        if kind != CatalogKind::Datahub && raw_catalog.platform_instances.is_some() {
            return Err(SettingsError::Catalog {
                cause: InvalidCatalogSettings::PlatformInstancesOnOtherKind {
                    name: settings.name().clone(),
                },
            });
        }
        if kind != CatalogKind::Datahub && raw_catalog.metadata_only {
            return Err(SettingsError::Catalog {
                cause: InvalidCatalogSettings::MetadataOnlyOnOtherKind {
                    name: settings.name().clone(),
                },
            });
        }
        if kind != CatalogKind::Datahub && raw_catalog.platform_scope.is_some() {
            return Err(SettingsError::Catalog {
                cause: InvalidCatalogSettings::InvalidPlatformScope {
                    name: settings.name().clone(),
                    cause: InvalidPlatformScope::OnOtherKind,
                },
            });
        }
        if kind != CatalogKind::Datahub && raw_catalog.database_sources.is_some() {
            return Err(SettingsError::Catalog {
                cause: InvalidCatalogSettings::DatabaseSourcesOnOtherKind {
                    name: settings.name().clone(),
                },
            });
        }
        if kind != CatalogKind::Datahub && raw_catalog.strict.is_some() {
            return Err(SettingsError::Catalog {
                cause: InvalidCatalogSettings::StrictOnOtherKind {
                    name: settings.name().clone(),
                },
            });
        }
        if kind != CatalogKind::Datahub {
            refuse_datahub_only_keys(&settings, raw_catalog)?;
        }
        let settings =
            match kind {
                CatalogKind::Markdown | CatalogKind::Okf | CatalogKind::DataContract => settings,
                CatalogKind::Rdbms => {
                    let rdbms =
                        RdbmsSettings::parse(settings.name(), raw_catalog, sources).map_err(|cause| SettingsError::Catalog {
                            cause: InvalidCatalogSettings::Rdbms {
                                name: settings.name().clone(),
                                cause,
                            },
                        })?;
                    settings.with_rdbms(rdbms)
                }
                CatalogKind::Datahub => datahub_settings(settings, raw_catalog, sources)?,
                CatalogKind::Openmetadata | CatalogKind::Cube | CatalogKind::OpenApi => {
                    let endpoint = raw_catalog.endpoint.clone().unwrap_or_default();
                    let token_file = token_file_path(settings.name(), raw_catalog)?;
                    settings
                        .with_http_reader(endpoint, token_file)
                        .map_err(|cause| SettingsError::Catalog { cause })?
                        .with_read_bounds(raw_catalog.deadline_seconds, raw_catalog.max_response_bytes)
                }
                CatalogKind::Entropy => {
                    let refuse = |cause| SettingsError::Catalog {
                        cause: InvalidCatalogSettings::Entropy {
                            name: settings.name().clone(),
                            cause,
                        },
                    };
                    let entropy = EntropySettings::parse(raw_catalog, sources).map_err(refuse)?;
                    let endpoint = raw_catalog.endpoint.clone().unwrap_or_default();
                    let metric_property = raw_catalog.metric_property.clone().unwrap_or_default();
                    let audience = parse_catalog_audience(settings.name(), raw_catalog)?;
                    settings
                        .with_entropy(endpoint, metric_property, entropy)
                        .map_err(|cause| SettingsError::Catalog { cause })?
                        .with_read_bounds(raw_catalog.deadline_seconds, raw_catalog.max_response_bytes)
                        .with_datahub_audience(audience)
                }
                CatalogKind::Foundry => {
                    let foundry = FoundrySettings::parse(raw_catalog.foundry.as_ref(), raw_catalog.token_file.as_deref())
                        .map_err(|cause| SettingsError::Catalog {
                            cause: InvalidCatalogSettings::Foundry {
                                name: settings.name().clone(),
                                cause,
                            },
                        })?;
                    settings
                        .with_foundry(raw_catalog.endpoint.clone().unwrap_or_default(), foundry)
                        .map_err(|cause| SettingsError::Catalog { cause })?
                        .with_read_bounds(raw_catalog.deadline_seconds, raw_catalog.max_response_bytes)
                }
            };
        // Every kind, not `datahub` alone - `#975`. Applied after the kind-specific step above so
        // a `datahub` entry's own refusal (an unusable endpoint, say) is reported first; a zero
        // interval is refused either way.
        let settings = settings
            .with_refresh_seconds(Some(raw_catalog.refresh_seconds))
            .map_err(|cause| SettingsError::Catalog { cause })?;
        // Every kind, not `rdbms` alone - `#2071`.
        let settings = settings
            .with_max_definitions_bytes(raw_catalog.max_definitions_bytes)
            .map_err(|cause| SettingsError::Catalog { cause })?;
        // Every kind, not one mixed pair alone - `#2127`. Infallible: every `u32` is a usable
        // weight, so there is nothing here for `SettingsError` to refuse.
        let settings = settings.with_precedence(raw_catalog.precedence);
        entries.push(settings);
    }
    Catalogs::parse(entries).map_err(|cause| SettingsError::Catalog { cause })
}

/// The `datahub` arm of [`parse_catalogs`]: its bindings, its reader bounds and its scope filters.
fn datahub_settings(
    settings: CatalogSettings,
    raw_catalog: &RawCatalog,
    sources: &SourceRegistry,
) -> Result<CatalogSettings, SettingsError> {
    if raw_catalog.metadata_only && (raw_catalog.platforms.is_some() || raw_catalog.platform_instances.is_some()) {
        return Err(SettingsError::Catalog {
            cause: InvalidCatalogSettings::MetadataOnlyWithBindings {
                name: settings.name().clone(),
            },
        });
    }
    let endpoint = raw_catalog.endpoint.clone().unwrap_or_default();
    let token_file = token_file_path(settings.name(), raw_catalog)?;
    let metric_property = raw_catalog.metric_property.clone().unwrap_or_default();
    let platforms = parse_platforms(settings.name(), raw_catalog, sources)?;
    let platform_instances = parse_platform_instances(settings.name(), raw_catalog, sources)?;
    let platform_scope = parse_platform_scope(settings.name(), raw_catalog)?;
    let database_sources = parse_database_sources(settings.name(), raw_catalog, sources)?;
    let source_identifier_dialects = sources
        .each()
        .map(|(alias, source)| (alias.clone(), datahub_identifier_dialect(source.kind())))
        .collect();
    let environments = parse_environment_tokens(settings.name(), "environments", raw_catalog.environments.as_deref())?;
    let exclude_environments = parse_environment_tokens(
        settings.name(),
        "exclude_environments",
        raw_catalog.exclude_environments.as_deref(),
    )?;
    let domains = parse_domain_urns(settings.name(), "domains", raw_catalog.domains.as_deref())?;
    let exclude_domains = parse_domain_urns(settings.name(), "exclude_domains", raw_catalog.exclude_domains.as_deref())?;
    let tags = parse_tag_urns(settings.name(), "tags", raw_catalog.tags.as_deref())?;
    let exclude_tags = parse_tag_urns(settings.name(), "exclude_tags", raw_catalog.exclude_tags.as_deref())?;
    let owners = parse_owner_policy(settings.name(), raw_catalog.owners.as_deref())?;
    let structured_properties = parse_structured_properties(settings.name(), raw_catalog)?;
    for (key, property) in [
        ("data_contract_property", &raw_catalog.data_contract_property),
        ("answer_label_property", &raw_catalog.answer_label_property),
    ] {
        if property.as_ref().is_some_and(|property| property.as_str().contains(' ')) {
            return Err(SettingsError::Catalog {
                cause: InvalidCatalogSettings::InvalidStructuredProperties {
                    name: settings.name().clone(),
                    key,
                    reason: String::from("a DataHub qualified property name cannot contain spaces"),
                },
            });
        }
    }
    let offenders_per_reason = parse_offender_limit(settings.name(), raw_catalog.offenders_per_reason)?;
    let view_facets = parse_view_facet_policy(settings.name(), raw_catalog)?;
    let audience = parse_catalog_audience(settings.name(), raw_catalog)?;
    Ok(settings
        .with_datahub_reader(endpoint, token_file, metric_property)
        .map_err(|cause| SettingsError::Catalog { cause })?
        // Absent means the reader's own recommended default - neither field is
        // refused here for being absent, only (downstream, in the composition root)
        // for being an unusable bound if the deployment WROTE a zero.
        .with_read_bounds(raw_catalog.deadline_seconds, raw_catalog.max_response_bytes)
        .with_datahub_platforms(platforms)
        .with_datahub_platform_instances(platform_instances)
        .with_datahub_database_sources(database_sources)
        .with_datahub_source_identifier_dialects(source_identifier_dialects)
        .with_datahub_metadata_only(raw_catalog.metadata_only)
        .with_datahub_owners(owners)
        .with_datahub_facets(FacetPolicy::written(raw_catalog.serve_domains, raw_catalog.incidents))
        .with_datahub_view_facets(view_facets)
        .with_datahub_links(parse_links(raw_catalog))
        .with_datahub_structured_properties(structured_properties)
        .with_data_contract_property(raw_catalog.data_contract_property.clone())
        .with_answer_label_property(raw_catalog.answer_label_property.clone())
        .with_offenders_per_reason(offenders_per_reason)
        .with_datahub_audience(audience)
        .with_datahub_platform_scope(platform_scope)
        .with_datahub_strict(raw_catalog.strict.unwrap_or(false))
        .with_datahub_scope_filters(
            environments,
            exclude_environments,
            raw_catalog.urn_prefixes.clone().unwrap_or_default(),
            raw_catalog.exclude_urn_prefixes.clone().unwrap_or_default(),
        )
        .with_datahub_search_filters(domains, exclude_domains, tags, exclude_tags))
}

pub(super) const fn datahub_identifier_dialect(kind: crate::sources::SourceKind) -> sutura_domain::model::IdentifierDialect {
    match kind {
        crate::sources::SourceKind::BigQuery => sutura_domain::model::IdentifierDialect::BigQuery,
        crate::sources::SourceKind::Postgres => sutura_domain::model::IdentifierDialect::Postgres,
        crate::sources::SourceKind::Oracle => sutura_domain::model::IdentifierDialect::Oracle,
        crate::sources::SourceKind::Files
        | crate::sources::SourceKind::ClickHouse
        | crate::sources::SourceKind::Duckdb
        | crate::sources::SourceKind::Cube
        | crate::sources::SourceKind::Node
        | crate::sources::SourceKind::Foundry => sutura_domain::model::IdentifierDialect::Conservative,
    }
}

/// A `datahub` entry's platform-to-source map.
type Platforms = BTreeMap<DataHubPlatform, SourceName>;

/// Reads a `datahub` entry's `platforms` map: absent is the default, empty is refused, every key must
/// be a platform name and every value a declared source alias.
fn parse_platforms(catalog: &SourceName, raw: &RawCatalog, sources: &SourceRegistry) -> Result<Platforms, SettingsError> {
    let refuse = |cause| SettingsError::Catalog { cause };
    let Some(written) = raw.platforms.as_ref() else {
        return Ok(Platforms::new());
    };
    if written.is_empty() {
        return Err(refuse(InvalidCatalogSettings::EmptyPlatforms { name: catalog.clone() }));
    }
    let mut platforms = Platforms::new();
    let mut spelled: BTreeMap<DataHubPlatform, &str> = BTreeMap::new();
    for (key, value) in written {
        let platform = DataHubPlatform::parse(key).map_err(|cause| {
            refuse(InvalidCatalogSettings::InvalidPlatform {
                name: catalog.clone(),
                platform: key.clone(),
                cause,
            })
        })?;
        if let Some(first) = spelled.insert(platform.clone(), key) {
            return Err(refuse(InvalidCatalogSettings::DuplicatePlatform {
                name: catalog.clone(),
                platform,
                first: first.to_owned(),
                second: key.clone(),
            }));
        }
        let Some(source_alias) = value else {
            return Err(refuse(InvalidCatalogSettings::PlatformWithoutSource {
                name: catalog.clone(),
                platform,
            }));
        };
        let alias = SourceName::parse(source_alias)
            .ok()
            .filter(|alias| sources.get(alias).is_some())
            .ok_or_else(|| {
                refuse(InvalidCatalogSettings::UnknownPlatformSource {
                    name: catalog.clone(),
                    platform: platform.clone(),
                    source_alias: source_alias.clone(),
                })
            })?;
        platforms.insert(platform, alias);
    }
    Ok(platforms)
}

/// One platform's instance keys, each carrying its as-written spelling (for the duplicate-key
/// error) alongside the source it resolved to - factored out so clippy's `type_complexity` lint
/// does not flag the tuple at [`parse_platform_instances`]'s call sites.
type BySpelledSource<'a> = BTreeMap<PlatformInstanceKey, (&'a str, SourceName)>;

/// Validates and parses a `datahub` entry's `platform_instances` map, keyed by `(platform,
/// instance)` - `#2146` - so the same instance token on two different platforms resolves on its
/// own platform only. Absent is the default (no dataset is expected to carry a platform-instance
/// segment); empty, at either level, is refused; every outer key must be a well-formed
/// [`DataHubPlatform`], every inner key a well-formed [`PlatformInstanceKey`], and every value a
/// declared source alias.
fn parse_platform_instances(
    catalog: &SourceName,
    raw: &RawCatalog,
    sources: &SourceRegistry,
) -> Result<PlatformInstances, SettingsError> {
    let refuse = |cause| SettingsError::Catalog { cause };
    let Some(written) = raw.platform_instances.as_ref() else {
        return Ok(PlatformInstances::new());
    };
    if written.is_empty() {
        return Err(refuse(InvalidCatalogSettings::EmptyPlatformInstances {
            name: catalog.clone(),
        }));
    }
    let mut result = PlatformInstances::new();
    let mut spelled_platforms: BTreeMap<DataHubPlatform, &str> = BTreeMap::new();
    for (platform_key, by_instance) in written {
        let platform = DataHubPlatform::parse(platform_key).map_err(|cause| {
            refuse(InvalidCatalogSettings::InvalidPlatformInstancePlatform {
                name: catalog.clone(),
                written: platform_key.clone(),
                cause,
            })
        })?;
        if let Some(first) = spelled_platforms.insert(platform.clone(), platform_key) {
            return Err(refuse(InvalidCatalogSettings::DuplicatePlatformInstancePlatform {
                name: catalog.clone(),
                platform,
                first: first.to_owned(),
                second: platform_key.clone(),
            }));
        }
        if by_instance.is_empty() {
            return Err(refuse(InvalidCatalogSettings::EmptyPlatformInstanceMap {
                name: catalog.clone(),
                platform,
            }));
        }
        // The key stored here is `PlatformInstanceKey` itself - what `#2146` hands
        // `CatalogSettings::with_datahub_platform_instances` - not the written string: a written
        // key is parsed once and the typed value carried through the rest of this loop in ONE
        // map, holding both the original text (for the duplicate error) and the resolved source,
        // rather than a second map existing only to remember the text a key was spelled with.
        let mut by_source: BySpelledSource<'_> = BTreeMap::new();
        for (instance, value) in by_instance {
            let key = PlatformInstanceKey::parse(instance).map_err(|cause| {
                refuse(InvalidCatalogSettings::InvalidPlatformInstanceKey {
                    name: catalog.clone(),
                    platform: platform.clone(),
                    written: instance.clone(),
                    cause,
                })
            })?;
            if let Some((first, _)) = by_source.get(&key) {
                return Err(refuse(InvalidCatalogSettings::DuplicatePlatformInstance {
                    name: catalog.clone(),
                    platform,
                    first: (*first).to_owned(),
                    second: instance.clone(),
                }));
            }
            let Some(source_alias) = value else {
                return Err(refuse(InvalidCatalogSettings::PlatformInstanceWithoutSource {
                    name: catalog.clone(),
                    platform,
                    instance: key,
                }));
            };
            let alias = SourceName::parse(source_alias)
                .ok()
                .filter(|alias| sources.get(alias).is_some())
                .ok_or_else(|| {
                    refuse(InvalidCatalogSettings::UnknownPlatformInstanceSource {
                        name: catalog.clone(),
                        platform: platform.clone(),
                        instance: key.clone(),
                        source_alias: source_alias.clone(),
                    })
                })?;
            by_source.insert(key, (instance, alias));
        }
        result.insert(
            platform,
            by_source.into_iter().map(|(key, (_, alias))| (key, alias)).collect(),
        );
    }
    Ok(result)
}

/// Parses the source-less `platform_scope` map. An empty instance list means the whole platform;
/// an empty map is refused because it otherwise looks like an explicitly scoped catalog.
fn parse_platform_scope(catalog: &SourceName, raw: &RawCatalog) -> Result<PlatformScope, SettingsError> {
    let Some(written) = raw.platform_scope.as_ref() else {
        return Ok(PlatformScope::new());
    };
    let refuse = |cause| SettingsError::Catalog {
        cause: InvalidCatalogSettings::InvalidPlatformScope {
            name: catalog.clone(),
            cause,
        },
    };
    if !raw.metadata_only {
        return Err(refuse(InvalidPlatformScope::RequiresMetadataOnly));
    }
    if written.is_empty() {
        return Err(refuse(InvalidPlatformScope::Empty));
    }
    let mut result = PlatformScope::new();
    for (platform_written, instances_written) in written {
        let platform = DataHubPlatform::parse(platform_written).map_err(|cause| {
            refuse(InvalidPlatformScope::InvalidPlatform {
                written: platform_written.clone(),
                cause,
            })
        })?;
        if result.contains_key(&platform) {
            return Err(refuse(InvalidPlatformScope::DuplicatePlatform { platform }));
        }
        let mut instances = BTreeSet::new();
        for instance_written in instances_written {
            let instance = PlatformInstanceKey::parse(instance_written).map_err(|cause| {
                refuse(InvalidPlatformScope::InvalidInstance {
                    platform: platform.clone(),
                    written: instance_written.clone(),
                    cause,
                })
            })?;
            if !instances.insert(instance) {
                return Err(refuse(InvalidPlatformScope::DuplicateInstance {
                    platform,
                    instance: instance_written.clone(),
                }));
            }
        }
        result.insert(platform, instances);
    }
    Ok(result)
}

fn parse_database_sources(
    catalog: &SourceName,
    raw: &RawCatalog,
    sources: &SourceRegistry,
) -> Result<DatabaseSources, SettingsError> {
    let Some(written) = raw.database_sources.as_ref() else {
        return Ok(BTreeMap::new());
    };
    let refuse = |written: String| SettingsError::Catalog {
        cause: InvalidCatalogSettings::InvalidDatabaseSource {
            name: catalog.clone(),
            written,
        },
    };
    if written.is_empty() || !raw.metadata_only || raw.platforms.is_some() || raw.platform_instances.is_some() {
        return Err(refuse(
            "database_sources requires metadata_only and cannot be combined with platform bindings".to_owned(),
        ));
    }
    let mut result = BTreeMap::new();
    for (database, alias) in written {
        let database_id = sutura_domain::catalog::BigQueryDatabaseId::parse(database)
            .map_err(|cause| refuse(format!("{database}: {cause}")))?;
        let Some(source) = SourceName::parse(alias).ok().filter(|source| {
            sources
                .get(source)
                .is_some_and(|configured| configured.kind() == crate::sources::SourceKind::BigQuery)
        }) else {
            return Err(refuse(format!("{database}: {alias}")));
        };
        if result.insert(database_id, source).is_some() {
            return Err(refuse(database.clone()));
        }
    }
    Ok(result)
}

/// Wraps a `catalogs[].environments`/`.exclude_environments` list as [`EnvironmentToken`]s -
/// `#2138` part c. Absent is empty (every environment loads). A value that is not an `<env>`
/// token is refused by name and cause - `#2148` lifts the refusal `#2149` left unenforced, the
/// same shape as [`parse_domain_urns`]/[`parse_tag_urns`].
fn parse_environment_tokens(
    name: &SourceName,
    key: &'static str,
    written: Option<&[String]>,
) -> Result<Vec<EnvironmentToken>, SettingsError> {
    let Some(written) = written else {
        return Ok(Vec::new());
    };
    written
        .iter()
        .map(|value| {
            EnvironmentToken::parse(value).map_err(|cause| SettingsError::Catalog {
                cause: InvalidCatalogSettings::InvalidEnvironmentToken {
                    name: name.clone(),
                    key,
                    written: value.clone(),
                    cause,
                },
            })
        })
        .collect()
}

/// Refuses a datahub-only key on a catalog of another kind: a scope or search filter key
/// (`#2138` part c and `#2144`, the same shape as [`refuse_rdbms_keys`]), or a view or
/// custom-property key as `FacetKeyOnOtherKind`.
fn refuse_datahub_only_keys(settings: &CatalogSettings, raw: &RawCatalog) -> Result<(), SettingsError> {
    let scope = [
        ("environments", raw.environments.is_some()),
        ("exclude_environments", raw.exclude_environments.is_some()),
        ("urn_prefixes", raw.urn_prefixes.is_some()),
        ("exclude_urn_prefixes", raw.exclude_urn_prefixes.is_some()),
        ("domains", raw.domains.is_some()),
        ("exclude_domains", raw.exclude_domains.is_some()),
        ("tags", raw.tags.is_some()),
        ("exclude_tags", raw.exclude_tags.is_some()),
        ("owners", raw.owners.is_some()),
        ("serve_domains", raw.serve_domains.is_some()),
        ("incidents", raw.incidents.is_some()),
        ("lineage", raw.lineage.is_some()),
        ("siblings", raw.siblings.is_some()),
    ];
    let facets = [
        ("view_definitions", raw.view_definitions.is_some()),
        ("max_view_definition_bytes", raw.max_view_definition_bytes.is_some()),
        ("custom_properties", raw.custom_properties.is_some()),
        ("containers", raw.containers.is_some()),
        ("structured_properties", raw.structured_properties.is_some()),
        ("data_contract_property", raw.data_contract_property.is_some()),
        ("answer_label_property", raw.answer_label_property.is_some()),
        ("offenders_per_reason", raw.offenders_per_reason.is_some()),
        ("structured_property_allow", raw.structured_property_allow.is_some()),
        ("structured_property_deny", raw.structured_property_deny.is_some()),
        ("max_structured_property_bytes", raw.max_structured_property_bytes.is_some()),
        (
            "max_structured_property_model_bytes",
            raw.max_structured_property_model_bytes.is_some(),
        ),
    ];
    if let Some((key, _)) = scope.into_iter().find(|&(_, written)| written) {
        return Err(SettingsError::Catalog {
            cause: InvalidCatalogSettings::ScopeFilterOnOtherKind {
                name: settings.name().clone(),
                key,
            },
        });
    }
    match facets.into_iter().find(|&(_, written)| written) {
        Some((key, _)) => Err(SettingsError::Catalog {
            cause: InvalidCatalogSettings::FacetKeyOnOtherKind {
                name: settings.name().clone(),
                key,
            },
        }),
        None => Ok(()),
    }
}

/// A `datahub` entry's `offenders_per_reason`: absent is the default, `0` and a value above the
/// maximum are refused.
fn parse_offender_limit(name: &SourceName, written: Option<u64>) -> Result<sutura_domain::pinned::OffenderLimit, SettingsError> {
    use sutura_domain::pinned::OffenderLimit;

    written.map_or(Ok(OffenderLimit::DEFAULT), |limit| {
        // A `u64` that does not fit `usize` (32-bit only) is already above the maximum.
        OffenderLimit::parse(usize::try_from(limit).unwrap_or(usize::MAX)).map_err(|cause| SettingsError::Catalog {
            cause: InvalidCatalogSettings::InvalidOffenderLimit {
                name: name.clone(),
                cause,
            },
        })
    })
}

/// The view policy: the view's SQL text, its byte cap, the custom properties and the containers.
fn parse_view_facet_policy(
    name: &SourceName,
    raw: &RawCatalog,
) -> Result<sutura_domain::catalog::ViewFacetPolicy, SettingsError> {
    use sutura_domain::catalog::{ViewDefinitionCap, ViewFacetPolicy};

    let cap = match raw.max_view_definition_bytes {
        None => ViewDefinitionCap::DEFAULT,
        // A `u64` that does not fit `usize` (32-bit only) is already above the ceiling.
        Some(bytes) => {
            ViewDefinitionCap::parse(usize::try_from(bytes).unwrap_or(usize::MAX)).map_err(|cause| SettingsError::Catalog {
                cause: InvalidCatalogSettings::InvalidViewDefinitionCap {
                    name: name.clone(),
                    cause,
                },
            })?
        }
    };
    Ok(ViewFacetPolicy::new(
        raw.view_definitions.unwrap_or(true).then_some(cap),
        raw.custom_properties.unwrap_or(true),
        raw.containers.unwrap_or(true),
    ))
}

/// Wraps a `catalogs[].domains`/`.exclude_domains` list as [`DomainUrn`]s - `#2144`/`#2148`.
/// Absent is empty (every domain loads). A value that is not a domain urn refuses by name and
/// cause, unlike the `environments` counterpart - `#2149`'s refusal of these keys is lifted here
/// instead of left unenforced, since `#2148` is also what builds the server-side query that
/// reads them.
fn parse_owner_policy(name: &SourceName, value: Option<&str>) -> Result<crate::catalog::OwnerPolicy, SettingsError> {
    crate::catalog::OwnerPolicy::parse(value).map_err(|reason| SettingsError::Catalog {
        cause: InvalidCatalogSettings::InvalidOwners {
            name: name.clone(),
            reason: reason.to_string(),
        },
    })
}

/// `lineage` and `siblings`, each on unless written `false`.
fn parse_links(raw: &RawCatalog) -> crate::catalog::LinkPolicy {
    crate::catalog::LinkPolicy::new(raw.lineage.unwrap_or(true), raw.siblings.unwrap_or(true))
}

/// `catalogs[].structured_properties` and its four tuning keys. Absent is enabled with the policy defaults;
/// a tuning key written beside `structured_properties: false` is refused, since it would do nothing.
fn parse_structured_properties(
    name: &SourceName,
    raw: &RawCatalog,
) -> Result<Option<sutura_domain::catalog::StructuredPropertyPolicy>, SettingsError> {
    use sutura_domain::catalog::{InvalidStructuredPropertyPolicy, StructuredPropertyName, StructuredPropertyPolicy};

    let refuse = |key: &'static str, reason: String| SettingsError::Catalog {
        cause: InvalidCatalogSettings::InvalidStructuredProperties {
            name: name.clone(),
            key,
            reason,
        },
    };
    let tuning = [
        ("structured_property_allow", raw.structured_property_allow.is_some()),
        ("structured_property_deny", raw.structured_property_deny.is_some()),
        ("max_structured_property_bytes", raw.max_structured_property_bytes.is_some()),
        (
            "max_structured_property_model_bytes",
            raw.max_structured_property_model_bytes.is_some(),
        ),
    ];
    if raw.structured_properties == Some(false) {
        return match tuning.into_iter().find(|&(_, written)| written) {
            Some((key, _)) => Err(refuse(
                key,
                String::from("it has no effect while `structured_properties` is false"),
            )),
            None => Ok(None),
        };
    }
    let names = |key: &'static str, written: Option<&[String]>| {
        written
            .unwrap_or_default()
            .iter()
            .map(|value| StructuredPropertyName::parse(value).map_err(|cause| refuse(key, format!("`{value}` {cause}"))))
            .collect::<Result<Vec<_>, _>>()
    };
    let value_bytes = raw
        .max_structured_property_bytes
        .unwrap_or(StructuredPropertyPolicy::DEFAULT_MAX_VALUE_BYTES);
    let model_bytes = raw
        .max_structured_property_model_bytes
        .unwrap_or_else(|| StructuredPropertyPolicy::DEFAULT_MAX_MODEL_BYTES.max(value_bytes));
    StructuredPropertyPolicy::new(
        names("structured_property_allow", raw.structured_property_allow.as_deref())?,
        names("structured_property_deny", raw.structured_property_deny.as_deref())?,
        value_bytes,
        model_bytes,
    )
    .map(Some)
    .map_err(|cause| match cause {
        InvalidStructuredPropertyPolicy::Value { .. } => refuse("max_structured_property_bytes", cause.to_string()),
        InvalidStructuredPropertyPolicy::Model { .. } => refuse("max_structured_property_model_bytes", cause.to_string()),
    })
}

fn parse_domain_urns(name: &SourceName, key: &'static str, written: Option<&[String]>) -> Result<Vec<DomainUrn>, SettingsError> {
    let Some(written) = written else {
        return Ok(Vec::new());
    };
    written
        .iter()
        .map(|value| {
            DomainUrn::parse(value).map_err(|cause| SettingsError::Catalog {
                cause: InvalidCatalogSettings::InvalidDomainFilter {
                    name: name.clone(),
                    key,
                    written: value.clone(),
                    cause,
                },
            })
        })
        .collect()
}

/// Wraps a `catalogs[].tags`/`.exclude_tags` list as [`TagUrn`]s - the exact counterpart of
/// [`parse_domain_urns`].
fn parse_tag_urns(name: &SourceName, key: &'static str, written: Option<&[String]>) -> Result<Vec<TagUrn>, SettingsError> {
    let Some(written) = written else {
        return Ok(Vec::new());
    };
    written
        .iter()
        .map(|value| {
            TagUrn::parse(value).map_err(|cause| SettingsError::Catalog {
                cause: InvalidCatalogSettings::InvalidTagFilter {
                    name: name.clone(),
                    key,
                    written: value.clone(),
                    cause,
                },
            })
        })
        .collect()
}

/// A reader entry's `token_file`: absent or blank reads as empty, which the reader's constructor
/// refuses as missing, and a relative path is refused here - a file named against wherever the
/// process happens to start is a different file on every host.
fn token_file_path(name: &SourceName, raw: &RawCatalog) -> Result<PathBuf, SettingsError> {
    let path = PathBuf::from(raw.token_file.as_deref().map_or_default(str::trim));
    if path.is_relative() && !path.as_os_str().is_empty() {
        return Err(SettingsError::Catalog {
            cause: InvalidCatalogSettings::RelativeTokenFile {
                name: name.clone(),
                path: path.display().to_string(),
            },
        });
    }
    Ok(path)
}

/// Refuses a key a catalog of this kind never reads: the keys of the readers that dial a service
/// on a kind that does not dial one, and `metric_property` on a kind that holds no metric
/// document property. `deny_unknown_fields` cannot catch these - the raw shape knows every key.
/// `token_file` on `entropy` is refused by its own parse, so it is not repeated here.
fn refuse_reader_keys(settings: &CatalogSettings, raw: &RawCatalog, kind: CatalogKind) -> Result<(), SettingsError> {
    let (dials, reads_metric_property) = match kind {
        CatalogKind::Datahub | CatalogKind::Entropy => (true, true),
        CatalogKind::Openmetadata | CatalogKind::Cube | CatalogKind::OpenApi | CatalogKind::Foundry => (true, false),
        CatalogKind::Markdown | CatalogKind::Okf | CatalogKind::DataContract | CatalogKind::Rdbms => (false, false),
    };
    let written = [
        ("endpoint", !dials && raw.endpoint.is_some()),
        ("token_file", !dials && raw.token_file.is_some()),
        ("deadline_seconds", !dials && raw.deadline_seconds.is_some()),
        ("max_response_bytes", !dials && raw.max_response_bytes.is_some()),
        ("metric_property", !reads_metric_property && raw.metric_property.is_some()),
    ];
    match written.into_iter().find(|&(_, written)| written) {
        Some((key, _)) => Err(SettingsError::Catalog {
            cause: InvalidCatalogSettings::KeyNotReadByKind {
                name: settings.name().clone(),
                key,
                kind: kind.as_str(),
            },
        }),
        None => Ok(()),
    }
}

/// Refuses an entropy-only key on a catalog of another kind.
fn refuse_entropy_keys(settings: &CatalogSettings, raw: &RawCatalog) -> Result<(), SettingsError> {
    let written = [
        ("api_key_file", raw.api_key_file.is_some()),
        ("oidc", raw.oidc.is_some()),
        ("bindings", raw.bindings.is_some()),
        ("semantic_models", raw.semantic_models.is_some()),
        ("semantic_concepts", raw.semantic_concepts.is_some()),
        ("concept_link_base", raw.concept_link_base.is_some()),
    ];
    match written.into_iter().find(|&(_, written)| written) {
        Some((key, _)) => Err(SettingsError::Catalog {
            cause: InvalidCatalogSettings::EntropyKeyOnOtherKind {
                name: settings.name().clone(),
                key,
            },
        }),
        None => Ok(()),
    }
}

/// Refuses an rdbms-only key on a catalog of another kind. The raw shape knows these keys, so
/// `deny_unknown_fields` cannot catch one on the wrong kind - this does.
fn refuse_rdbms_keys(settings: &CatalogSettings, raw: &RawCatalog) -> Result<(), SettingsError> {
    let written = [
        ("descriptions_from", !raw.descriptions_from.is_empty()),
        ("relationships", !raw.relationships.is_empty()),
        ("relationships_view", raw.relationships_view.is_some()),
        ("on_missing_endpoint", raw.on_missing_endpoint.is_some()),
        ("environment", raw.environment.is_some()),
        ("live_row_predicate", raw.live_row_predicate.is_some()),
        ("source_alias", raw.source_alias.is_some()),
        ("max_dictionary_rows", raw.max_dictionary_rows.is_some()),
        ("max_dictionary_bytes", raw.max_dictionary_bytes.is_some()),
        ("dictionary_schema", raw.dictionary_schema.is_some()),
        ("dictionary_source", raw.dictionary_source.is_some()),
        ("include", raw.include.is_some()),
        ("exclude_tables", raw.exclude_tables.is_some()),
        ("exclude_columns", raw.exclude_columns.is_some()),
        ("exclude_types", raw.exclude_types.is_some()),
        ("column_rules", raw.column_rules.is_some()),
        ("on_unsupported_column", raw.on_unsupported_column.is_some()),
        ("on_empty_table", raw.on_empty_table.is_some()),
        ("connection", raw.connection.is_some()),
        ("on_invalid_comment", raw.on_invalid_comment.is_some()),
        ("sanitize_control_characters", raw.sanitize_control_characters),
    ];
    match written.into_iter().find(|&(_, written)| written) {
        Some((key, _)) => Err(SettingsError::Catalog {
            cause: InvalidCatalogSettings::RdbmsKeyOnOtherKind {
                name: settings.name().clone(),
                key,
            },
        }),
        None => Ok(()),
    }
}

fn parse_catalog_audience(
    name: &SourceName,
    raw: &crate::raw::RawCatalog,
) -> Result<Option<sutura_domain::catalog::Audience>, SettingsError> {
    raw.audience
        .as_ref()
        .map(crate::audience::RawAudience::parse)
        .transpose()
        .map_err(|cause| SettingsError::Catalog {
            cause: InvalidCatalogSettings::InvalidAudience {
                name: name.clone(),
                cause,
            },
        })
}
