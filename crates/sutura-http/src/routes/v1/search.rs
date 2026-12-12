//! Search tool input.

use sutura_app::question::QuestionMeter as _;

/// Search loaded models across selected catalogs.
#[derive(Debug, serde::Deserialize, serde::Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SearchArgs {
    query: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    filters: Option<SearchFilters>,
    limit: Option<u16>,
    catalogs: Option<Vec<String>>,
    merge: Option<SearchMerge>,
    after: Option<String>,
}

#[derive(Debug, serde::Deserialize, serde::Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct SearchFilters {
    subtype: Option<SearchSubtype>,
    platform: Option<String>,
    domain: Option<String>,
    has: Option<SearchFacet>,
}

#[derive(Debug, serde::Deserialize, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
enum SearchSubtype {
    Table,
    View,
    Topic,
    Container,
    File,
    Other,
}

#[derive(Debug, serde::Deserialize, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
enum SearchFacet {
    DataContract,
    ViewDefinition,
    Lineage,
    ColumnLineage,
    Domain,
    Incident,
    Owner,
    Tag,
    GlossaryTerm,
}

#[derive(Debug, serde::Deserialize, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
enum SearchMerge {
    Grouped,
    Interleaved,
}

#[utoipa::path(
    post, path = "/catalog/search", operation_id = "search_catalog", tag = "catalog",
    request_body = SearchArgs,
    responses(
        (status = 200, description = "A page with `hits`, aggregate `facets` and `facet_coverage`, `per_catalog` facets, `failed` providers, `complete`, `not_loaded`, and an optional opaque `after` cursor. `not_loaded` counts unmapped native rows scanned for this page, excluding hidden loaded rows.", body = serde_json::Value),
        (status = 400, description = "Invalid search input, catalog selection, or continuation.", body = crate::problem::ProblemBody),
        (status = 401, description = "No valid bearer token was presented.", body = crate::problem::ProblemBody),
        (status = 403, description = "`insufficient_scope` denies this operation; `host_not_allowed` refuses the request host before credentials are read.", body = crate::problem::ProblemBody),
        (status = 408, description = "The request exceeded this service's time bound.", body = crate::problem::ProblemBody),
        (status = 413, description = "The request body is larger than this service will read.", body = crate::problem::ProblemBody),
        (status = 429, description = "Too many requests from this address.", body = crate::problem::ProblemBody),
        (status = 500, description = "Something on our side went wrong. The body carries no detail.", body = crate::problem::ProblemBody),
        (status = 503, description = "Worth retrying: `identity_unavailable` means the verification key set could not be read; search may also be unavailable, at capacity, or lack randomness.", body = crate::problem::ProblemBody),
    )
)]
pub(crate) async fn search(
    axum::extract::State(state): axum::extract::State<crate::state::ServiceState>,
    axum::Extension(asked): axum::Extension<sutura_app::Asked>,
    axum::Extension(deadline): axum::Extension<sutura_domain::warehouse::deadline::Deadline>,
    body: Result<axum::Json<SearchArgs>, axum::extract::rejection::JsonRejection>,
) -> Result<([(axum::http::HeaderName, &'static str); 1], axum::Json<serde_json::Value>), crate::problem::Failure> {
    let axum::Json(body) = body.map_err(|cause| crate::problem::rejected(&cause))?;
    let value = serde_json::to_value(body).map_err(|_cause| crate::problem::Failure::Internal)?;
    let input: sutura_app::catalog_search::SearchInput =
        serde_json::from_value(value).map_err(|cause| crate::problem::Failure::NotAQuestion {
            detail: crate::problem::Detail::of(&cause),
        })?;
    input.request().map_err(|cause| crate::problem::Failure::NotAQuestion {
        detail: crate::problem::Detail::of(&cause),
    })?;
    let wait = sutura_app::question::AdmissionWait::start(state.metrics());
    let slot = state.admission().admit().await.map_err(|shed| {
        state.metrics().shed();
        super::query::refused(&shed)
    })?;
    drop(wait);
    let slot_guard = state.metrics().slot_started();
    let omit_prose = matches!(
        state.settings().prompt().catalog_prose(),
        sutura_config::CatalogProse::Omitted
    );
    let surface = state.surface();
    let can_run_sql = asked.permitted().includes(sutura_app::Capability::RunSql);
    let context = asked.context().clone();
    let mut result = sutura_runtime::spawn_carrying_span(move || {
        let result = input
            .request()
            .map_err(sutura_app::catalog_search::SearchError::from)
            .and_then(|request| {
                surface.search_catalog(
                    &context,
                    can_run_sql,
                    &request,
                    input.order(),
                    input.catalogs(),
                    input.after(),
                    deadline,
                )
            });
        drop(slot);
        drop(slot_guard);
        result
    })
    .await
    .map_err(|_cause| crate::problem::Failure::Internal)?
    .map_err(|cause| {
        use sutura_app::catalog_search::SearchErrorClass;
        match cause.class() {
            SearchErrorClass::InvalidRequest => crate::problem::Failure::NotAQuestion {
                detail: crate::problem::Detail::of(&cause),
            },
            SearchErrorClass::Unavailable => crate::problem::Failure::Unavailable,
            SearchErrorClass::Internal => crate::problem::Failure::Internal,
        }
    })?;
    if omit_prose {
        result.omit_prose();
    }
    let body = serde_json::to_value(result).map_err(|_cause| crate::problem::Failure::Internal)?;
    Ok(([(axum::http::header::CACHE_CONTROL, "private, no-store")], axum::Json(body)))
}
