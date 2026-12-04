//! How much of the last catalog load or refresh was dropped, by reason - `github.com/telekom/sutura#2138`
//! part d.
//!
//! Counts only, never a name or a value: this is a strict subset of what `GET /catalog` already
//! discloses, but it is governed by its own capability (`sutura_app::Capability::DescribeCatalogStatus`),
//! not `DescribeCatalog`'s - see `crate::capability::governed`'s own comment on that entry for why a
//! smaller disclosure still gets its own scope. The same counts render for every caller who holds
//! that capability; nothing here varies by `Asked::context`.

use axum::Json;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse as _, Response};

use crate::state::ServiceState;
use crate::wire::{CatalogStatusBody, CatalogStatusDetailBody};

/// The tag this route is grouped under in the generated document - the same one `GET /catalog`
/// uses, since this is the same conceptual group, not a second one.
const TAG: &str = "catalog";

/// How many elements the last catalog load or refresh dropped, in total and by reason.
#[utoipa::path(
    get,
    path = "/catalog/status",
    operation_id = "describe_catalog_status",
    tag = TAG,
    responses(
        (status = 200, description = "Counts as of the last load or refresh.", body = CatalogStatusBody),
        (status = 401, description = "No valid bearer token was presented.", body = crate::problem::ProblemBody),
        (
            status = 403,
            description = "TWO THINGS, both `code` with no `outcome`.\n\n\
                           FAILED (`code: insufficient_scope`): your credential is valid and does not \
                           carry the scope this operation requires.\n\n\
                           REFUSED BEFORE ANY CREDENTIAL IS READ (`code: host_not_allowed`, no \
                           `outcome`): this deployment does not answer the `Host` the request names.",
            body = crate::problem::ProblemBody
        ),
        (status = 429, description = "Too many requests from this address.", body = crate::problem::ProblemBody),
        (
            status = 503,
            description = "Worth retrying: `identity_unavailable`, the key set this deployment \
                           verifies tokens against could not be read; or `no_randomness`, the host \
                           gave no randomness for the request's job-label id.",
            body = crate::problem::ProblemBody
        ),
    )
)]
pub(crate) async fn status(State(state): State<ServiceState>) -> Response {
    (
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(CatalogStatusBody::with_per_catalog(
            &state.catalog_status(),
            &state.per_catalog_status(),
        )),
    )
        .into_response()
}

/// The same drop, per element - URN, platform, element path and the typed reason - behind the
/// separate `sutura:catalog.status.detail` scope. Never advertised on the agent surface; see
/// `sutura_app::Capability::DescribeCatalogStatusDetail`'s own documentation for why.
#[utoipa::path(
    get,
    path = "/catalog/status/detail",
    operation_id = "describe_catalog_status_detail",
    tag = TAG,
    responses(
        (
            status = 200,
            description = "Counts and up to the retained bound's worth of offenders as of the last \
                           load or refresh.",
            body = CatalogStatusDetailBody
        ),
        (status = 401, description = "No valid bearer token was presented.", body = crate::problem::ProblemBody),
        (
            status = 403,
            description = "TWO THINGS, both `code` with no `outcome`.\n\n\
                           FAILED (`code: insufficient_scope`): your credential is valid and does not \
                           carry `sutura:catalog.status.detail` - holding `sutura:catalog.status` alone \
                           is not enough, by design.\n\n\
                           REFUSED BEFORE ANY CREDENTIAL IS READ (`code: host_not_allowed`, no \
                           `outcome`): this deployment does not answer the `Host` the request names.",
            body = crate::problem::ProblemBody
        ),
        (status = 429, description = "Too many requests from this address.", body = crate::problem::ProblemBody),
        (
            status = 503,
            description = "Worth retrying: `identity_unavailable`, the key set this deployment \
                           verifies tokens against could not be read; or `no_randomness`, the host \
                           gave no randomness for the request's job-label id.",
            body = crate::problem::ProblemBody
        ),
    )
)]
pub(crate) async fn status_detail(State(state): State<ServiceState>) -> Response {
    (
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(CatalogStatusDetailBody::of(&state.catalog_status())),
    )
        .into_response()
}
