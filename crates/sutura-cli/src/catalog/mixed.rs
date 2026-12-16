//! Mixed-kind catalogs: a deployment declaring more than one `catalog.kind`, composed by each
//! entry's configured `catalogs.<name>.precedence` weight - see `catalog.rs`'s module header for
//! why a deployment may mix kinds at all and how a collision between two contributors resolves.

#[cfg(feature = "entropy")]
use super::entropy::open as open_one_entropy_catalog;
#[cfg(feature = "foundry")]
use super::foundry::open_one as open_one_foundry_catalog;
#[cfg(feature = "cube")]
use super::open_one_cube_catalog;
#[cfg(feature = "datahub")]
use super::open_one_datahub_catalog;
#[cfg(feature = "openmetadata")]
use super::open_one_openmetadata_catalog;
use super::{
    LocalCatalog, OpenedCatalogs, flatten, open_one_data_contract_catalog, open_one_markdown_catalog, open_one_okf_catalog,
};
#[cfg(feature = "rdbms")]
use super::{native, rdbms::open_one_rdbms_catalog, refuse_oracle_dictionaries};
use std::sync::Arc;

use sutura_app::assemble;
use sutura_domain::catalog::{CatalogPrecedence, DefinitionsByteBound, UnlinkedContribution};
use sutura_domain::pinned::PinnedDefinitions;

/// Logs one `tracing::warn!` per degraded entry (named, with its skip counts by reason and its
/// model count) and attaches `per_catalog` to `service` - the shared tail of `catalog.rs`'s
/// `start_composed`'s `Mixed` arm, pulled out only to keep that function under the line cap.
pub(crate) fn warn_degraded_and_attach_status<S>(service: &S, per_catalog: Vec<sutura_domain::pinned::PerCatalogStatus>)
where
    S: sutura_app::surface::Surface,
{
    for entry in &per_catalog {
        if entry.degraded() {
            let by_reason = entry
                .status()
                .counts()
                .iter()
                .map(|(reason, count)| format!("{reason}={count}"))
                .collect::<Vec<_>>()
                .join(", ");
            tracing::warn!(
                catalog = entry.name(),
                total_dropped = entry.status().total(),
                models = entry.status().models(),
                "catalog degraded: kept zero models ({by_reason}) - run `sutura catalog-status` for details"
            );
        }
    }
    service.set_per_catalog_status(per_catalog);
}

/// One opened catalog inside a [`super::OpenedCatalogs::Mixed`] deployment, paired with its
/// configured `catalogs.<name>.precedence` weight.
#[derive(Debug)]
pub(crate) struct MixedEntry {
    pub(crate) name: String,
    pub(crate) precedence: CatalogPrecedence,
    pub(crate) catalog: Arc<MixedCatalog>,
}

/// The single opened catalog types a mixed deployment may combine - one arm per
/// [`super::OpenedCatalogs`] kind except `Mixed` itself, since nesting is meaningless.
#[derive(Debug)]
pub(crate) enum MixedCatalog {
    Markdown(LocalCatalog),
    Okf(sutura_catalog_okf::OkfCatalog),
    DataContract(sutura_catalog_datacontract::DataContractCatalog),
    // Boxed: `DataHubCatalog` grew a `platform_instances: BTreeMap<PlatformInstanceKey, SourceName>` field
    // (`github.com/telekom/sutura#2141`), which otherwise makes this the largest variant by a
    // wide margin and would size every `MixedCatalog` value - including the common ones this
    // match handles far more often - to the DataHub variant's own footprint
    // (`clippy::large_enum_variant`). One heap allocation per DataHub catalog open, not per match.
    #[cfg(feature = "datahub")]
    Datahub(Box<sutura_catalog_datahub::DataHubCatalog<sutura_catalog_datahub::http::HttpAspectReader>>),
    #[cfg(feature = "openmetadata")]
    Openmetadata(sutura_catalog_openmetadata::OpenMetadataCatalog<sutura_catalog_openmetadata::http::HttpSnapshotReader>),
    #[cfg(feature = "cube")]
    Cube(sutura_catalog_cube::CubeCatalog<sutura_catalog_cube::http::HttpMetaReader>),
    #[cfg(feature = "openapi")]
    OpenApi(Box<crate::openapi::OpenApiSource>),
    #[cfg(feature = "foundry")]
    Foundry(sutura_catalog_foundry::FoundryCatalog<sutura_catalog_foundry::http::HttpOntologyReader>),
    // Boxed: the reader, its token source and the binding table make this one of the largest variants.
    #[cfg(feature = "entropy")]
    Entropy(Box<sutura_catalog_entropy::catalog::EntropyCatalog>),
    #[cfg(feature = "rdbms")]
    Rdbms(native::Rdbms),
}

/// A loaded RDBMS entry's native dictionary authority, when it declares one - `Infallible` so a
/// build without `rdbms` still compiles `MixedCatalog::load`'s signature, never constructing one.
#[cfg(feature = "rdbms")]
type NativeAllowlist = sutura_catalog_rdbms::NativeAllowlist;
#[cfg(not(feature = "rdbms"))]
type NativeAllowlist = core::convert::Infallible;

/// A catalog entry's load result before composition - Markdown stays unlinked so its declarations
/// can still resolve against every other contributor in the mix, exactly as the rdbms+markdown-only
/// path this generalizes did via `read_unlinked` (ADR `20261111160749`); every other kind self-links.
#[derive(Debug)]
enum Loaded {
    Linked(PinnedDefinitions),
    Unlinked(UnlinkedContribution),
}

/// One mixed-kind catalog's load result: its bundle, plus a native dictionary authority when the
/// entry is an RDBMS catalog that declares one.
type MixedLoad = Result<(Loaded, Option<NativeAllowlist>), String>;

impl MixedCatalog {
    fn definitions_bound(&self) -> DefinitionsByteBound {
        use sutura_domain::pinned::SemanticCatalog as _;
        match self {
            Self::Markdown(catalog) => catalog.definitions_bound(),
            Self::Okf(catalog) => catalog.definitions_bound(),
            Self::DataContract(catalog) => catalog.definitions_bound(),
            #[cfg(feature = "datahub")]
            Self::Datahub(catalog) => catalog.definitions_bound(),
            #[cfg(feature = "openmetadata")]
            Self::Openmetadata(catalog) => catalog.definitions_bound(),
            #[cfg(feature = "cube")]
            Self::Cube(catalog) => catalog.definitions_bound(),
            #[cfg(feature = "openapi")]
            Self::OpenApi(catalog) => catalog.definitions_bound(),
            #[cfg(feature = "foundry")]
            Self::Foundry(catalog) => catalog.definitions_bound(),
            #[cfg(feature = "entropy")]
            Self::Entropy(catalog) => catalog.definitions_bound(),
            #[cfg(feature = "rdbms")]
            Self::Rdbms(catalog) => catalog.definitions_bound(),
        }
    }

    /// What this one entry's last load dropped - `github.com/telekom/sutura#2138` part d, the same
    /// per-kind dispatch [`Self::definitions_bound`] already holds.
    pub(crate) fn load_status(&self) -> sutura_domain::pinned::CatalogLoadStatus {
        use sutura_domain::pinned::SemanticCatalog as _;
        match self {
            Self::Markdown(catalog) => catalog.load_status(),
            Self::Okf(catalog) => catalog.load_status(),
            Self::DataContract(catalog) => catalog.load_status(),
            #[cfg(feature = "datahub")]
            Self::Datahub(catalog) => catalog.load_status(),
            #[cfg(feature = "openmetadata")]
            Self::Openmetadata(catalog) => catalog.load_status(),
            #[cfg(feature = "cube")]
            Self::Cube(catalog) => catalog.load_status(),
            #[cfg(feature = "openapi")]
            Self::OpenApi(catalog) => catalog.load_status(),
            #[cfg(feature = "foundry")]
            Self::Foundry(catalog) => catalog.load_status(),
            #[cfg(feature = "entropy")]
            Self::Entropy(catalog) => catalog.load_status(),
            #[cfg(feature = "rdbms")]
            Self::Rdbms(catalog) => catalog.load_status(),
        }
    }

    /// Loads this one catalog - Markdown stays unlinked so it keeps composing over every other
    /// contributor's models, and an RDBMS entry loads through `load_with_allowlist`, so
    /// `load_mixed` can still check every model in the mix against its native dictionary
    /// authority, the one check this general path preserves from the path it replaces.
    fn load(&self) -> MixedLoad {
        use sutura_domain::pinned::SemanticCatalog as _;
        match self {
            Self::Markdown(catalog) => catalog
                .read_unlinked()
                .map(|contribution| (Loaded::Unlinked(contribution), None))
                .map_err(|cause| flatten(&cause)),
            Self::Okf(catalog) => catalog
                .load()
                .map(|bundle| (Loaded::Linked(bundle), None))
                .map_err(|cause| flatten(&cause)),
            Self::DataContract(catalog) => catalog
                .load()
                .map(|bundle| (Loaded::Linked(bundle), None))
                .map_err(|cause| flatten(&cause)),
            #[cfg(feature = "datahub")]
            Self::Datahub(catalog) => catalog
                .load()
                .map(|bundle| (Loaded::Linked(bundle), None))
                .map_err(|cause| flatten(&cause)),
            #[cfg(feature = "openmetadata")]
            Self::Openmetadata(catalog) => catalog
                .load()
                .map(|bundle| (Loaded::Linked(bundle), None))
                .map_err(|cause| flatten(&cause)),
            #[cfg(feature = "cube")]
            Self::Cube(catalog) => catalog
                .load()
                .map(|bundle| (Loaded::Linked(bundle), None))
                .map_err(|cause| flatten(&cause)),
            #[cfg(feature = "openapi")]
            Self::OpenApi(catalog) => catalog
                .load()
                .map(|bundle| (Loaded::Linked(bundle), None))
                .map_err(|cause| flatten(&cause)),
            #[cfg(feature = "foundry")]
            Self::Foundry(catalog) => catalog
                .load()
                .map(|bundle| (Loaded::Linked(bundle), None))
                .map_err(|cause| flatten(&cause)),
            #[cfg(feature = "entropy")]
            Self::Entropy(catalog) => catalog
                .load()
                .map(|bundle| (Loaded::Linked(bundle), None))
                .map_err(|cause| flatten(&cause)),
            #[cfg(feature = "rdbms")]
            Self::Rdbms(catalog) => catalog
                .load_with_allowlist()
                .map(|(bundle, allowlist)| (Loaded::Linked(bundle), allowlist))
                .map_err(|cause| flatten(&cause)),
        }
    }
}

/// Opens every declared entry of a multi-kind deployment, each through its own single-kind opener,
/// paired with its configured `catalogs.<name>.precedence` weight.
pub(crate) fn open_mixed_catalogs(
    catalogs: &sutura_config::Catalogs,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<OpenedCatalogs, String> {
    #[cfg(not(any(
        feature = "datahub",
        feature = "openmetadata",
        feature = "cube",
        feature = "openapi",
        feature = "entropy"
    )))]
    let _: Option<&sutura_tls::Declared> = outbound;
    #[cfg(feature = "rdbms")]
    refuse_oracle_dictionaries(catalogs, cfg!(feature = "oracle"))?;
    let entries = catalogs
        .each()
        .map(|settings| {
            let catalog = match settings.kind() {
                sutura_config::CatalogKind::Markdown => MixedCatalog::Markdown(open_one_markdown_catalog(settings)?),
                sutura_config::CatalogKind::Okf => MixedCatalog::Okf(open_one_okf_catalog(settings)?),
                sutura_config::CatalogKind::DataContract => MixedCatalog::DataContract(open_one_data_contract_catalog(settings)?),
                #[cfg(feature = "datahub")]
                sutura_config::CatalogKind::Datahub => {
                    MixedCatalog::Datahub(Box::new(open_one_datahub_catalog(settings, outbound)?))
                }
                #[cfg(not(feature = "datahub"))]
                sutura_config::CatalogKind::Datahub => {
                    return Err(String::from(
                        "catalog.kind: datahub names a metadata adapter this binary was not built to link - build \
                         sutura-cli with --features datahub, or declare markdown catalogs",
                    ));
                }
                #[cfg(feature = "openmetadata")]
                sutura_config::CatalogKind::Openmetadata => {
                    MixedCatalog::Openmetadata(open_one_openmetadata_catalog(settings, outbound)?)
                }
                #[cfg(not(feature = "openmetadata"))]
                sutura_config::CatalogKind::Openmetadata => {
                    return Err(String::from(
                        "catalog.kind: openmetadata names a metadata adapter this binary was not built to link - \
                         build sutura-cli with --features openmetadata, or declare markdown catalogs",
                    ));
                }
                #[cfg(feature = "cube")]
                sutura_config::CatalogKind::Cube => MixedCatalog::Cube(open_one_cube_catalog(settings, outbound)?),
                #[cfg(not(feature = "cube"))]
                sutura_config::CatalogKind::Cube => {
                    return Err(String::from(
                        "catalog.kind: cube names a metadata adapter this binary was not built to link - \
                         build sutura-cli with --features cube, or declare markdown catalogs",
                    ));
                }
                #[cfg(feature = "openapi")]
                sutura_config::CatalogKind::OpenApi => MixedCatalog::OpenApi(Box::new(crate::openapi::open(settings, outbound)?)),
                #[cfg(not(feature = "openapi"))]
                sutura_config::CatalogKind::OpenApi => {
                    return Err(String::from(
                        "catalog.kind: openapi names an EXPERIMENTAL metadata adapter this binary was not built to link - \
                         build sutura-cli with --features openapi, or declare markdown catalogs",
                    ));
                }
                #[cfg(feature = "foundry")]
                sutura_config::CatalogKind::Foundry => MixedCatalog::Foundry(open_one_foundry_catalog(settings, outbound)?),
                #[cfg(not(feature = "foundry"))]
                sutura_config::CatalogKind::Foundry => {
                    return Err(String::from(
                        "catalog.kind: foundry names an EXPERIMENTAL metadata adapter this binary was not built to link - \
                         build sutura-cli with --features foundry, or declare markdown catalogs",
                    ));
                }
                #[cfg(feature = "rdbms")]
                sutura_config::CatalogKind::Rdbms => {
                    // A mixed deployment keeps the restriction the single-kind `native::open` path
                    // (replaced by this general one) held: RDBMS only joins a mix as a declared
                    // native dictionary selection, never the live documentation-schema reader, so a
                    // mix's RDBMS contribution is always the physical dictionary a native allowlist
                    // can check every other contributor's models against (`load_mixed` below) -
                    // `github.com/telekom/sutura#2127`.
                    if settings.rdbms().is_none_or(|rdbms| rdbms.native_selection().is_none()) {
                        return Err(format!(
                            "`catalogs.{}` is `kind: rdbms` in a mixed-kind deployment without a native dictionary \
                             selection - a mixed deployment only accepts RDBMS as a declared native selection; \
                             declare `catalogs.{}.rdbms.native_selection` or keep this catalog's kind alone",
                            settings.name(),
                            settings.name()
                        ));
                    }
                    MixedCatalog::Rdbms(open_one_rdbms_catalog(settings)?)
                }
                #[cfg(not(feature = "rdbms"))]
                sutura_config::CatalogKind::Rdbms => {
                    return Err(String::from(
                        "catalog.kind: rdbms names a metadata adapter this binary was not built to link - build \
                         sutura-cli with --features rdbms, or declare markdown catalogs",
                    ));
                }
                #[cfg(feature = "entropy")]
                sutura_config::CatalogKind::Entropy => {
                    MixedCatalog::Entropy(Box::new(open_one_entropy_catalog(settings, outbound)?))
                }
                #[cfg(not(feature = "entropy"))]
                sutura_config::CatalogKind::Entropy => {
                    return Err(String::from(
                        "catalog.kind: entropy requires a binary built with the entropy feature",
                    ));
                }
            };
            Ok(MixedEntry {
                name: settings.name().to_string(),
                precedence: settings.precedence(),
                catalog: Arc::new(catalog),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(OpenedCatalogs::Mixed(entries))
}

/// A local provider searches only the models captured during this load.
enum SnapshotSearch {
    Local(Vec<sutura_domain::catalog::Model>),
    Unavailable,
}

impl sutura_domain::catalog::CatalogSearch for SnapshotSearch {
    type Error = std::io::Error;

    fn search(
        &self,
        request: &sutura_domain::catalog::CatalogSearchRequest,
        deadline: sutura_domain::warehouse::deadline::Deadline,
    ) -> Result<sutura_domain::catalog::CatalogSearchPage, Self::Error> {
        match self {
            Self::Local(models) => sutura_catalog_local::search_loaded(models, request, deadline).map_err(std::io::Error::other),
            Self::Unavailable => Err(std::io::Error::other("native search is unavailable")),
        }
    }
}

/// Loads every entry of a mixed deployment and composes them weighted by each entry's configured
/// precedence - a higher weight's definition silently wins a collision, equal weight on an actual
/// collision is a typed refusal naming both sources, per `sutura_app::assemble::assemble_weighted_bounded`.
/// Markdown entries stay unlinked through this load, so they keep composing over models declared
/// by every other kind in the mix (the #2127 motivating case) rather than needing to stand alone.
///
/// Any RDBMS entry's native dictionary authority allowlist (if declared) is still checked against
/// every model in the composed mix, linked or unlinked - the one check this general path keeps
/// from the rdbms+markdown-only path it replaces.
/// [`load_mixed`]'s own result shape, named once so neither it nor its callers repeat the tuple -
/// `clippy::type_complexity` holds the line at one written-out nesting.
pub(crate) type MixedLoadWithStatus = Result<(PinnedDefinitions, Vec<sutura_domain::pinned::PerCatalogStatus>), String>;

pub(crate) fn load_mixed(entries: &[MixedEntry]) -> MixedLoadWithStatus {
    load_mixed_with_ownership(entries).map(|(bundle, status, _ownership, _providers)| (bundle, status))
}

pub(crate) type SearchParts = (
    PinnedDefinitions,
    sutura_app::catalog_search_identity::SearchOwnership,
    Vec<sutura_app::catalog_search::SearchProvider>,
);
pub(crate) type MixedSearchParts = (
    PinnedDefinitions,
    Vec<sutura_domain::pinned::PerCatalogStatus>,
    sutura_app::catalog_search_identity::SearchOwnership,
    Vec<sutura_app::catalog_search::SearchProvider>,
);
pub(super) type MarkdownSearchLoad = Result<SearchParts, String>;
type MixedSearchLoad = Result<MixedSearchParts, String>;

/// Capture each loaded contribution before homogeneous composition.
pub(crate) fn load_local_with_ownership<C>(catalogs: &[C]) -> MarkdownSearchLoad
where
    C: sutura_domain::pinned::SemanticCatalog,
{
    load_homogeneous(catalogs, |_catalog, bundle, name| local_provider(bundle, name))
}

fn local_provider(bundle: &PinnedDefinitions, name: &str) -> sutura_app::catalog_search::SearchProvider {
    let models = bundle.definitions().models().values().cloned().collect();
    sutura_app::catalog_search::SearchProvider::new(String::from(name), Arc::new(SnapshotSearch::Local(models)))
}

#[cfg(any(feature = "openmetadata", feature = "datahub"))]
fn unavailable_provider(name: &str) -> sutura_app::catalog_search::SearchProvider {
    sutura_app::catalog_search::SearchProvider::new(String::from(name), Arc::new(SnapshotSearch::Unavailable))
}

pub(super) fn loaded_catalog_name(bundle: &PinnedDefinitions) -> Result<&str, String> {
    let entries = bundle.manifest().entries();
    if entries.len() != 1 {
        return Err(String::from("one loaded catalog must have one contributor"));
    }
    entries
        .keys()
        .next()
        .map(sutura_domain::model::SourceName::as_str)
        .ok_or_else(|| String::from("one loaded catalog must have one contributor"))
}

#[cfg(feature = "rdbms")]
type SnapshotProviders = (
    sutura_app::catalog_search_identity::SearchOwnership,
    Vec<sutura_app::catalog_search::SearchProvider>,
);

#[cfg(feature = "rdbms")]
pub(super) fn snapshot_providers(bundles: &[PinnedDefinitions]) -> Result<SnapshotProviders, String> {
    let mut ownership = sutura_app::catalog_search_identity::SearchOwnership::default();
    let mut providers = Vec::with_capacity(bundles.len());
    for bundle in bundles {
        let name = loaded_catalog_name(bundle)?;
        ownership
            .record(name, bundle.definitions().models().values())
            .map_err(|cause| flatten(&cause))?;
        providers.push(local_provider(bundle, name));
    }
    Ok((ownership, providers))
}

fn load_homogeneous<C>(
    catalogs: &[C],
    provider: impl Fn(&C, &PinnedDefinitions, &str) -> sutura_app::catalog_search::SearchProvider,
) -> MarkdownSearchLoad
where
    C: sutura_domain::pinned::SemanticCatalog,
{
    use sutura_domain::pinned::SemanticCatalog;
    let bound = DefinitionsByteBound::composed(catalogs.iter().map(SemanticCatalog::definitions_bound));
    let mut bundles = Vec::with_capacity(catalogs.len());
    let mut ownership = sutura_app::catalog_search_identity::SearchOwnership::default();
    let mut providers = Vec::with_capacity(catalogs.len());
    for catalog in catalogs {
        let bundle = catalog.load().map_err(|cause| flatten(&cause))?;
        let name = loaded_catalog_name(&bundle)?;
        ownership
            .record(name, bundle.definitions().models().values())
            .map_err(|cause| flatten(&cause))?;
        providers.push(provider(catalog, &bundle, name));
        bundles.push(bundle);
    }
    let bundle = assemble::assemble_bounded(&bundles, bound).map_err(|cause| flatten(&cause))?;
    Ok((bundle, ownership, providers))
}

#[cfg(feature = "openmetadata")]
pub(crate) fn load_openmetadata_with_ownership(
    catalogs: &[sutura_catalog_openmetadata::OpenMetadataCatalog<sutura_catalog_openmetadata::http::HttpSnapshotReader>],
) -> MarkdownSearchLoad {
    load_homogeneous(catalogs, |catalog, _bundle, name| match catalog.search_provider() {
        Ok(provider) => sutura_app::catalog_search::SearchProvider::new(String::from(name), Arc::new(provider)),
        Err(_cause) => unavailable_provider(name),
    })
}

#[cfg(feature = "datahub")]
pub(crate) fn load_datahub_with_ownership(
    catalogs: &[sutura_catalog_datahub::DataHubCatalog<sutura_catalog_datahub::http::HttpAspectReader>],
) -> MarkdownSearchLoad {
    load_homogeneous(catalogs, |catalog, _bundle, name| match catalog.search_provider() {
        Ok(provider) => sutura_app::catalog_search::SearchProvider::new(String::from(name), Arc::new(provider)),
        Err(_cause) => unavailable_provider(name),
    })
}

/// Loads and captures model ownership in the same pass used for composition.
pub(crate) fn load_mixed_with_ownership(entries: &[MixedEntry]) -> MixedSearchLoad {
    let bound = DefinitionsByteBound::composed(entries.iter().map(|entry| entry.catalog.definitions_bound()));
    let mut bundles = Vec::with_capacity(entries.len());
    let mut unlinked = Vec::new();
    let mut allowlists: Vec<NativeAllowlist> = Vec::new();
    // `github.com/telekom/sutura#2142` follow-up: each entry's own model count and load status,
    // captured in this same loop so a `Mixed` deployment can report per-catalog detail without a
    // second load - `entry.catalog.load_status()` just reads back what the `load()` call above
    // already recorded, never dialling out again.
    let mut per_catalog = Vec::with_capacity(entries.len());
    let mut ownership = sutura_app::catalog_search_identity::SearchOwnership::default();
    let mut providers = Vec::with_capacity(entries.len());
    for entry in entries {
        let (loaded, allowlist) = entry.catalog.load()?;
        record_allowlist(&mut allowlists, allowlist)?;
        let local = match entry.catalog.as_ref() {
            #[cfg(feature = "datahub")]
            MixedCatalog::Datahub(_) => false,
            #[cfg(feature = "openmetadata")]
            MixedCatalog::Openmetadata(_) => false,
            _ => true,
        };
        let (models, loaded_models) = match &loaded {
            Loaded::Linked(bundle) => {
                let models = bundle.definitions().models();
                ownership
                    .record(&entry.name, models.values())
                    .map_err(|cause| flatten(&cause))?;
                (models.len(), local.then(|| models.values().cloned().collect()))
            }
            Loaded::Unlinked(contribution) => {
                let models = contribution.models();
                ownership.record(&entry.name, models).map_err(|cause| flatten(&cause))?;
                (models.len(), local.then(|| models.to_vec()))
            }
        };
        let provider = match entry.catalog.as_ref() {
            #[cfg(feature = "datahub")]
            MixedCatalog::Datahub(catalog) => match catalog.search_provider() {
                Ok(provider) => sutura_app::catalog_search::SearchProvider::new(entry.name.clone(), Arc::new(provider)),
                Err(_cause) => unavailable_provider(&entry.name),
            },
            #[cfg(feature = "openmetadata")]
            MixedCatalog::Openmetadata(catalog) => match catalog.search_provider() {
                Ok(provider) => sutura_app::catalog_search::SearchProvider::new(entry.name.clone(), Arc::new(provider)),
                Err(_cause) => unavailable_provider(&entry.name),
            },
            _ => sutura_app::catalog_search::SearchProvider::new(
                entry.name.clone(),
                Arc::new(loaded_models.map_or(SnapshotSearch::Unavailable, SnapshotSearch::Local)),
            ),
        };
        providers.push((entry.precedence, provider));
        per_catalog.push(sutura_domain::pinned::PerCatalogStatus::new(
            entry.name.clone(),
            entry.catalog.load_status().with_model_count(models),
        ));
        match loaded {
            Loaded::Linked(bundle) => bundles.push((bundle, entry.precedence)),
            Loaded::Unlinked(contribution) => unlinked.push((contribution, entry.precedence)),
        }
    }
    #[cfg(feature = "rdbms")]
    for allowlist in &allowlists {
        for model in bundles
            .iter()
            .flat_map(|(bundle, _)| bundle.definitions().models().values())
            .chain(unlinked.iter().flat_map(|(contribution, _)| contribution.models()))
        {
            allowlist.check_model(model).map_err(|cause| flatten(&cause))?;
        }
    }
    let composed = assemble::assemble_weighted_bounded(&bundles, &unlinked, bound).map_err(|cause| flatten(&cause))?;
    providers.sort_by(|(left, _), (right, _)| right.cmp(left));
    Ok((
        composed,
        per_catalog,
        ownership,
        providers.into_iter().map(|(_, provider)| provider).collect(),
    ))
}

/// Folds one entry's loaded native dictionary authority (if it declared one) into the running set,
/// refusing a second authority declared for the same source. A no-op without `rdbms` - `allowlist`
/// is always `None` there (`NativeAllowlist` is `Infallible`), so this keeps that case from needing
/// a discard at every call site.
#[cfg(feature = "rdbms")]
fn record_allowlist(allowlists: &mut Vec<NativeAllowlist>, allowlist: Option<NativeAllowlist>) -> Result<(), String> {
    let Some(allowlist) = allowlist else {
        return Ok(());
    };
    if allowlists
        .iter()
        .any(|known: &NativeAllowlist| known.source() == allowlist.source())
    {
        return Err(format!(
            "source {} has more than one native dictionary authority",
            allowlist.source()
        ));
    }
    allowlists.push(allowlist);
    Ok(())
}

#[cfg(not(feature = "rdbms"))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "mirrors the rdbms-enabled signature above, the shared call site's single `?`"
)]
#[expect(
    clippy::missing_const_for_fn,
    reason = "mirrors the rdbms-enabled signature above, which cannot be const"
)]
fn record_allowlist(_allowlists: &mut Vec<NativeAllowlist>, _allowlist: Option<NativeAllowlist>) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests;
