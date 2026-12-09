//! The `DataHub` catalog's wiring: from a parsed `catalogs.<name>` entry to the reader and the
//! catalog that serve it, and the server-side query that narrows what the reader asks for.

use super::{log_definitions_bound, read_token};

/// The platform names the server-side `query=` (`#2144`/`#2148`, see `build_dataset_query`'s own
/// doc comment for what it verifies and what stays client-side-only) must allow-list: every
/// platform named in `sources` (the resolved `platforms:` map, or the `bigquery` default) plus
/// every platform named only through `platform_instances:`. A platform reached only the second
/// way must still narrow the query, or its datasets are fetched unfiltered and relied on to be
/// excluded client-side instead. Pure and sorted, so it is testable without an `AspectReader`.
pub(super) fn query_platform_names<'settings>(
    sources: &'settings std::collections::BTreeMap<String, sutura_domain::model::SourceName>,
    platform_instances: &'settings sutura_config::catalog::PlatformInstances,
) -> Vec<&'settings str> {
    use sutura_config::catalog::DataHubPlatform;

    sources
        .keys()
        .map(String::as_str)
        .chain(platform_instances.keys().map(DataHubPlatform::as_str))
        .collect::<std::collections::BTreeSet<&str>>()
        .into_iter()
        .collect()
}

/// The server-side `query=` this catalog's settings assemble, pulled out of
/// `open_one_datahub_catalog` so the wiring from a parsed `CatalogSettings` to the exact built
/// query is testable offline - `#2148` - the same reason [`query_platform_names`] is its own
/// function rather than inlined.
pub(super) fn catalog_dataset_query(
    settings: &sutura_config::CatalogSettings,
    platforms: &[&str],
) -> Result<Option<String>, sutura_catalog_datahub::http::DatasetQueryTooLong> {
    let environments: Vec<&str> = settings
        .environments()
        .iter()
        .map(sutura_config::catalog::EnvironmentToken::as_str)
        .collect();
    let exclude_environments: Vec<&str> = settings
        .exclude_environments()
        .iter()
        .map(sutura_config::catalog::EnvironmentToken::as_str)
        .collect();
    let domains: Vec<&str> = settings
        .domains()
        .iter()
        .map(sutura_config::catalog::DomainUrn::as_str)
        .collect();
    let exclude_domains: Vec<&str> = settings
        .exclude_domains()
        .iter()
        .map(sutura_config::catalog::DomainUrn::as_str)
        .collect();
    let tags: Vec<&str> = settings.tags().iter().map(sutura_config::catalog::TagUrn::as_str).collect();
    let exclude_tags: Vec<&str> = settings
        .exclude_tags()
        .iter()
        .map(sutura_config::catalog::TagUrn::as_str)
        .collect();
    let query = sutura_catalog_datahub::http::build_dataset_query(
        platforms,
        &environments,
        &exclude_environments,
        &domains,
        &exclude_domains,
        &tags,
        &exclude_tags,
    )?;
    sutura_catalog_datahub::http::restrict_dataset_query(query, settings.platform_scope())
}

/// The `platform -> source` map fed to `DataHubCatalog::new` and to [`query_platform_names`].
/// Mirrors `catalogs.<name>.platforms` exactly whenever that key, `platform_instances:`, or both
/// are declared; falls back to the single `bigquery` platform served by `catalog_name` only when
/// both are empty - `github.com/telekom/sutura#2153`.
fn resolved_sources(
    platforms: &std::collections::BTreeMap<sutura_config::catalog::DataHubPlatform, sutura_domain::model::SourceName>,
    platform_instances: &sutura_config::catalog::PlatformInstances,
    catalog_name: &sutura_domain::model::SourceName,
    metadata_only: bool,
) -> std::collections::BTreeMap<String, sutura_domain::model::SourceName> {
    if metadata_only {
        return std::collections::BTreeMap::new();
    }
    if platforms.is_empty() && platform_instances.is_empty() {
        return std::collections::BTreeMap::from([(String::from("bigquery"), catalog_name.clone())]);
    }
    platforms
        .iter()
        .map(|(platform, source)| (String::from(platform.as_str()), source.clone()))
        .collect()
}

/// Opens one declared `datahub` catalog: the reader, bounded and authenticated, wrapped in
/// `sutura_catalog_datahub::DataHubCatalog`.
///
/// **The source mapping is `catalogs.<name>.platforms` and `catalogs.<name>.platform_instances`**,
/// each `DataHub` platform (or platform instance) to the declared `sources:` alias serving it
/// (`docs/adr/0016` decision 7 leaves that mapping to the deployment; `sutura-config` refuses an
/// alias nobody declared). An entry that writes neither key keeps the single `bigquery` platform
/// served by the catalog's own name, since there is no other platform name to fall back to.
///
/// **`catalogs.<name>.platform_instances` strips a `DataHub` platform-instance segment and
/// implies its outer keys as the catalog's whole platform scope** - `github.com/telekom/sutura#2141`/
/// `#2153`. A table path named `<instance>.<db>.<schema>.<table>` has more parts than
/// `QualifiedTable::parse` accepts; the instance token selects its own source here and is
/// stripped before parsing. An instance with no entry is skipped `unmapped_platform_instance`
/// (refused under `strict: true`), never a silent guess. A catalog declaring `platform_instances:`
/// but no `platforms:` must not fall back to the single-`bigquery` default: that would silently
/// widen the scope to include `bigquery` datasets alongside the platforms actually named, and -
/// because `resolve_platform` then finds a `sources` entry for `bigquery` - let them reach column
/// conversion instead of being skipped `unmapped_platform`. The fallback is withheld whenever
/// either map is non-empty, so a platform named only through `platform_instances:` is the only
/// platform this catalog serves.
///
/// **The read bounds are `catalogs.<name>.deadline_seconds`/`max_response_bytes`, each defaulting
/// to the reader's own recommended constant when absent.** `docs/adr/0016`'s 2026-09-14 revision
/// asks for a deadline and a response-size cap that are settings with defaults, not constants -
/// `sutura_catalog_datahub::http::{DEFAULT_TIMEOUT_SECONDS, DEFAULT_MAX_RESPONSE_BYTES}` stay
/// constants in the reader (PR1's own decision: the adapter owns the range), and this composition
/// step is where an absent settings key resolves to them - the same single-owner split
/// `BytesBilledCeiling::parse` holds for `BigQuery`'s ceiling, read here rather than in
/// `sutura-config`, which cannot name an adapter crate's constants.
///
/// **The endpoint is parsed here too, for the same single-owner reason.** A review on PR1 found
/// `HttpAspectReader::new` took a raw `String` and dialled a bearer over plaintext to any host;
/// PR1's fix is `sutura_catalog_datahub::http::Endpoint::parse` - `https://` for any host, `http://`
/// only for an IP loopback literal - and `HttpAspectReader::new` now requires one, so this
/// composition step cannot skip the parse even by accident. `sutura-config` still owns only "was
/// the key written" (`CatalogSettings::endpoint` stays an unparsed `Option<&str>`); the adapter's
/// own refusal (`InvalidEndpoint`) surfaces here as the settings-layer error a deployment sees.
///
/// **`outbound` closes the loop from `main`'s ONE boot-time resolution of
/// `security.outbound.transport_anchors` to the reader's own `ureq` agent** - the same value, cloned,
/// that the `bigquery` wire folds into its `RootCerts::Specific`. `None` (no declared
/// `security.outbound`) hands the reader `ureq`'s compiled-in roots, the behaviour before #125;
/// the reader itself never reads the bundle a second time.
pub(super) fn open_one_datahub_catalog(
    settings: &sutura_config::CatalogSettings,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<sutura_catalog_datahub::DataHubCatalog<sutura_catalog_datahub::http::HttpAspectReader>, String> {
    use sutura_catalog_datahub::http::{
        DEFAULT_MAX_RESPONSE_BYTES, DEFAULT_TIMEOUT_SECONDS, Endpoint, HttpAspectReader, ReadBounds,
    };

    let endpoint_raw = settings.endpoint().ok_or_else(|| {
        format!(
            "`catalogs.{}.endpoint` is required for catalog.kind: datahub",
            settings.name()
        )
    })?;
    let endpoint = Endpoint::parse(endpoint_raw)
        .map_err(|cause| format!("`catalogs.{}.endpoint` is not a usable endpoint: {cause}", settings.name()))?;
    let property = settings
        .metric_property()
        .ok_or_else(|| {
            format!(
                "`catalogs.{}.metric_property` is required for catalog.kind: datahub",
                settings.name()
            )
        })?
        .to_owned();
    let token = read_token(settings, "datahub")?;
    let deadline_seconds = settings.deadline_seconds().unwrap_or(DEFAULT_TIMEOUT_SECONDS);
    let max_response_bytes = settings.max_response_bytes().unwrap_or(DEFAULT_MAX_RESPONSE_BYTES);
    let bounds = ReadBounds::parse(deadline_seconds, max_response_bytes).map_err(|cause| {
        format!(
            "`catalogs.{}.deadline_seconds`/`max_response_bytes` are not usable read bounds: {cause}",
            settings.name()
        )
    })?;
    let (reader, rotator) = HttpAspectReader::rotating_agent(bounds, outbound.cloned())
        .map_err(|cause| format!("`security.outbound.transport_anchors` could not be loaded: {cause}"))?;
    crate::rotation::drive_rotation("security.outbound.transport_anchors (datahub reader)", rotator);
    let sources = resolved_sources(
        settings.platforms(),
        settings.platform_instances(),
        settings.name(),
        settings.metadata_only(),
    );
    let platforms: Vec<&str> = query_platform_names(&sources, settings.platform_instances());
    let dataset_query = catalog_dataset_query(settings, &platforms)
        .map_err(|cause| format!("`catalogs.{}`'s scope filters: {cause}", settings.name()))?;
    let filters = sutura_catalog_datahub::scope::ScopeFilters::parse(
        settings.environments().iter().map(ToString::to_string).collect(),
        settings.exclude_environments().iter().map(ToString::to_string).collect(),
        settings.urn_prefixes().to_vec(),
        settings.exclude_urn_prefixes().to_vec(),
    )
    .map_err(|cause| format!("`catalogs.{}`'s scope filters: {cause}", settings.name()))?;
    let reader = HttpAspectReader::rotating(endpoint, property, token, bounds, reader)
        .with_view_facets(settings.view_facets())
        .with_dataset_query(dataset_query)
        .with_structured_properties(settings.structured_properties().cloned())
        .with_domains(settings.facets().domains())
        .with_incidents(settings.facets().incidents())
        .with_dataset_scope(filters.clone(), settings.platform_scope().clone())
        .with_owner_types(settings.owners().0, settings.owners().1)
        .with_links(settings.served_links().lineage(), settings.served_links().siblings());
    log_definitions_bound(settings);
    let catalog =
        sutura_catalog_datahub::DataHubCatalog::new(settings.name().clone(), settings.version().clone(), sources, reader)
            .with_definitions_bound(settings.max_definitions_bytes())
            .with_platform_instances(settings.platform_instances())
            .with_metadata_only(settings.metadata_only())
            .with_audience(settings.audience().cloned())
            .with_database_sources(settings.database_sources())
            .with_source_identifier_dialects(settings.source_identifier_dialects())
            .with_strict(settings.strict())
            .with_parsed_scope(filters, !settings.platform_scope().is_empty());
    Ok(catalog)
}
