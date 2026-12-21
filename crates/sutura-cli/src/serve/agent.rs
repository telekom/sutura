//! Building the agent-surface transport, under the `agent` feature.
//!
//! One function, gated at the call site: turn the erased serving surface and the settings into an
//! [`sutura_http::AgentMount`] for the composition root to attach. Nothing here can be reached in a
//! build that did not link `sutura_mcp` - the whole file is `#[cfg(feature = "agent")]`, and the
//! refusal for "enabled but this build has no transport" lives in `main.rs` beside the other boot
//! refusals rather than here.

use std::sync::Arc;

use sutura_app::surface::{Adopted, NotAdopted, Surface, SurfaceFailure};
use sutura_domain::identity::RequestContext;
use sutura_domain::pinned::PinnedDefinitions;
use sutura_domain::query::{Query, ToolOutcome};
use sutura_domain::warehouse::deadline::Deadline;
use sutura_http::SpendHeadroomPush;

/// The erased serving service behind a [`Surface`].
///
/// `sutura_mcp::http::service` is generic over a *sized* `S: Surface`, but this composition root
/// erases the adapter to `Arc<dyn Surface>` for the HTTP surface (`type Serving` in `main.rs`) -
/// PR3's "a root nests the service itself" cannot run over an erased object. This wrapper forwards
/// every method to the `dyn`, giving the transport a sized `Surface` to hold without un-erasing.
///
/// **It also pushes this replica's spend headroom after every answered call.** `/mcp` answers
/// through the same [`Surface`] and charges the same ledger as the HTTP query route, but the agent
/// transport cannot link `sutura-http` (a transport never links another transport), so the gauge
/// it must keep honest lives here instead - the composition root hands this wrapper the same
/// `sutura_runtime::Gauge` the HTTP route writes, so both surfaces drive one
/// `sutura_spend_headroom_bytes` series.
///
/// The handle arrives as a [`SpendHeadroomPush`] rather than an `Option<Gauge>`, so this wrapper
/// cannot be built over a gauge that is not the served state's own, and a build over no gauge at
/// all had to say `NoCeilingConfigured` out loud.
struct Serving {
    surface: Arc<dyn Surface>,
    spend_headroom: SpendHeadroomPush,
}

impl Surface for Serving {
    fn search_catalog(
        &self,
        context: &RequestContext,
        can_run_sql: bool,
        request: &sutura_domain::catalog::CatalogSearchRequest,
        order: sutura_app::catalog_search_merge::MergeOrder,
        catalogs: Option<&[String]>,
        after: Option<&str>,
        deadline: Deadline,
    ) -> Result<sutura_app::catalog_search::FederatedPage, sutura_app::catalog_search::SearchError> {
        self.surface
            .search_catalog(context, can_run_sql, request, order, catalogs, after, deadline)
    }

    fn adopt_with_catalog_search(
        &self,
        next: PinnedDefinitions,
        search: sutura_app::catalog_search::SearchRegistry,
    ) -> Result<Adopted, NotAdopted> {
        self.surface.adopt_with_catalog_search(next, search)
    }

    fn definitions(&self) -> Arc<PinnedDefinitions> {
        self.surface.definitions()
    }
    fn adopt(&self, next: PinnedDefinitions) -> Result<Adopted, NotAdopted> {
        self.surface.adopt(next)
    }
    fn answer(&self, context: &RequestContext, query: &Query, deadline: Deadline) -> Result<ToolOutcome, SurfaceFailure> {
        let answered = self.surface.answer(context, query, deadline);
        // Pushed regardless of whether this answered, refused or failed: a charge is a reservation
        // never released, so the ledger can have moved even where the call went on to fail - the
        // same reading the HTTP query route takes right after `Surface::answer`.
        self.push_headroom();
        answered
    }
    fn run_sql(
        &self,
        context: &RequestContext,
        statement: &sutura_domain::raw::RawStatement,
        deadline: Deadline,
    ) -> Result<sutura_domain::raw::RawOutcome, SurfaceFailure> {
        let answered = self.surface.run_sql(context, statement, deadline);
        self.push_headroom();
        answered
    }
    fn run_remote_leg(
        &self,
        context: &RequestContext,
        leg: sutura_domain::plan::remote::LegWire,
        params: Vec<sutura_domain::warehouse::ParamValue>,
        deadline: Deadline,
    ) -> Result<sutura_domain::plan::remote::RemoteLegOutcome, SurfaceFailure> {
        let ran = self.surface.run_remote_leg(context, leg, params, deadline);
        self.push_headroom();
        ran
    }

    fn spend_headroom_bytes(&self) -> Option<u64> {
        self.surface.spend_headroom_bytes()
    }

    fn spent_bytes_total(&self) -> Option<u64> {
        self.surface.spent_bytes_total()
    }

    fn catalog_dials(&self, context: &RequestContext) -> bool {
        self.surface.catalog_dials(context)
    }

    fn hidden_models(
        &self,
        context: &RequestContext,
        pinned: &PinnedDefinitions,
        deadline: Deadline,
    ) -> Result<sutura_domain::visibility::HiddenModels, SurfaceFailure> {
        self.surface.hidden_models(context, pinned, deadline)
    }

    fn worker_slots_wanted(&self) -> Option<&sutura_domain::plan::WorkerSlotsWanted> {
        self.surface.worker_slots_wanted()
    }

    fn catalog_status(&self) -> sutura_domain::pinned::CatalogLoadStatus {
        self.surface.catalog_status()
    }

    fn per_catalog_status(&self) -> Vec<sutura_domain::pinned::PerCatalogStatus> {
        self.surface.per_catalog_status()
    }
}

impl Serving {
    /// Pushes this replica's current spend headroom and running spend total, if this deployment has
    /// a spend ceiling at all. Mirrors `ServiceState::record_spend_headroom`: a `None` reading
    /// leaves the gauge and the counter untouched rather than fabricating zero. The counter is
    /// raised to the cumulative total - `add` would double-count a reading that already carries
    /// every byte admitted so far.
    fn push_headroom(&self) {
        if let (Some(gauge), Some(bytes)) = (self.spend_headroom.gauge(), self.spend_headroom_bytes()) {
            gauge.set(bytes);
        }
        if let Some(total) = self.spent_bytes_total() {
            self.spend_headroom.push_spend_total(total);
        }
    }
}

/// The mounted streamable-HTTP transport over the serving surface, ready for
/// [`sutura_http::ServiceState::with_agent_surface`].
///
/// `sutura_mcp::http::service` is always `Asking::PerRequest` and needs the server's execution
/// bound and per-request deadline; the bound is the process's own `Admission`, shared with the HTTP
/// surface, so both transports answer under one permit set and one deadline.
///
/// **Fallible since `telekom/sutura#776`**, for the reason [`crate::commands::agent_instructions`]
/// already states: an operator-configured `prompt.instructions_file` that cannot be read is a
/// startup refusal naming the path, not a served surface that silently omitted the operator's own
/// section. The surface renders its `initialize` prompt per request, over the caller's view of the
/// exact bundle `Surface::answer` computes against - never a second catalog load that could drift
/// from it.
#[cfg(test)]
pub(crate) fn mount(
    service: Arc<dyn Surface>,
    settings: &sutura_config::Settings,
    admission: sutura_runtime::Admission,
    spend_headroom: SpendHeadroomPush,
) -> Result<sutura_http::AgentMount, String> {
    mount_at(
        service,
        settings,
        admission,
        spend_headroom,
        sutura_config::McpPath::conventional(),
    )
}

pub(super) fn mount_at(
    service: Arc<dyn Surface>,
    settings: &sutura_config::Settings,
    admission: sutura_runtime::Admission,
    spend_headroom: SpendHeadroomPush,
    path: sutura_config::McpPath,
) -> Result<sutura_http::AgentMount, String> {
    // One read, two uses: the surface folds the operator's raw text into the prompt it renders AND
    // carries it through the catalog tool - never a second read of the same path that could disagree.
    let (tools, operator_instructions) = crate::commands::served_prompt(settings)?;
    let operator_instructions = operator_instructions.map(std::sync::Arc::from);
    let serving = Arc::new(Serving {
        surface: service,
        spend_headroom: spend_headroom.clone(),
    });
    Ok(sutura_http::AgentMount::at(
        sutura_mcp::http::service(
            serving,
            crate::commands::catalog_prose(settings.prompt().catalog_prose()),
            settings.prompt().list_physical_schema(),
            settings.ceilings(),
            admission,
            settings.server().request_timeout(),
            settings.server().max_body(),
            tools,
            operator_instructions,
        ),
        spend_headroom,
        path,
    ))
}
