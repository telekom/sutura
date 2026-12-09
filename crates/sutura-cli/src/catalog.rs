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

#[cfg(feature = "rdbms")]
mod descriptions;
mod mixed;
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
use sutura_catalog_local::LocalCatalog;
use sutura_domain::catalog::DefinitionsByteBound;
use sutura_domain::pinned::{PinnedDefinitions, SemanticCatalog};
use sutura_http::LocalService;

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
        // `Rdbms` is openable behind the `rdbms` feature; a build without it gets the not-linked
        // refusal `open_rdbms_catalogs` returns, which names the feature.
        sutura_config::CatalogKind::Rdbms => {
            refuse_oracle_dictionaries(catalogs, cfg!(feature = "oracle"))?;
            open_rdbms_catalogs(catalogs)
        }
    }
}

/// Loads every opened catalog and composes them into one pinned bundle.
///
/// **The bundle this returns is the bundle `LocalService` validates**, because `main` hands the
/// same opened catalogs to `LocalService::start_composed`, which loads them itself - the two
/// bundles are the same values, which is what "validate what you serve" needs.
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
        OpenedCatalogs::DataContract(catalogs) => load_each(catalogs),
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
        other => load(other).map(|bundle| (bundle, Vec::new())),
    }
}

/// Loads a single-kind RDBMS deployment, still checking every declared native dictionary
/// authority against every model in the bundle (same check `load_mixed` applies across kinds).
#[cfg(feature = "rdbms")]
fn load_rdbms_only(catalogs: &[native::Rdbms]) -> Result<PinnedDefinitions, String> {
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
    assemble::assemble_bounded(&bundles, bound).map_err(|cause| flatten(&cause))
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
        OpenedCatalogs::DataContract(catalogs) => merged(catalogs),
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

/// The single place either composition root turns [`OpenedCatalogs`] into a serving
/// [`sutura_http::LocalService`].
///
/// **Moved here so `crate::serve` (whose `started` erases the adapter to `Arc<dyn Surface>`)
/// and `crate::mcp` (whose transport wants the concrete type over one warehouse) dispatch the
/// SAME `LocalService::start_composed` match rather than two copies that could diverge.**
/// `sutura-app` genericises over the catalog type parameter; the adapter `W` and the broker `B`
/// stay this fn's own generics, because the two roots differ on the broker exactly where serve's
/// `shared_identity_service` does - a `bigquery` build attaches the principal-presenting broker
/// and every other shape the static one.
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
/// over a sized `S: Surface` and keeps the concrete type. What is shared - and what cannot drift -
/// is the `start_composed` match that builds the service from whichever catalog kind was opened.
///
/// # Errors
///
/// Whatever `LocalService::start_composed` refuses while loading the catalogs a second time and
/// re-running the anchors.
#[expect(
    clippy::type_complexity,
    reason = "the lint fires on this function's two-generic SIGNATURE (W and B, each with its own \
              bound), not on the return type the Started<W, B> alias already names - so the alias \
              does not silence it, and the expectation must still be here for -D warnings to pass"
)]
pub(crate) fn start_composed<W, B>(
    catalogs: &OpenedCatalogs,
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
    // Every arm is the same call over a different monomorphic catalog vector.
    macro_rules! start {
        ($catalogs:expr) => {
            LocalService::start_composed(
                $catalogs,
                engines,
                sutura_runtime::TracingAuditSink::new(),
                broker,
                combiner,
                working_set_bytes,
            )
        };
    }
    // Populated only by the `Mixed` arm below - see `Surface::per_catalog_status`'s own doc for
    // why every other deployment shape leaves this empty.
    let mut mixed_per_catalog: Vec<sutura_domain::pinned::PerCatalogStatus> = Vec::new();
    // Set only by the `Rdbms`/`Mixed` arms below - the other arms build through
    // `LocalService::start_composed`, which already attaches a correctly-model-counted status to
    // the service it returns (`sutura_app::surface::Surface::start_composed`'s own doc on
    // `github.com/telekom/sutura#2142`); overwriting it from `load_status` uniformly, as this used
    // to, zeroed every one of those arms' model count back out.
    let mut manual_status: Option<sutura_domain::pinned::CatalogLoadStatus> = None;
    let started = std::time::Instant::now();
    tracing::info!(phase = "catalog_load_and_validation", "catalog startup phase started");
    let service = (|| {
        let service = match catalogs {
            OpenedCatalogs::Markdown(catalogs) => start!(catalogs),
            #[cfg(feature = "datahub")]
            OpenedCatalogs::Datahub(catalogs) => start!(catalogs),
            OpenedCatalogs::Okf(catalogs) => start!(catalogs),
            #[cfg(feature = "openmetadata")]
            OpenedCatalogs::Openmetadata(catalogs) => start!(catalogs),
            #[cfg(feature = "cube")]
            OpenedCatalogs::Cube(catalogs) => start!(catalogs),
            #[cfg(feature = "openapi")]
            OpenedCatalogs::OpenApi(catalogs) => start!(catalogs),
            OpenedCatalogs::DataContract(catalogs) => start!(catalogs),
            #[cfg(feature = "rdbms")]
            OpenedCatalogs::Rdbms(_) => {
                let bundle = load(catalogs)?;
                manual_status = Some(load_status(catalogs).with_model_count(bundle.definitions().models().len()));
                LocalService::start_pinned(
                    bundle,
                    engines,
                    sutura_runtime::TracingAuditSink::new(),
                    broker,
                    combiner,
                    working_set_bytes,
                )
            }
            OpenedCatalogs::Mixed(entries) => {
                let (bundle, per_catalog) = mixed::load_mixed(entries)?;
                // The composed bundle's own count, not a sum over `per_catalog` - precedence can drop a
                // model one contributing catalog kept (a collision another catalog in the mix wins), so
                // the sum can overstate what the composed bundle actually serves.
                let models = bundle.definitions().models().len();
                manual_status = Some(load_status(catalogs).with_model_count(models));
                mixed_per_catalog = per_catalog;
                LocalService::start_pinned(
                    bundle,
                    engines,
                    sutura_runtime::TracingAuditSink::new(),
                    broker,
                    combiner,
                    working_set_bytes,
                )
            }
        }
        .map(|service| {
            use sutura_app::surface::Surface as _;
            if let Some(status) = manual_status {
                service.set_catalog_status(status);
            }
            if !mixed_per_catalog.is_empty() {
                mixed::warn_degraded_and_attach_status(&service, mixed_per_catalog);
            }
            let mut service = service.with_spend_ledger(spend_ledger).with_ceilings(settings.ceilings());
            if let Some(scope) = raw_sql::scope(settings) {
                service = service.with_run_sql(scope);
            }
            service
        });
        service.map_err(|cause| flatten(&cause))
    })();
    tracing::info!(
        phase = "catalog_load_and_validation",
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
    let bundles = catalogs
        .iter()
        .map(|catalog| catalog.load().map_err(|cause| flatten(&cause)))
        .collect::<Result<Vec<_>, String>>()?;
    assemble::assemble_bounded(&bundles, bound).map_err(|cause| flatten(&cause))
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

/// The `platform -> source` map fed to `DataHubCatalog::new` and to [`query_platform_names`].
/// Mirrors `catalogs.<name>.platforms` exactly whenever that key, `platform_instances:`, or both
/// are declared; falls back to the single `bigquery` platform served by `catalog_name` only when
/// both are empty - `github.com/telekom/sutura#2153`.
#[cfg(feature = "datahub")]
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
#[cfg(feature = "datahub")]
fn open_one_datahub_catalog(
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
        .with_dataset_query(dataset_query)
        .with_domains(settings.facets().domains())
        .with_incidents(settings.facets().incidents())
        .with_dataset_scope(filters.clone(), settings.platform_scope().clone())
        .with_owner_types(settings.owners().0, settings.owners().1);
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
