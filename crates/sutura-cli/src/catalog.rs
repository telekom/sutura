//! Catalog opening: how the declared `catalogs:` become the one bundle this build serves.
//!
//! Split out of `main.rs` (a file kept under the thousand-line limit by this very split) and of
//! `sutura-config` (which cannot see which adapter a binary links). What kind each entry is and
//! whether this build can open it is a property of the composition root, so it lives here.
//!
//! **It is the ONE opener, shared by both composition roots** - `crate::serve` and `crate::mcp`
//! each call `open_catalog`/`load` rather than keeping a second, parallel version, and this
//! module lives at the crate root (moved out of `serve` in issue #970) so nothing below one root
//! can drift from what the other serves. `sutura mcp` used to open only a directory argument and
//! ignore `catalogs:`.
//!
//! A deployment may declare catalogs of more than one kind. Each entry's `precedence` (defaulting
//! per `CatalogKind::default_precedence`) resolves a collision between two contributors defining
//! the same metric or element: the higher weight's definition is kept, silently - equal weight on
//! an actual collision is a typed startup refusal naming both sources and the entity
//! (`sutura_app::assemble::CompositionError::MetricCollision`/`ElementCollision`). Each adapter
//! retains its own type-level KIND and capability declaration; the mixed path opens every entry
//! through its single-kind opener and composes the loaded bundles with
//! [`sutura_app::assemble::assemble_weighted_bounded`] - see
//! `docs/adr/20261201063930-mixed-catalog-precedence.md`.

use std::path::PathBuf;

#[cfg(feature = "datahub")]
mod datahub;
#[cfg(feature = "datahub")]
use datahub::open_one_datahub_catalog;
#[cfg(feature = "rdbms")]
mod descriptions;
#[cfg(feature = "entropy")]
mod entropy;
pub(crate) mod mixed;
mod raw_sql;

#[cfg(test)]
use raw_sql::raw_capable;
#[cfg(feature = "rdbms")]
mod native;
#[cfg(feature = "rdbms")]
mod rdbms;
#[cfg(feature = "rdbms")]
use rdbms::open_one_rdbms_catalog;

#[cfg(feature = "rdbms")]
pub(crate) use mixed::MixedCatalog;
pub(crate) use mixed::MixedEntry;

use sutura_app::assemble;
use sutura_app::surface::Surface as _;
use sutura_catalog_local::LocalCatalog;
use sutura_domain::catalog::DefinitionsByteBound;
use sutura_domain::pinned::{PinnedDefinitions, SemanticCatalog};
use sutura_http::LocalService;

pub(crate) mod foundry;

/// The service either composition root builds over one opened catalog kind.
///
/// Named because the concrete type is over `clippy::type_complexity`: the warehouse and the broker
/// stay generic - `crate::serve` erases both behind `Arc<dyn Surface>`, `crate::mcp` keeps the
/// concrete type over one warehouse - and the sink and the combiner are this binary's own fixed
/// choice, the same split `crate::commands::Composed` makes for the broker `serve` never varies.
pub(crate) type Started<W, B> = LocalService<W, sutura_runtime::TracingAuditSink, B, sutura_exec_datafusion::DataFusionCombiner>;

/// Which monomorphic vector of catalogs this build opened - see the module header for why this is
/// not one generic catalog type the way `OpenedSources` is one generic `Warehouse`.
#[derive(Debug)]
pub(crate) enum OpenedCatalogs {
    #[cfg(feature = "entropy")]
    Entropy(Vec<sutura_catalog_entropy::catalog::EntropyCatalog>),
    Markdown(Vec<LocalCatalog>),
    #[cfg(feature = "datahub")]
    Datahub(Vec<sutura_catalog_datahub::DataHubCatalog<sutura_catalog_datahub::http::HttpAspectReader>>),
    /// A directory of OKF Table Schema descriptors - `#970`. `sutura-catalog-okf` is an
    /// unconditional dependency of this build (pure directory read, no TLS - the same shape
    /// `sutura-catalog-local` holds), so `catalog.kind: okf` is openable by every build of this
    /// binary.
    Okf(Vec<sutura_catalog_okf::OkfCatalog>),
    /// An `OpenMetadata` deployment, behind this crate's default-off `openmetadata` feature - see
    /// `Cargo.toml` for why it is default-off (artefact: it links an outbound TLS stack).
    #[cfg(feature = "openmetadata")]
    Openmetadata(Vec<sutura_catalog_openmetadata::OpenMetadataCatalog<sutura_catalog_openmetadata::http::HttpSnapshotReader>>),
    /// A Cube metadata API, behind this crate's default-off `cube` feature, for the `openmetadata`
    /// arm's reason: it links an outbound TLS stack.
    #[cfg(feature = "cube")]
    Cube(Vec<sutura_catalog_cube::CubeCatalog<sutura_catalog_cube::http::HttpMetaReader>>),
    /// EXPERIMENTAL: an `OpenAPI`-described metadata API, behind the default-off `openapi` feature.
    #[cfg(feature = "openapi")]
    OpenApi(Vec<crate::openapi::OpenApiSource>),
    /// EXPERIMENTAL: a Foundry ontology, behind this crate's default-off `foundry` feature.
    #[cfg(feature = "foundry")]
    Foundry(Vec<sutura_catalog_foundry::FoundryCatalog<sutura_catalog_foundry::http::HttpOntologyReader>>),
    /// A directory of ODCS v3 data-contract documents - `#973`. `sutura-catalog-datacontract` is an
    /// unconditional dependency of this build (pure directory read, no TLS - the same shape
    /// `sutura-catalog-okf` holds), so `catalog.kind: datacontract` is openable by every build of
    /// this binary.
    DataContract(Vec<sutura_catalog_datacontract::DataContractCatalog>),
    /// A live RDBMS dictionary, behind this crate's default-off `rdbms` feature - see
    /// `Cargo.toml` for why it is default-off (artefact: its reader links outbound TLS). Opened over
    /// a Postgres documentation schema, or an Oracle one behind `oracle`, by
    /// [`sutura_catalog_rdbms::AnyDictionaryReader`].
    #[cfg(feature = "rdbms")]
    Rdbms(Vec<native::Rdbms>),
    /// More than one declared `catalog.kind` - see the module header for how precedence resolves a
    /// collision between contributors.
    Mixed(Vec<MixedEntry>),
}

/// Opens every catalog the settings declare.
///
/// Every declared entry must share ONE `sutura_config::CatalogKind` - a deployment naming both a
/// `markdown` and a `datahub` catalog is refused here, for the reason the module header gives; the
/// same shape `crate::open_engine`'s `one_kind` already holds for `sources:`.
///
/// **`outbound` is `security.outbound.transport_anchors`, resolved ONCE by `main` at boot and
/// handed here** so the `datahub` catalog reader verifies its endpoint against the SAME CA set the
/// `bigquery` source wire is verified against - the composition-root decision `main.rs` states. A
/// `markdown` catalog reads files and never dials, so only the `Datahub` arm consumes it; `None`
/// leaves the reader on `ureq`'s compiled-in roots, the behaviour before `security.outbound`.
pub(crate) fn open_catalog(
    catalogs: &sutura_config::Catalogs,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<OpenedCatalogs, String> {
    #[cfg(feature = "rdbms")]
    if catalogs
        .each()
        .any(|entry| entry.rdbms().is_some_and(|rdbms| !rdbms.descriptions_from().is_empty()))
    {
        return descriptions::open(catalogs, outbound);
    }
    open_catalog_without_descriptions(catalogs, outbound)
}

fn open_catalog_without_descriptions(
    catalogs: &sutura_config::Catalogs,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<OpenedCatalogs, String> {
    let mut kinds = catalogs.each().map(sutura_config::CatalogSettings::kind);
    // `Catalogs::parse` refuses an empty list, so there is always a first kind - the `ok_or_else`
    // below is unreachable in practice and named rather than `unwrap`, which this workspace denies.
    let first = kinds
        .next()
        .ok_or_else(|| String::from("this catalog declares no entries, which Catalogs::parse should already have refused"))?;
    if kinds.any(|kind| kind != first) {
        return mixed::open_mixed_catalogs(catalogs, outbound);
    }
    match first {
        sutura_config::CatalogKind::Markdown => Ok(OpenedCatalogs::Markdown(
            catalogs
                .each()
                .map(open_one_markdown_catalog)
                .collect::<Result<Vec<_>, String>>()?,
        )),
        // `Okf` and `DataContract` are unconditional dependencies of this build, so their arms are
        // always linked.
        sutura_config::CatalogKind::Okf => Ok(OpenedCatalogs::Okf(
            catalogs
                .each()
                .map(open_one_okf_catalog)
                .collect::<Result<Vec<_>, String>>()?,
        )),
        sutura_config::CatalogKind::DataContract => Ok(OpenedCatalogs::DataContract(
            catalogs
                .each()
                .map(open_one_data_contract_catalog)
                .collect::<Result<Vec<_>, String>>()?,
        )),

        sutura_config::CatalogKind::Datahub => open_datahub_catalogs(catalogs, outbound),
        // `Openmetadata` is openable behind the `openmetadata` feature; a build without it gets
        // the not-linked refusal `open_openmetadata_catalogs` returns.
        sutura_config::CatalogKind::Openmetadata => open_openmetadata_catalogs(catalogs, outbound),
        sutura_config::CatalogKind::Cube => open_cube_catalogs(catalogs, outbound),
        #[cfg(feature = "openapi")]
        sutura_config::CatalogKind::OpenApi => catalogs
            .each()
            .map(|settings| crate::openapi::open(settings, outbound))
            .collect::<Result<Vec<_>, String>>()
            .map(OpenedCatalogs::OpenApi),
        #[cfg(not(feature = "openapi"))]
        sutura_config::CatalogKind::OpenApi => Err(String::from(
            "catalog.kind: openapi names an EXPERIMENTAL metadata adapter this binary was not built to link - \
             build sutura-cli with --features openapi, or declare markdown catalogs",
        )),
        #[cfg(feature = "entropy")]
        sutura_config::CatalogKind::Entropy => catalogs
            .each()
            .map(|entry| entropy::open(entry, outbound))
            .collect::<Result<Vec<_>, _>>()
            .map(OpenedCatalogs::Entropy),
        #[cfg(not(feature = "entropy"))]
        sutura_config::CatalogKind::Entropy => Err(String::from(
            "catalog.kind: entropy requires a binary built with the entropy feature",
        )),
        sutura_config::CatalogKind::Foundry => foundry::open_foundry_catalogs(catalogs, outbound),
        // `Rdbms` is openable behind the `rdbms` feature; a build without it gets the not-linked
        // refusal `open_rdbms_catalogs` returns, which names the feature.
        sutura_config::CatalogKind::Rdbms => {
            refuse_oracle_dictionaries(catalogs, cfg!(feature = "oracle"))?;
            open_rdbms_catalogs(catalogs)
        }
    }
}

/// Loads every opened catalog and composes them into one pinned bundle, without the search parts.
///
/// **A boot that serves does not call this**: [`load_for_serving`] is the one load `sutura serve`
/// and `sutura mcp` make, and the bundle it returns is the one [`start_composed`] serves. This
/// bundle-only load is for the callers that read a catalog and never serve it (a reading worker,
/// the status report, tests).
pub(crate) fn load(catalogs: &OpenedCatalogs) -> Result<PinnedDefinitions, String> {
    let started = std::time::Instant::now();
    tracing::info!(phase = "catalog_load", "catalog startup phase started");
    let result = match catalogs {
        OpenedCatalogs::Markdown(catalogs) => load_each(catalogs),
        #[cfg(feature = "datahub")]
        OpenedCatalogs::Datahub(catalogs) => load_each(catalogs),
        OpenedCatalogs::Okf(catalogs) => load_each(catalogs),
        #[cfg(feature = "openmetadata")]
        OpenedCatalogs::Openmetadata(catalogs) => load_each(catalogs),
        #[cfg(feature = "cube")]
        OpenedCatalogs::Cube(catalogs) => load_each(catalogs),
        #[cfg(feature = "openapi")]
        OpenedCatalogs::OpenApi(catalogs) => load_each(catalogs),
        #[cfg(feature = "foundry")]
        OpenedCatalogs::Foundry(catalogs) => load_each(catalogs),
        OpenedCatalogs::DataContract(catalogs) => load_each(catalogs),
        #[cfg(feature = "entropy")]
        OpenedCatalogs::Entropy(catalogs) => load_each(catalogs),
        #[cfg(feature = "rdbms")]
        OpenedCatalogs::Rdbms(catalogs) => load_rdbms_only(catalogs),
        OpenedCatalogs::Mixed(entries) => mixed::load_mixed(entries).map(|(bundle, _per_catalog)| bundle),
    };
    tracing::info!(
        phase = "catalog_load",
        elapsed_ms = started.elapsed().as_millis(),
        succeeded = result.is_ok(),
        "catalog startup phase completed"
    );
    result
}

/// Like [`load`], but for an [`OpenedCatalogs::Mixed`] deployment also returns each entry's own
/// model count and load status - `github.com/telekom/sutura#2142` follow-up: the issue's scenario
/// (one empty catalog next to a healthy one of a different kind) is only representable as `Mixed`,
/// so every other variant's Vec is empty, a documented limit rather than an omission.
pub(crate) fn load_with_per_catalog_status(catalogs: &OpenedCatalogs) -> mixed::MixedLoadWithStatus {
    match catalogs {
        OpenedCatalogs::Mixed(entries) => mixed::load_mixed(entries),
        #[cfg(feature = "entropy")]
        OpenedCatalogs::Entropy(entries) => {
            let bound = DefinitionsByteBound::composed(entries.iter().map(SemanticCatalog::definitions_bound));
            let bundles = load_bundles(entries)?;
            let statuses = entries
                .iter()
                .zip(&bundles)
                .map(|(entry, bundle)| {
                    let models = bundle.definitions().models().len();
                    sutura_domain::pinned::PerCatalogStatus::new(
                        entry.name().to_string(),
                        entry.load_status().with_model_count(models),
                    )
                })
                .collect();
            let bundle = assemble::assemble_bounded(&bundles, bound).map_err(|cause| flatten(&cause))?;
            Ok((bundle, statuses))
        }
        other => load(other).map(|bundle| (bundle, Vec::new())),
    }
}

/// Loads a single-kind RDBMS deployment, still checking every declared native dictionary
/// authority against every model in the bundle (same check `load_mixed` applies across kinds).
#[cfg(feature = "rdbms")]
fn load_rdbms_only(catalogs: &[native::Rdbms]) -> Result<PinnedDefinitions, String> {
    let (bundles, bound) = load_rdbms_bundles(catalogs)?;
    assemble::assemble_bounded(&bundles, bound).map_err(|cause| flatten(&cause))
}

#[cfg(feature = "rdbms")]
type RdbmsBundles = (Vec<PinnedDefinitions>, sutura_domain::catalog::DefinitionsByteBound);

#[cfg(feature = "rdbms")]
fn load_rdbms_bundles(catalogs: &[native::Rdbms]) -> Result<RdbmsBundles, String> {
    let bound = DefinitionsByteBound::composed(catalogs.iter().map(SemanticCatalog::definitions_bound));
    let mut bundles = Vec::with_capacity(catalogs.len());
    let mut allowlists = Vec::new();
    for catalog in catalogs {
        let (bundle, allowlist) = catalog.load_with_allowlist().map_err(|cause| flatten(&cause))?;
        if let Some(allowlist) = allowlist {
            if allowlists
                .iter()
                .any(|known: &sutura_catalog_rdbms::NativeAllowlist| known.source() == allowlist.source())
            {
                return Err(format!(
                    "source {} has more than one native dictionary authority",
                    allowlist.source()
                ));
            }
            allowlists.push(allowlist);
        }
        bundles.push(bundle);
    }
    for allowlist in &allowlists {
        for model in bundles.iter().flat_map(|bundle| bundle.definitions().models().values()) {
            allowlist.check_model(model).map_err(|cause| flatten(&cause))?;
        }
    }
    Ok((bundles, bound))
}

#[cfg(feature = "rdbms")]
pub(crate) fn load_rdbms_with_ownership(catalogs: &[native::Rdbms]) -> mixed::MarkdownSearchLoad {
    let (bundles, bound) = load_rdbms_bundles(catalogs)?;
    let (ownership, providers) = mixed::snapshot_providers(&bundles)?;
    let bundle = assemble::assemble_bounded(&bundles, bound).map_err(|cause| flatten(&cause))?;
    Ok((bundle, ownership, providers))
}

/// What every opened catalog's last load dropped, merged - `github.com/telekom/sutura#2138` part
/// d. The one place that reads [`SemanticCatalog::load_status`] off every vector [`OpenedCatalogs`]
/// may hold, `load`'s own per-variant dispatch for the status a load leaves behind rather than the
/// bundle it produces. Cheap and reload-free: each catalog's `load_status` reads back a value its
/// own last [`SemanticCatalog::load`] already recorded, never dialling out again.
pub(crate) fn load_status(catalogs: &OpenedCatalogs) -> sutura_domain::pinned::CatalogLoadStatus {
    fn merged<C>(catalogs: &[C]) -> sutura_domain::pinned::CatalogLoadStatus
    where
        C: SemanticCatalog,
    {
        let mut status = sutura_domain::pinned::CatalogLoadStatus::default();
        for catalog in catalogs {
            status.merge(&catalog.load_status());
        }
        status
    }
    match catalogs {
        OpenedCatalogs::Markdown(catalogs) => merged(catalogs),
        #[cfg(feature = "datahub")]
        OpenedCatalogs::Datahub(catalogs) => merged(catalogs),
        OpenedCatalogs::Okf(catalogs) => merged(catalogs),
        #[cfg(feature = "openmetadata")]
        OpenedCatalogs::Openmetadata(catalogs) => merged(catalogs),
        #[cfg(feature = "cube")]
        OpenedCatalogs::Cube(catalogs) => merged(catalogs),
        #[cfg(feature = "openapi")]
        OpenedCatalogs::OpenApi(catalogs) => merged(catalogs),
        #[cfg(feature = "foundry")]
        OpenedCatalogs::Foundry(catalogs) => merged(catalogs),
        OpenedCatalogs::DataContract(catalogs) => merged(catalogs),
        #[cfg(feature = "entropy")]
        OpenedCatalogs::Entropy(catalogs) => merged(catalogs),
        #[cfg(feature = "rdbms")]
        OpenedCatalogs::Rdbms(catalogs) => merged(catalogs),
        OpenedCatalogs::Mixed(entries) => {
            let mut status = sutura_domain::pinned::CatalogLoadStatus::default();
            for entry in entries {
                status.merge(&entry.catalog.load_status());
            }
            status
        }
    }
}

/// The combiner that runs every stage of a combine on this node.
pub(crate) fn one_node_combiner() -> Result<sutura_exec_datafusion::DataFusionCombiner, String> {
    sutura_exec_datafusion::DataFusionCombiner::new().map_err(|cause| format!("{cause}\ncould not build the federation combiner"))
}

/// Everything one load of the declared catalogs yields, held between the load and the start.
///
/// **The bundle that is validated is the bundle that is served.** The composition root reads the
/// catalogs ONCE with [`load_for_serving`], opens the engines and runs every pre-flight over
/// `bundle`, then hands the whole value to [`start_composed`], which serves that same bundle. There
/// is no second read for a catalog edited in between to differ in, so nothing needs to compare the
/// two.
pub(crate) struct Loaded {
    pub(crate) bundle: PinnedDefinitions,
    per_catalog: Vec<sutura_domain::pinned::PerCatalogStatus>,
    ownership: sutura_app::catalog_search_identity::SearchOwnership,
    providers: Vec<sutura_app::catalog_search::SearchProvider>,
    status: sutura_domain::pinned::CatalogLoadStatus,
}

/// Reads every opened catalog ONCE, composes them, and keeps what the start needs: the ownership
/// and search providers, each catalog's own status and the merged load status.
///
/// # Errors
///
/// Whatever each catalog's `load` refuses, the composition refuses, a mixed deployment's checks
/// refuse (native dictionary authorities, ownership collisions) - the refusals [`load`] and the
/// start's old second load made, now made once.
pub(crate) fn load_for_serving(catalogs: &OpenedCatalogs) -> Result<Loaded, String> {
    let started = std::time::Instant::now();
    tracing::info!(phase = "catalog_load", "catalog startup phase started");
    let result = (|| {
        macro_rules! single {
            ($load:expr) => {
                $load.map(|(bundle, ownership, providers)| (bundle, Vec::new(), ownership, providers))
            };
        }
        let (bundle, per_catalog, ownership, providers) = match catalogs {
            OpenedCatalogs::Markdown(entries) => single!(mixed::load_local_with_ownership(entries)),
            #[cfg(feature = "datahub")]
            OpenedCatalogs::Datahub(entries) => single!(mixed::load_datahub_with_ownership(entries)),
            OpenedCatalogs::Okf(entries) => single!(mixed::load_local_with_ownership(entries)),
            #[cfg(feature = "openmetadata")]
            OpenedCatalogs::Openmetadata(entries) => single!(mixed::load_openmetadata_with_ownership(entries)),
            #[cfg(feature = "cube")]
            OpenedCatalogs::Cube(entries) => single!(mixed::load_local_with_ownership(entries)),
            #[cfg(feature = "openapi")]
            OpenedCatalogs::OpenApi(entries) => single!(mixed::load_local_with_ownership(entries)),
            #[cfg(feature = "foundry")]
            OpenedCatalogs::Foundry(entries) => single!(mixed::load_local_with_ownership(entries)),
            OpenedCatalogs::DataContract(entries) => single!(mixed::load_local_with_ownership(entries)),
            #[cfg(feature = "entropy")]
            OpenedCatalogs::Entropy(entries) => single!(mixed::load_local_with_ownership(entries)),
            #[cfg(feature = "rdbms")]
            OpenedCatalogs::Rdbms(entries) => single!(load_rdbms_with_ownership(entries)),
            OpenedCatalogs::Mixed(entries) => mixed::load_mixed_with_ownership(entries),
        }?;
        let status = load_status(catalogs).with_model_count(bundle.definitions().models().len());
        Ok(Loaded {
            bundle,
            per_catalog,
            ownership,
            providers,
            status,
        })
    })();
    tracing::info!(
        phase = "catalog_load",
        elapsed_ms = started.elapsed().as_millis(),
        succeeded = result.is_ok(),
        "catalog startup phase completed"
    );
    result
}

/// The single place either composition root turns a [`Loaded`] catalog into a serving
/// [`sutura_http::LocalService`].
///
/// **Moved here so `crate::serve` (whose `started` erases the adapter to `Arc<dyn Surface>`)
/// and `crate::mcp` (whose transport wants the concrete type over one warehouse) build the SAME
/// service rather than two copies that could diverge.** `sutura-app` genericises over the catalog
/// type parameter; the adapter `W` and the broker `B` stay this fn's own generics, because the two
/// roots differ on the broker exactly where serve's `shared_identity_service` does - a `bigquery`
/// build attaches the principal-presenting broker and every other shape the static one.
///
/// It does NOT read a catalog: it serves the bundle [`load_for_serving`] returned, which is the
/// bundle the caller opened its engines for.
///
/// The working-set bytes, the spend ledger and the row ceiling are read from the settings here, the
/// same values each root read before, so neither caller names a number the other could pick
/// differently. The combiner is the caller's, because only `serve` can plan one across nodes, and
/// the sink is always [`sutura_runtime::TracingAuditSink`] - this process installs no subscriber,
/// so a record is written onto a dispatcher that discards it until a composition installs one,
/// the same limit `commands::started` states.
///
/// **It returns the CONCRETE service, not an erased object, and each root decides how far to
/// erase.** `serve` needs `Arc<dyn Surface>` for the transport; `mcp`'s `serve_stdio` is generic
/// over a sized `S: Surface` and keeps the concrete type.
///
/// # Errors
///
/// Whatever the raw-SQL deployment check or `LocalService::start_pinned` refuses while validating
/// the bundle and re-running the anchors.
#[expect(
    clippy::type_complexity,
    reason = "the lint fires on this function's two-generic SIGNATURE (W and B, each with its own \
              bound), not on the return type the Started<W, B> alias already names - so the alias \
              does not silence it, and the expectation must still be here for -D warnings to pass"
)]
pub(crate) fn start_composed<W, B>(
    loaded: Loaded,
    engines: sutura_app::Warehouses<W>,
    broker: B,
    combiner: sutura_exec_datafusion::DataFusionCombiner,
    settings: &sutura_config::Settings,
) -> Result<Started<W, B>, String>
where
    W: sutura_domain::warehouse::Warehouse + Send + Sync + 'static,
    W::Error: Send + Sync,
    B: sutura_domain::identity::CredentialBroker + Send + Sync + 'static,
    B::Error: Send + Sync,
{
    raw_sql::check_deployment(&engines, settings)?;
    let working_set_bytes = settings.runtime().working_set().bytes().get() as u64;
    let spend_ledger = sutura_app::SpendLedger::new(
        settings
            .spend_budget()
            .map(|budget| sutura_app::SpendBudget::new(budget.ceiling_bytes(), budget.window())),
    );
    let started = std::time::Instant::now();
    tracing::info!(phase = "catalog_validation", "catalog startup phase started");
    let Loaded {
        bundle,
        per_catalog,
        ownership,
        providers,
        status,
    } = loaded;
    let service = (|| {
        let codec = sutura_app::catalog_search_cursor::CursorCodec::generate().map_err(|cause| flatten(&cause))?;
        let search =
            sutura_app::catalog_search::SearchRegistry::new(providers, ownership, String::from(bundle.digest().as_str()), codec);
        let service = LocalService::start_pinned(
            bundle,
            engines,
            sutura_runtime::TracingAuditSink::new(),
            broker,
            combiner,
            working_set_bytes,
        )
        .map_err(|cause| flatten(&cause))?;
        service.set_catalog_status(status);
        if !per_catalog.is_empty() {
            mixed::warn_degraded_and_attach_status(&service, per_catalog);
        }
        let mut service = service
            .with_spend_ledger(spend_ledger)
            .with_ceilings(settings.ceilings())
            .with_catalog_search(search);
        if let Some(scope) = raw_sql::scope(settings) {
            service = service.with_run_sql(scope);
        }
        Ok(service)
    })();
    tracing::info!(
        phase = "catalog_validation",
        elapsed_ms = started.elapsed().as_millis(),
        succeeded = service.is_ok(),
        "catalog startup phase completed"
    );
    service
}

/// One kind's worth of catalogs, loaded and composed - the body `load` used to be, generic now
/// because it runs over either monomorphic vector [`OpenedCatalogs`] carries.
///
/// `pub(super)` since `#975`: `serve::refresh::Refresher` re-runs exactly this over a declared
/// `refresh_seconds` interval, so a re-read composes the SAME way the boot-time one does.
pub(super) fn load_each<C>(catalogs: &[C]) -> Result<PinnedDefinitions, String>
where
    C: SemanticCatalog,
{
    let bound = DefinitionsByteBound::composed(catalogs.iter().map(SemanticCatalog::definitions_bound));
    let bundles = load_bundles(catalogs)?;
    assemble::assemble_bounded(&bundles, bound).map_err(|cause| flatten(&cause))
}

fn load_bundles<C>(catalogs: &[C]) -> Result<Vec<PinnedDefinitions>, String>
where
    C: SemanticCatalog,
{
    catalogs
        .iter()
        .map(|catalog| catalog.load().map_err(|cause| flatten(&cause)))
        .collect()
}

/// Logs the resolved `max_definitions_bytes` bound a catalog opens with - `github.com/telekom/sutura#2071`
/// asks for this in the load log, since the value is otherwise only visible on a refusal.
pub(crate) fn log_definitions_bound(settings: &sutura_config::CatalogSettings) {
    tracing::info!(
        catalog = %settings.name(),
        max_definitions_bytes = %settings.max_definitions_bytes(),
        "catalog definitions bound"
    );
}

/// Opens one declared markdown catalog.
fn open_one_markdown_catalog(settings: &sutura_config::CatalogSettings) -> Result<LocalCatalog, String> {
    let dir = settings.dir().ok_or_else(|| {
        format!(
            "`catalogs.{}.dir` is required for catalog.kind: markdown - this adapter reads a directory of documents",
            settings.name()
        )
    })?;
    log_definitions_bound(settings);
    Ok(
        LocalCatalog::new(settings.name().clone(), PathBuf::from(dir), settings.version().clone())
            .with_definitions_bound(settings.max_definitions_bytes()),
    )
}

/// Opens one declared `okf` catalog: a directory of Table Schema descriptors, wrapped in
/// `sutura_catalog_okf::OkfCatalog`.
///
/// Refuses a missing directory before constructing the adapter; folder reads happen at `load`.
fn open_one_okf_catalog(settings: &sutura_config::CatalogSettings) -> Result<sutura_catalog_okf::OkfCatalog, String> {
    let dir = settings.dir().ok_or_else(|| {
        format!(
            "`catalogs.{}.dir` is required for catalog.kind: okf - this adapter reads a directory of Table Schema descriptors",
            settings.name()
        )
    })?;
    log_definitions_bound(settings);
    Ok(
        sutura_catalog_okf::OkfCatalog::new(settings.name().clone(), PathBuf::from(dir), settings.version().clone())
            .with_definitions_bound(settings.max_definitions_bytes()),
    )
}
/// Opens every declared `openmetadata` catalog, behind this crate's `openmetadata` feature.
#[cfg(feature = "openmetadata")]
fn open_openmetadata_catalogs(
    catalogs: &sutura_config::Catalogs,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<OpenedCatalogs, String> {
    catalogs
        .each()
        .map(|settings| open_one_openmetadata_catalog(settings, outbound))
        .collect::<Result<Vec<_>, String>>()
        .map(OpenedCatalogs::Openmetadata)
}

/// The refusal for a build that did not link the `OpenMetadata` adapter.
///
/// **Two definitions of one signature rather than a `cfg` inside one body** - `crate::bigquery`'s
/// `open_bigquery` precedent, the same shape `open_datahub_catalogs` holds. The message names the
/// FEATURE, for the same reason: an operator can act on "build with `--features openmetadata`", and
/// `cargo xtask check-feature-remedies` is what keeps that instruction honest.
#[cfg(not(feature = "openmetadata"))]
fn open_openmetadata_catalogs(
    _catalogs: &sutura_config::Catalogs,
    _outbound: Option<&sutura_tls::Declared>,
) -> Result<OpenedCatalogs, String> {
    Err(String::from(
        "catalog.kind: openmetadata names a metadata adapter this binary was not built to link - \
         build sutura-cli with --features openmetadata, or declare markdown catalogs",
    ))
}

/// Opens every declared `cube` catalog, behind this crate's `cube` feature.
#[cfg(feature = "cube")]
fn open_cube_catalogs(
    catalogs: &sutura_config::Catalogs,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<OpenedCatalogs, String> {
    catalogs
        .each()
        .map(|settings| open_one_cube_catalog(settings, outbound))
        .collect::<Result<Vec<_>, String>>()
        .map(OpenedCatalogs::Cube)
}

/// The refusal for a build that did not link the Cube adapter - `open_openmetadata_catalogs`'s shape.
#[cfg(not(feature = "cube"))]
fn open_cube_catalogs(
    _catalogs: &sutura_config::Catalogs,
    _outbound: Option<&sutura_tls::Declared>,
) -> Result<OpenedCatalogs, String> {
    Err(String::from(
        "catalog.kind: cube names a metadata adapter this binary was not built to link - \
         build sutura-cli with --features cube, or declare markdown catalogs",
    ))
}

/// Opens one declared `cube` catalog: the reader, bounded and authenticated by the declared
/// deployment token, wrapped in `sutura_catalog_cube::CubeCatalog`.
///
/// Every cube is a model on the source the catalog's own name aliases: one Cube deployment is one
/// source. Endpoint, bounds and anchors resolve as `open_one_openmetadata_catalog`'s do.
#[cfg(feature = "cube")]
fn open_one_cube_catalog(
    settings: &sutura_config::CatalogSettings,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<sutura_catalog_cube::CubeCatalog<sutura_catalog_cube::http::HttpMetaReader>, String> {
    use sutura_catalog_cube::http::{DEFAULT_MAX_RESPONSE_BYTES, DEFAULT_TIMEOUT_SECONDS, Endpoint, HttpMetaReader, ReadBounds};

    let endpoint_raw = settings
        .endpoint()
        .ok_or_else(|| format!("`catalogs.{}.endpoint` is required for catalog.kind: cube", settings.name()))?;
    let endpoint = Endpoint::parse(endpoint_raw)
        .map_err(|cause| format!("`catalogs.{}.endpoint` is not a usable endpoint: {cause}", settings.name()))?;
    let token = read_token(settings, "cube")?;
    let deadline_seconds = settings.deadline_seconds().unwrap_or(DEFAULT_TIMEOUT_SECONDS);
    let max_response_bytes = settings.max_response_bytes().unwrap_or(DEFAULT_MAX_RESPONSE_BYTES);
    let bounds = ReadBounds::parse(deadline_seconds, max_response_bytes).map_err(|cause| {
        format!(
            "`catalogs.{}.deadline_seconds`/`max_response_bytes` are not usable read bounds: {cause}",
            settings.name()
        )
    })?;
    let (reader, rotator) = HttpMetaReader::rotating_agent(bounds, outbound.cloned())
        .map_err(|cause| format!("`security.outbound.transport_anchors` could not be loaded: {cause}"))?;
    crate::rotation::drive_rotation("security.outbound.transport_anchors (cube reader)", rotator);
    log_definitions_bound(settings);
    Ok(sutura_catalog_cube::CubeCatalog::new(
        settings.name().clone(),
        settings.version().clone(),
        settings.name().clone(),
        HttpMetaReader::rotating(endpoint, token, bounds, reader),
    )
    .with_definitions_bound(settings.max_definitions_bytes()))
}

/// Opens every declared `rdbms` catalog at once, behind this crate's `rdbms` feature.
#[cfg(feature = "rdbms")]
fn open_rdbms_catalogs(catalogs: &sutura_config::Catalogs) -> Result<OpenedCatalogs, String> {
    catalogs
        .each()
        .map(open_one_rdbms_catalog)
        .collect::<Result<Vec<_>, String>>()
        .map(OpenedCatalogs::Rdbms)
}

/// Refuses a declared `rdbms` catalog whose dictionary is an Oracle connection, in a build without
/// the `oracle` feature - whether or not `rdbms` is linked, so the shipped feature set and the
/// default one answer the same. The build's feature state arrives as `oracle_built`, so every
/// build compiles and tests this refusal rather than only the one that lacks the feature.
pub(crate) fn refuse_oracle_dictionaries(catalogs: &sutura_config::Catalogs, oracle_built: bool) -> Result<(), String> {
    if oracle_built {
        return Ok(());
    }
    catalogs
        .each()
        .find(|catalog| {
            catalog
                .rdbms()
                .is_some_and(|rdbms| matches!(rdbms.connection(), sutura_config::CatalogConnection::Oracle(_)))
        })
        .map_or(Ok(()), |catalog| Err(oracle_dictionary_not_linked(catalog.name())))
}

/// The refusal for an Oracle dictionary connection in a build that did not enable `oracle`.
fn oracle_dictionary_not_linked(name: &sutura_domain::model::SourceName) -> String {
    format!(
        "`catalogs.{name}` declares an Oracle dictionary connection, which needs a build with the `oracle` feature - \
         build sutura-cli with --features oracle, or declare a Postgres dictionary"
    )
}

/// The refusal for a build that did not link the `rdbms` adapter - the message names the feature.
#[cfg(not(feature = "rdbms"))]
fn open_rdbms_catalogs(_catalogs: &sutura_config::Catalogs) -> Result<OpenedCatalogs, String> {
    Err(String::from(
        "catalog.kind: rdbms names a metadata adapter this binary was not built to link - \
         build sutura-cli with --features rdbms, or declare markdown catalogs",
    ))
}

/// Opens one declared `openmetadata` catalog: the reader, bounded and authenticated, wrapped in
/// `sutura_catalog_openmetadata::OpenMetadataCatalog`.
///
/// **The source mapping is a single fixed alias, the service the recorded corpus and this build's
/// fake serve - `warehouse` - a real limit, not a placeholder**: `CatalogSettings` carries no
/// platform-to-source mapping for an `openmetadata` entry. A deployment whose models live on a different service is
/// not representable by this build's `openmetadata` composition yet - a real gap, named here rather
/// than left for a reader to discover from a refusal at load time.
///
/// The read bounds and endpoint are resolved here, the same single-owner split the `datahub` arm
/// holds: an absent `deadline_seconds`/`max_response_bytes` resolves to the reader's own constants,
/// and the endpoint is parsed through `sutura_catalog_openmetadata::http::Endpoint::parse` because
/// the reader REQUIRES one - this composition step cannot skip the parse even by accident. `outbound`
/// closes the loop from `main`'s ONE boot-time resolution to the reader's own `ureq` agent.
#[cfg(feature = "openmetadata")]
fn open_one_openmetadata_catalog(
    settings: &sutura_config::CatalogSettings,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<sutura_catalog_openmetadata::OpenMetadataCatalog<sutura_catalog_openmetadata::http::HttpSnapshotReader>, String> {
    use sutura_catalog_openmetadata::http::{
        DEFAULT_MAX_RESPONSE_BYTES, DEFAULT_TIMEOUT_SECONDS, Endpoint, HttpSnapshotReader, ReadBounds,
    };

    let endpoint_raw = settings.endpoint().ok_or_else(|| {
        format!(
            "`catalogs.{}.endpoint` is required for catalog.kind: openmetadata",
            settings.name()
        )
    })?;
    let endpoint = Endpoint::parse(endpoint_raw)
        .map_err(|cause| format!("`catalogs.{}.endpoint` is not a usable endpoint: {cause}", settings.name()))?;
    let token = read_token(settings, "openmetadata")?;
    let deadline_seconds = settings.deadline_seconds().unwrap_or(DEFAULT_TIMEOUT_SECONDS);
    let max_response_bytes = settings.max_response_bytes().unwrap_or(DEFAULT_MAX_RESPONSE_BYTES);
    let bounds = ReadBounds::parse(deadline_seconds, max_response_bytes).map_err(|cause| {
        format!(
            "`catalogs.{}.deadline_seconds`/`max_response_bytes` are not usable read bounds: {cause}",
            settings.name()
        )
    })?;
    let (reader, rotator) = HttpSnapshotReader::rotating_agent(bounds, outbound.cloned())
        .map_err(|cause| format!("`security.outbound.transport_anchors` could not be loaded: {cause}"))?;
    crate::rotation::drive_rotation("security.outbound.transport_anchors (openmetadata reader)", rotator);
    let reader = HttpSnapshotReader::rotating(endpoint, token, bounds, reader);
    let mut sources = std::collections::BTreeMap::new();
    drop(sources.insert(String::from("warehouse"), settings.name().clone()));
    log_definitions_bound(settings);
    Ok(sutura_catalog_openmetadata::OpenMetadataCatalog::new(
        settings.name().clone(),
        settings.version().clone(),
        sources,
        reader,
    )
    .with_definitions_bound(settings.max_definitions_bytes()))
}

/// Opens one declared `datacontract` catalog: a directory of ODCS v3 contract documents, wrapped in
/// `sutura_catalog_datacontract::DataContractCatalog`.
///
/// Refuses a missing directory before constructing the adapter; folder reads happen at `load`.
fn open_one_data_contract_catalog(
    settings: &sutura_config::CatalogSettings,
) -> Result<sutura_catalog_datacontract::DataContractCatalog, String> {
    let dir = settings.dir().ok_or_else(|| {
        format!(
            "`catalogs.{}.dir` is required for catalog.kind: datacontract - this adapter reads a directory of contract documents",
            settings.name()
        )
    })?;
    log_definitions_bound(settings);
    Ok(sutura_catalog_datacontract::DataContractCatalog::new(
        settings.name().clone(),
        PathBuf::from(dir),
        settings.version().clone(),
    )
    .with_definitions_bound(settings.max_definitions_bytes()))
}

/// Opens every declared `datahub` catalog, behind this crate's `datahub` feature.
#[cfg(feature = "datahub")]
fn open_datahub_catalogs(
    catalogs: &sutura_config::Catalogs,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<OpenedCatalogs, String> {
    catalogs
        .each()
        .map(|settings| open_one_datahub_catalog(settings, outbound))
        .collect::<Result<Vec<_>, String>>()
        .map(OpenedCatalogs::Datahub)
}

/// The refusal for a build that did not link the `DataHub` adapter.
///
/// **Two definitions of one signature rather than a `cfg` inside one body** - `crate::bigquery`'s
/// `open_bigquery` precedent - so the dispatcher above has exactly one call and the compiler decides
/// which of these it reaches. The message names the FEATURE, for the same reason
/// `open_bigquery`'s does: an operator can act on "build with `--features datahub`", and
/// `cargo xtask check-feature-remedies` is what keeps that instruction honest.
#[cfg(not(feature = "datahub"))]
fn open_datahub_catalogs(
    _catalogs: &sutura_config::Catalogs,
    _outbound: Option<&sutura_tls::Declared>,
) -> Result<OpenedCatalogs, String> {
    Err(String::from(
        "catalog.kind: datahub names a metadata adapter this binary was not built to link - build \
         sutura-cli with --features datahub, or declare markdown catalogs",
    ))
}

/// Reads a `catalog.kind: datahub`/`openmetadata`/`cube` entry's declared token file into a `Secret`, at
/// boot rather than on the first question - the same argument a source's `password_file` is
/// read at boot for. Trimmed, so a file ending in the newline a text editor or `echo` ordinarily writes
/// still reads as one token.
#[cfg(any(feature = "datahub", feature = "openmetadata", feature = "cube"))]
fn read_token(settings: &sutura_config::CatalogSettings, kind: &'static str) -> Result<sutura_domain::identity::Secret, String> {
    let path = settings.token_file().ok_or_else(|| {
        format!(
            "`catalogs.{}.token_file` is required for catalog.kind: {kind}",
            settings.name()
        )
    })?;
    let raw = std::fs::read_to_string(path)
        .map_err(|cause| format!("`catalogs.{}.token_file` could not be read: {cause}", settings.name()))?;
    Ok(sutura_domain::identity::Secret::new(raw.trim().to_owned()))
}

/// The platform names the server-side `query=` (`#2144`/`#2148`, see `build_dataset_query`'s own
/// doc comment for what it verifies and what stays client-side-only) must allow-list: every
/// platform named in `sources` (the resolved `platforms:` map, or the `bigquery` default) plus
/// every platform named only through `platform_instances:`. A platform reached only the second
/// way must still narrow the query, or its datasets are fetched unfiltered and relied on to be
/// excluded client-side instead. Pure and sorted, so it is testable without an `AspectReader`.
#[cfg(feature = "datahub")]
fn query_platform_names<'settings>(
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
#[cfg(feature = "datahub")]
fn catalog_dataset_query(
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

/// The catalog adapter's own error and every cause beneath it, on one line each.
fn flatten(error: &dyn core::error::Error) -> String {
    let mut out = error.to_string();
    let mut cursor = error.source();
    while let Some(cause) = cursor {
        out.push_str("\n  caused by: ");
        out.push_str(&cause.to_string());
        cursor = cause.source();
    }
    out
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod planned_tests;

#[cfg(test)]
mod bound_tests;
