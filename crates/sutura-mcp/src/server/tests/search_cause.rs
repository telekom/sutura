//! What a failed catalog search logs: the cause chain for a failure that is the deployment's, and
//! nothing for a request the caller can correct.

use std::sync::Arc;

use rmcp::ServiceError;
use sutura_app::catalog_search::{FacetOverflow, FederatedPage, SearchError};
use sutura_app::catalog_search_merge::MergeOrder;
use sutura_app::surface::{Adopted, NotAdopted, Surface, SurfaceFailure};
use sutura_config::{LogFilter, LogFormat, ServiceName, TelemetrySettings};
use sutura_domain::catalog::CatalogSearchRequest;
use sutura_domain::identity::RequestContext;
use sutura_domain::pinned::PinnedDefinitions;
use sutura_domain::plan::remote::{LegWire, RemoteLegOutcome};
use sutura_domain::warehouse::ParamValue;
use sutura_domain::warehouse::deadline::Deadline;

use super::{call, connected};
use crate::testing;

/// The failing test surface, except that a catalog search fails as `error` says.
struct SearchFails {
    inner: testing::FailingSurface,
    error: fn() -> SearchError,
}

impl Surface for SearchFails {
    fn hidden_models(
        &self,
        context: &RequestContext,
        pinned: &PinnedDefinitions,
        deadline: Deadline,
    ) -> Result<sutura_domain::visibility::HiddenModels, SurfaceFailure> {
        self.inner.hidden_models(context, pinned, deadline)
    }

    fn catalog_dials(&self, context: &RequestContext) -> bool {
        self.inner.catalog_dials(context)
    }

    fn spent_bytes_total(&self) -> Option<u64> {
        self.inner.spent_bytes_total()
    }

    fn spend_headroom_bytes(&self) -> Option<u64> {
        self.inner.spend_headroom_bytes()
    }

    fn run_remote_leg(
        &self,
        context: &RequestContext,
        leg: LegWire,
        params: Vec<ParamValue>,
        deadline: Deadline,
    ) -> Result<RemoteLegOutcome, SurfaceFailure> {
        self.inner.run_remote_leg(context, leg, params, deadline)
    }

    fn run_sql(
        &self,
        context: &RequestContext,
        statement: &sutura_domain::raw::RawStatement,
        deadline: Deadline,
    ) -> Result<sutura_domain::raw::RawOutcome, SurfaceFailure> {
        self.inner.run_sql(context, statement, deadline)
    }

    fn answer(
        &self,
        context: &RequestContext,
        query: &sutura_domain::query::Query,
        deadline: Deadline,
    ) -> Result<sutura_domain::query::ToolOutcome, SurfaceFailure> {
        self.inner.answer(context, query, deadline)
    }

    fn adopt(&self, next: PinnedDefinitions) -> Result<Adopted, NotAdopted> {
        self.inner.adopt(next)
    }

    fn search_catalog(
        &self,
        _context: &RequestContext,
        _can_run_sql: bool,
        _request: &CatalogSearchRequest,
        _order: MergeOrder,
        _catalogs: Option<&[String]>,
        _after: Option<&str>,
        _deadline: Deadline,
    ) -> Result<FederatedPage, SearchError> {
        Err((self.error)())
    }

    fn definitions(&self) -> Arc<PinnedDefinitions> {
        self.inner.definitions()
    }
}

/// `search_catalog` against a service whose search fails as `error` says: whether the call came back
/// as a protocol error, and what was logged.
fn searched(error: fn() -> SearchError) -> (bool, String) {
    let capture = sutura_runtime::testing::Capture::new();
    let telemetry = TelemetrySettings::new(
        ServiceName::parse("sutura-test").expect("a test service name is a name"),
        LogFilter::parse("info").expect("a test directive is a directive"),
        LogFormat::Bunyan,
        true,
    );
    let subscriber =
        sutura_runtime::telemetry::subscriber(&telemetry, capture.clone()).expect("a valid directive builds a subscriber");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("the test runtime builds");
    let protocol_error = tracing::subscriber::with_default(subscriber, || {
        runtime.block_on(async {
            let surface = SearchFails {
                inner: testing::FailingSurface::new(),
                error,
            };
            let client = connected(surface).await;
            let answered = client
                .call_tool(call("search_catalog", &serde_json::json!({"limit": 10})))
                .await;
            drop(client.cancel().await);
            matches!(answered, Err(ServiceError::McpError(_)))
        })
    });
    (protocol_error, capture.contents())
}

#[test]
fn an_internal_search_failure_is_logged_with_its_cause_chain_field() {
    let (protocol_error, rendered) = searched(|| SearchError::Facets(FacetOverflow));
    assert!(!protocol_error, "an internal failure is a tool result");
    let logged = rendered
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|line| {
            line["msg"]
                .as_str()
                .is_some_and(|msg| msg.contains("the catalog search could not answer"))
        })
        .unwrap_or_else(|| panic!("the failure was not logged: {rendered}"));
    assert!(
        logged.get("causes").is_some(),
        "the cause chain field was not logged: {logged}"
    );
}

#[test]
fn a_search_request_the_caller_can_correct_logs_no_error_on_mcp() {
    let (protocol_error, rendered) = searched(|| SearchError::InvalidRequest);
    assert!(protocol_error, "a correctable request is a protocol error");
    assert!(!rendered.contains("could not answer"), "{rendered}");
}
