//! Startup checks for the declared raw SQL source scope.

/// Refuses a `tools.run_sql.sources` alias this process opened no source for, or whose adapter
/// accepts no statement in this build. Asked of each opened adapter, so a mix answers per variant.
pub(super) fn raw_capable<W>(
    engines: &sutura_app::Warehouses<W>,
    listed: &[sutura_domain::model::SourceName],
) -> Result<(), String>
where
    W: sutura_domain::warehouse::Warehouse,
{
    for alias in listed {
        match engines.get(alias) {
            None => {
                return Err(format!(
                    "tools.run_sql.sources lists `{alias}`, and no source of that alias is open"
                ));
            }
            Some(engine)
                if !(if cfg!(feature = "sql") {
                    engine.accepts_planned_statements()
                } else {
                    engine.accepts_raw_statements()
                }) =>
            {
                return Err(format!(
                    "tools.run_sql.sources lists `{alias}`, whose adapter accepts no statement in this build. List \
                     a source that does, or set tools.run_sql.enabled to false"
                ));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

pub(super) fn check_deployment<W>(engines: &sutura_app::Warehouses<W>, settings: &sutura_config::Settings) -> Result<(), String>
where
    W: sutura_domain::warehouse::Warehouse,
{
    if !settings.tools().run_sql_enabled() || settings.run_sql_refusal_only() {
        return Ok(());
    }
    let listed = settings.tools().run_sql_sources();
    if !settings.uses_database_sources() {
        return raw_capable(engines, listed);
    }
    for alias in listed {
        let optional_binding = settings
            .catalogs()
            .each()
            .any(|catalog| catalog.database_sources().values().any(|source| source == alias));
        if !optional_binding || engines.get(alias).is_some() {
            raw_capable(engines, core::slice::from_ref(alias))?;
        }
    }
    Ok(())
}

pub(super) fn scope(settings: &sutura_config::Settings) -> Option<sutura_app::RunSqlScope> {
    if settings.run_sql_refusal_only() {
        return Some(sutura_app::RunSqlScope::REFUSAL_ONLY);
    }
    let tools = settings.tools();
    let scope = sutura_app::RunSqlScope::new(tools.run_sql_listed()?.clone(), tools.run_sql_federation_allowed());
    Some(if settings.uses_database_sources() {
        scope.planned_only()
    } else {
        scope
    })
}
