//! The per-caller catalog narrowing `describe_catalog` and `initialize` share.

use std::sync::Arc;
use std::time::Instant;

use rmcp::model::{CallToolResult, ErrorData};
use sutura_app::agent_result::AgentFailure;
use sutura_app::surface::{Surface, SurfaceFailure};
use sutura_runtime::AtCapacity;

use super::RenderedCause;
use super::metered::Turn;
use sutura_config::RequestTimeout;
use sutura_domain::warehouse::deadline::Deadline;

use crate::wire::{CatalogContent, NamesIndexContent};

/// The served bundle, as THIS caller's view, rendered as a tool result.
///
/// **No data system and no slot**: it reads the validated bundle being served, taken once for this
/// call, so a refresh that lands while it renders does not change what it renders. The same
/// judgement `sutura_http::routes::v1::catalog` makes, for the same reason. It is `async` only for
/// [`hidden_for`], which dials a source that narrows the catalog per caller and nothing else.
///
/// **The view is the caller's at this door - `docs/adr/0028`.** A caller sees only the metrics its
/// mapped audiences name, mirrored from `sutura_http::routes::v1::catalog`'s `CatalogBody::of(&view, …)`.
/// `scoped_for` reads an absent or process-owner caller as `Subject::TheDeploymentItself`, which
/// maps to the whole bundle, so an operator in stdio mode still sees exactly what they always saw;
/// a verified caller sees the bundle cut to their grant. That the renderer CANNOT skip the scope is
/// the point of taking `&ScopedView` rather than a bare `&PinnedDefinitions`.
///
/// **The `initialize.instructions` prompt goes through the same view.** `initialize` renders it
/// per caller with `sutura_app::prompt::render`, which takes a `&ScopedView` too, so its
/// metric list and knowledge sections withhold what this listing withholds. What neither scopes is
/// the operator's own text, which is deployment-wide by design.
///
/// **No audit record either, and that is deliberate rather than an omission.**
/// `sutura_domain::audit::CallRecord` records the outcome of a *question*, and this is not one - there
/// is no `ToolOutcome` to derive a record from and `Surface::definitions` writes none. So the
/// invariant *every outcome is recorded before it is returned* is untouched: this produces no outcome.
/// Whether reading the catalog is itself worth a record is a real question and the answer would be a
/// third `RecordedOutcome` variant, which is a change to what a record means rather than a field added
/// to one.
pub(super) async fn describe<S>(
    service: &Arc<S>,
    turn: Turn<'_>,
    context: &sutura_domain::identity::RequestContext,
    reply: RequestTimeout,
    prose: sutura_app::prompt::CatalogProse,
    operator_instructions: Option<&str>,
    list_physical_schema: bool,
    model: Option<String>,
    metric: Option<String>,
    query: &super::describe::NamesQuery<'_>,
) -> Result<CallToolResult, ErrorData>
where
    S: Surface,
{
    let &super::describe::NamesQuery {
        model_prefix,
        names,
        after,
    } = query;
    // Mutually exclusive by the tool's own doc comment on `DescribeCatalogArgs` - checked before
    // either name is parsed, so a caller that sent both gets one refusal rather than whichever
    // parse error happened to run first.
    if model.is_some() && metric.is_some() {
        return Err(super::describe::model_and_metric_together());
    }
    // `names` and `model_prefix` are a different mode and a different narrowing from `model`/
    // `metric` - checked up front for the same reason the pair above is, so a caller that combined
    // modes gets one refusal naming the actual conflict rather than a silent pick of one.
    if names && (model.is_some() || metric.is_some()) {
        return Err(super::describe::names_incompatible_with_model_or_metric());
    }
    if model_prefix.is_some() && (model.is_some() || metric.is_some()) {
        return Err(super::describe::model_prefix_incompatible_with_model_or_metric());
    }
    if after.is_some() && !names {
        return Err(super::describe::after_requires_names());
    }
    if model_prefix.is_some_and(str::is_empty) {
        return Err(super::describe::empty_model_prefix());
    }
    // The setting reaches the CONTENT and not only the rendering, which is the whole of `H1` in
    // `#266`: the text block honoured it while `structured_content` beside it carried every
    // description, so a deployment that had withheld its catalog prose shipped it anyway to any
    // client reading the structured half. `CatalogContent::of_with_physical_schema` cannot be
    // called without the answer.
    //
    // And the view is built here, from the caller this request's own verification resolved - see the
    // doc above for why `scoped_for` maps an absent or process-owner caller to the whole bundle.
    let definitions = service.definitions();
    let hidden = match hidden_for(service, turn, context, &definitions, reply).await {
        Ok(hidden) => hidden,
        Err(Narrowing::Shed(ref shed)) => return Ok(super::outcome::at_capacity(shed)),
        Err(Narrowing::TimedOut) => {
            tracing::warn!(
                request_timeout_seconds = reply.seconds(),
                "gave up waiting for the per-caller catalog listing; it still runs and keeps its slot"
            );
            return Ok(super::outcome::failed(AgentFailure::Unavailable));
        }
        Err(Narrowing::Failed(ref failure)) => return Ok(super::outcome::could_not_answer(failure)),
    };
    let view = sutura_app::scoped_for(&definitions, context).hiding(hidden);

    // `names: true` is a separate mode entirely - a names-only, paged index rather than the full
    // listing - so it is answered and returned here, before `model`/`metric` are even parsed (the
    // checks above already proved neither was given alongside it).
    if names {
        let listing = match NamesIndexContent::of(&view, after, model_prefix) {
            Ok(listing) => listing,
            Err(error) => return Err(super::describe::malformed_names_cursor(&error)),
        };
        return Ok(super::outcome::success(&listing, listing.as_text()));
    }

    // Canonical names take the scoped map lookup; a discovery dataset name is compared exactly
    // against this caller's visible models. Both resolve to a canonical `ModelName` for the
    // remaining filters, and absent/invisible models stay indistinguishable per `docs/adr/0028`.
    let model = match model {
        Some(raw) => {
            let name = match sutura_app::catalog_lookup::visible_model_by_identifier(&view, &raw) {
                Ok(Some(model)) => model.name().clone(),
                Ok(None) => match sutura_domain::model::ModelName::parse(&raw) {
                    Ok(name) => name,
                    Err(error) => return Err(RenderedCause::of(&error).into_error_data()),
                },
                Err(_) => return Err(super::describe::ambiguous_model_identifier(&raw)),
            };
            Some(name)
        }
        None => None,
    };
    // **Accepting the name is not granting the model.** `view.model(name)` alone would refuse this
    // caller a dictionary-inferred model's own name even though a metric already in `view` discloses
    // it; the second arm widens only WHICH NAMES this call answers to, never what
    // `CatalogContent::of_with_physical_schema` goes on to render for that name below - its
    // `metrics` filter and, with `list_physical_schema`, its columns still come from this same
    // unwidened `view`, so a model with no audience of its own still yields no columns here even
    // though its name is accepted.
    if let Some(name) = &model
        && view.model(name).is_none()
        && view.metrics().all(|metric| metric.model() != name)
    {
        return Err(super::describe::unknown_model(name));
    }
    // `metric` mirrors `model`: parsed into the same newtype every other identifier goes through,
    // then checked against THIS caller's view - `ScopedView::metric` already applies the same
    // visibility rule `view.model`/`view.metrics()` do, so an existing but invisible metric is
    // refused exactly as an absent one is, per `docs/adr/0028`.
    let metric = metric
        .map(|raw| sutura_domain::model::MetricName::parse(&raw))
        .transpose()
        .map_err(|error| RenderedCause::of(&error).into_error_data());
    let metric = match metric {
        Ok(metric) => metric,
        Err(error) => return Err(error),
    };
    if let Some(name) = &metric
        && view.metric(name).is_none()
    {
        return Err(super::describe::unknown_metric(name));
    }
    // The operator's own text - the raw value, before it was folded into the rendered prompt - rides
    // the catalog tool so a gateway that surfaces only tools (and never delivers
    // `initialize.instructions`) still reaches the operator's rules.
    let listing = CatalogContent::of_with_physical_schema(
        &view,
        prose,
        operator_instructions,
        list_physical_schema,
        model.as_ref(),
        metric.as_ref(),
        model_prefix,
    );
    Ok(super::outcome::success(&listing, listing.as_text()))
}
/// The models this caller is not shown, asked on the blocking pool because a source that narrows
/// the catalog per caller is dialled under the caller's own credential -
/// `docs/adr/20261125083027-catalog-visibility-per-caller.md`. Fails closed: a failure is returned,
/// never an empty set standing in for one. A panic on the pool is a [`SurfaceFailure::Miswired`].
///
/// Where narrowing would dial out ([`Surface::catalog_dials`]) it first takes an admission slot from
/// `turn`, the one a question takes, and holds it until the listing returns.
///
/// The wait for the slot and for the listing is bounded by `reply`, as a question's is. Limit: only
/// the caller's wait ends there; a listing already on the blocking pool runs on and keeps its slot
/// until it returns, as a timed-out question does.
pub(super) async fn hidden_for<S>(
    service: &Arc<S>,
    turn: Turn<'_>,
    context: &sutura_domain::identity::RequestContext,
    definitions: &Arc<sutura_domain::pinned::PinnedDefinitions>,
    reply: RequestTimeout,
) -> Result<sutura_domain::visibility::HiddenModels, Narrowing>
where
    S: Surface,
{
    let deadline = Deadline::opened_at(Instant::now(), reply.budget());
    let narrowing = async {
        let slot = if service.catalog_dials(context) {
            Some(turn.admit().await.map_err(Narrowing::Shed)?)
        } else {
            None
        };
        let (service, context, pinned) = (Arc::clone(service), context.clone(), Arc::clone(definitions));
        sutura_runtime::spawn_carrying_span(move || {
            let hidden = service.hidden_models(&context, &pinned, deadline);
            drop(slot);
            hidden
        })
        .await
        .unwrap_or_else(|panicked| {
            Err(SurfaceFailure::Miswired {
                cause: Box::new(panicked),
            })
        })
        .map_err(Narrowing::Failed)
    };
    tokio::time::timeout(reply.duration(), narrowing)
        .await
        .unwrap_or(Err(Narrowing::TimedOut))
}

/// Why a caller's view could not be narrowed.
#[derive(Debug)]
pub(super) enum Narrowing {
    /// Every slot was taken for the whole admission window.
    Shed(AtCapacity),
    /// The reply deadline passed before the listing returned.
    TimedOut,
    Failed(SurfaceFailure),
}

/// The JSON-RPC error `initialize` answers when the caller's view could not be narrowed, fail
/// closed: never the whole bundle. One code per thing a client can act on, in the server range -
/// `docs/adr/20261125083027-catalog-visibility-per-caller.md` lists them.
pub(super) fn initialize_error(narrowing: &Narrowing) -> rmcp::ErrorData {
    use rmcp::model::ErrorCode;
    let (code, message) = match *narrowing {
        Narrowing::Failed(SurfaceFailure::NotLinked { .. }) => (
            NOT_LINKED,
            "identity_not_linked: link your account at the identity provider, then reconnect",
        ),
        Narrowing::Failed(SurfaceFailure::Broker { .. }) => (
            IDENTITY_UNAVAILABLE,
            "identity_unavailable: the identity provider did not answer; reconnect later",
        ),
        Narrowing::Failed(SurfaceFailure::Warehouse { .. }) => (
            UNAVAILABLE,
            "unavailable: a source did not list what you may see; reconnect later",
        ),
        Narrowing::TimedOut => (
            UNAVAILABLE,
            "unavailable: a source did not list what you may see in time; reconnect later",
        ),
        Narrowing::Shed(_) => (AT_CAPACITY, "at_capacity: every slot is taken; reconnect later"),
        Narrowing::Failed(SurfaceFailure::Compile { .. } | SurfaceFailure::Miswired { .. }) => {
            return rmcp::ErrorData::internal_error("internal: this deployment could not narrow the catalog", None);
        }
    };
    rmcp::ErrorData::new(ErrorCode(code), message, None)
}

/// `initialize`'s code for a caller with no linked account at the identity provider.
pub(super) const NOT_LINKED: i32 = -32_011;
/// `initialize`'s code for an identity provider that did not answer.
pub(super) const IDENTITY_UNAVAILABLE: i32 = -32_012;
/// `initialize`'s code for a source that did not list.
pub(super) const UNAVAILABLE: i32 = -32_013;
/// `initialize`'s code for a shed narrowing.
pub(super) const AT_CAPACITY: i32 = -32_014;

#[cfg(test)]
mod tests;
