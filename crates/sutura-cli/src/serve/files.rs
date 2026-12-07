//! The FILES half of this composition root: each declared directory becomes its own open engine,
//! merged into one `Warehouses` registry, with the tables it registered beside it.
//!
//! **Split out of the composition root when a fourth `SourceKind` pushed that file past the
//! unexemptable 1000-line cap**, into the shape its two siblings already had: the dispatcher stays
//! in `serve.rs` and each kind's open-and-build pair lives in a file of its own. Unlike
//! `bigquery.rs` and `postgres.rs` there is no feature-off twin here - the engine is a non-optional
//! dependency of this crate, so `files` is the one kind every build can open.
//!
//! `Opened` carries `pub(super)` fields rather than private ones, which is what the move cost:
//! the parent reads both, and a private field is visible to a module's DESCENDANTS rather than to
//! its parent.

use std::collections::{BTreeMap, BTreeSet};

use sutura_domain::catalog::Definitions;

use sutura_domain::model::{ModelTable, ObjectKey, SourceName, TableName};
use sutura_domain::pinned::PinnedDefinitions;
use sutura_exec_datafusion::DataFusionWarehouse;

use super::{configured_source, flatten};

/// The open data systems, and the tables they actually hold.
///
/// A named pair rather than a tuple: the second field is evidence for a startup refusal and `.1`
/// would say nothing about which of the two it is. `clippy::type_complexity` asks for the same thing
/// from the other direction.
pub(crate) struct Opened {
    pub(super) engines: sutura_app::Warehouses<DataFusionWarehouse>,
    pub(super) attached: BTreeSet<TableName>,
}

/// A database adapter cannot interpret a root-relative object key as a table identifier.
pub(super) fn refuse_object_store_models(pinned: &PinnedDefinitions, grouped: &super::kind::Grouped<'_>) -> Result<(), String> {
    for source in grouped
        .bigquery
        .iter()
        .chain(&grouped.postgres)
        .chain(&grouped.clickhouse)
        .chain(&grouped.oracle)
        .chain(&grouped.duckdb)
        .chain(&grouped.cube)
        .chain(&grouped.node)
        .copied()
    {
        if let Some(model) = pinned
            .definitions()
            .models()
            .values()
            .find(|model| model.source() == Some(source) && model.table().as_object_key().is_some())
        {
            return Err(format!(
                "model {} has a root-relative object key, but source {source} uses a database adapter; \
                 bind the model to a files source",
                model.name()
            ));
        }
    }
    Ok(())
}

pub(super) type ObjectBindings = BTreeMap<SourceName, BTreeMap<TableName, ObjectKey>>;

/// Remember only the source, registered table, and key of each boot attachment.
pub(super) fn object_bindings(boot: &Definitions) -> ObjectBindings {
    let mut attached = ObjectBindings::new();
    for model in boot.models().values() {
        if let (Some(source), Some(key)) = (model.source(), model.table().as_object_key()) {
            attached
                .entry(source.clone())
                .or_default()
                .insert(model.table_name().clone(), key.clone());
        }
    }
    attached
}

/// A reload can remove a model but cannot change a boot-time attachment or add a new one.
pub(super) fn refuse_changed_object_bindings(attached: &ObjectBindings, next: &Definitions) -> Result<(), String> {
    for model in next.models().values() {
        let Some(source) = model.source() else {
            continue;
        };
        let expected = attached.get(source).and_then(|tables| tables.get(model.table_name()));
        if expected != model.table().as_object_key() {
            return Err(format!(
                "model {} changes an object file binding on source {}; restart to attach the new binding",
                model.name(),
                source
            ));
        }
    }
    Ok(())
}

/// Opens the in-process engine for every declared `files` source and registers one file per model.
pub(super) fn open_files(
    pinned: &PinnedDefinitions,
    declared: &[&SourceName],
    registry: &sutura_config::SourceRegistry,
    runtime: sutura_config::RuntimeSettings,
) -> Result<Opened, String> {
    let mut engines: Option<sutura_app::Warehouses<DataFusionWarehouse>> = None;
    let mut attached: BTreeSet<TableName> = BTreeSet::new();
    for source in declared {
        let configured = configured_source(source, registry)?;
        let engine = build_engine(source, configured, runtime)?;
        // Matched rather than read off a `data_dir()` every kind had to have. The dispatcher
        // (`kind::group_by_kind`) has already routed only `files`-kind sources here, so the other
        // arm is unreachable here - written as a branch rather than an `expect` because the
        // workspace denies both, and because a second openable kind should arrive as a compile
        // error at this line too.
        let sutura_config::SourcePlacement::Files { ref data_dir } = *configured.placement() else {
            return Err(format!(
                "`sources.{source}` reached the attach step with a placement no linked adapter reads, \
                 which `build_engine` should have refused first"
            ));
        };
        for model in pinned
            .definitions()
            .models()
            .values()
            .filter(|model| model.source() == Some(*source))
        {
            // Refused at BOOT, which is where it belongs: this binary links the in-process engine
            // and nothing else, and the engine registers one file per model with no catalog and no
            // schema above it. So a qualified model is a bundle this deployment cannot serve, and a
            // deployment that cannot serve its bundle should not start. `DataFusionWarehouse::scan`
            // refuses the same thing again for a model that could only arrive after this loop.
            let key = match model.table() {
                ModelTable::Qualified(table) if table.qualifier().is_some() => {
                    return Err(format!(
                        "model {} names the qualified table {}, and the in-process engine registers \
                         one file per model with nothing above it",
                        model.name(),
                        table
                    ));
                }
                ModelTable::Qualified(_) => None,
                ModelTable::ObjectStore { key, .. } => Some(key),
                ModelTable::MetadataOnly { .. } => {
                    return Err(format!(
                        "model {} is metadata-only and cannot be attached to a data source",
                        model.name()
                    ));
                }
            };
            attach(&engine, model.table_name(), data_dir, key)?;
            // Collected AFTER the attach, so this set is what the engines hold rather than what was
            // asked for. `attach` fails the startup on a missing file, so the two cannot diverge
            // here - and recording it from the successful call rather than from the model list is
            // what keeps that true if it ever gains a path that can skip one.
            attached.insert(model.table_name().clone());
        }
        engines = Some(match engines {
            None => sutura_app::Warehouses::of(engine),
            Some(open) => open.and(engine).map_err(flatten)?,
        });
    }
    // Unreachable: `declared` is non-empty and every iteration assigns, so this is the loop's own
    // invariant written as a fallback rather than an unwrap the workspace denies.
    let engines = engines.ok_or_else(|| String::from("this catalog declares no models, so there is nothing to open"))?;
    Ok(Opened { engines, attached })
}

/// Builds the engine for one declared source, after checking this build can deliver its posture.
///
/// **The kind is no longer matched here, and that is a move rather than a removal:** the exhaustive
/// match lives in [`super::open_engine`], which is where a declared kind is DISPATCHED to an adapter. It was
/// here while the second kind's answer was a refusal, because a refusal per source reads the same
/// wherever it is written; once the answer is a different registry, only the dispatcher can hold it.
/// Reaching this function is therefore a statement that `kind::group_by_kind` sorted it into `files`.
///
/// **The cross-check is here and not in `sutura-config`, and the split follows what each half can
/// see.** Configuration says which posture the deployment is asking for; whether the LINKED adapter can
/// carry a per-subject credential at all is a property of the build, and the settings tree cannot see
/// which adapters were compiled in. So the comparison lives where both are in scope, which is here, and
/// `SourcePosture::deliverable_by` is the one function that makes it.
fn build_engine(
    source: &SourceName,
    configured: &sutura_config::ConfiguredSource,
    runtime: sutura_config::RuntimeSettings,
) -> Result<DataFusionWarehouse, String> {
    let identity = configured
        .identity()
        .ok_or_else(|| format!("`sources.{source}` declares no identity a query could run under"))?;
    identity
        .posture()
        .deliverable_by(
            <DataFusionWarehouse as sutura_domain::warehouse::Warehouse>::IMPERSONATION,
            source,
        )
        .map_err(flatten)?;
    // `NonZeroUsize::MIN` is unreachable: `EngineWorkers::parse` refuses a zero and resolves an
    // absent key from the machine, which reports at least one. Written as a fallback rather than an
    // unwrap because the workspace denies both, and because one worker is the safe direction to fail
    // in - a narrow engine is slow, and a zero-width runtime does not build.
    let width = core::num::NonZeroUsize::new(runtime.engine_workers().count()).unwrap_or(core::num::NonZeroUsize::MIN);
    // The ceiling arrives already parsed - `WorkingSetCeiling::parse` refused a zero and refused a
    // value above the memory this process can reach - so there is nothing left to check here. The
    // wrapper exists so a thread count and a quantity of memory cannot be swapped at this call.
    let working_set = sutura_exec_datafusion::WorkingSet::of_bytes(runtime.working_set().bytes());
    DataFusionWarehouse::with_worker_threads(source.clone(), identity.posture().clone(), width, working_set).map_err(flatten)
}

/// Registers one model's file: Parquet first, then CSV or NDJSON, plain or compressed.
///
/// The candidate names come from the engine, for the reason `sources::files`'s twin gives.
fn attach(
    engine: &DataFusionWarehouse,
    table: &TableName,
    data: &std::path::Path,
    key: Option<&ObjectKey>,
) -> Result<(), String> {
    if let Some(key) = key {
        return crate::sources::attach_object(engine, table, data, key);
    }
    let mut tried = Vec::new();
    for name in sutura_exec_datafusion::candidates(table) {
        let candidate = data.join(name);
        if candidate.is_file() {
            return engine.attach_file(table, &candidate).map_err(flatten);
        }
        tried.push(candidate.display().to_string());
    }
    Err(format!(
        "the model behind table {table} needs one of {}, and none is there",
        tried.join(", ")
    ))
}

#[cfg(test)]
mod object_binding_tests {
    use super::*;
    use sutura_domain::catalog::{Description, Model};
    use sutura_domain::model::{ColumnName, ModelName};

    fn bundle(source: &str, key: Option<&str>) -> Definitions {
        let table = TableName::parse("orders").expect("logical table name");
        let table = match key {
            Some(key) => ModelTable::ObjectStore {
                name: table,
                key: ObjectKey::parse(key).expect("root-relative object key"),
            },
            None => table.into(),
        };
        let model = Model::new(
            ModelName::parse("orders").expect("model name"),
            SourceName::parse(source).expect("source name"),
            sutura_domain::model::ExecutableModelTable::try_from(table).expect("only executable source tables bind"),
            [ColumnName::parse("amount").expect("column name")],
            Description::default(),
        );
        Definitions::assemble(vec![model], vec![], vec![]).expect("valid definitions")
    }

    #[test]
    fn catalog_reload_cannot_retarget_an_attached_object_key() {
        let attached = object_bindings(&bundle("files", Some("bucket/orders.csv")));
        refuse_changed_object_bindings(&attached, &bundle("files", Some("bucket/orders.csv")))
            .expect("the original file binding is accepted");
        assert!(refuse_changed_object_bindings(&attached, &bundle("files", Some("bucket/next.csv"))).is_err());
        assert!(refuse_changed_object_bindings(&attached, &bundle("files", None)).is_err());
        assert!(refuse_changed_object_bindings(&attached, &bundle("other", Some("bucket/orders.csv"))).is_err());
        refuse_changed_object_bindings(&attached, &bundle("other", None))
            .expect("an ordinary table on another source is unrelated to the attachment");
    }
}
