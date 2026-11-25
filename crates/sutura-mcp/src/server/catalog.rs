//! The per-caller catalog narrowing `describe_catalog` and `initialize` share.

use std::sync::Arc;
use std::time::Instant;

use sutura_app::surface::{Surface, SurfaceFailure};
use sutura_config::RequestTimeout;
use sutura_domain::warehouse::deadline::Deadline;

/// The models this caller is not shown, asked on the blocking pool because a source that narrows
/// the catalog per caller is dialled under the caller's own credential -
/// `docs/adr/20261125083027-catalog-visibility-per-caller.md`. Fails closed: a failure is returned,
/// never an empty set standing in for one. A panic on the pool is a [`SurfaceFailure::Miswired`].
pub(super) async fn hidden_for<S>(
    service: &Arc<S>,
    context: &sutura_domain::identity::RequestContext,
    definitions: &Arc<sutura_domain::pinned::PinnedDefinitions>,
    reply: RequestTimeout,
) -> Result<sutura_domain::visibility::HiddenModels, SurfaceFailure>
where
    S: Surface,
{
    let deadline = Deadline::opened_at(Instant::now(), reply.budget());
    let (service, context, pinned) = (Arc::clone(service), context.clone(), Arc::clone(definitions));
    sutura_runtime::spawn_carrying_span(move || service.hidden_models(&context, &pinned, deadline))
        .await
        .unwrap_or_else(|panicked| {
            Err(SurfaceFailure::Miswired {
                cause: Box::new(panicked),
            })
        })
}
