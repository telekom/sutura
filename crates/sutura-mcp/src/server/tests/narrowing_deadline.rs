//! The per-caller narrowing a catalog call waits for is bounded by the reply deadline.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rmcp::{serve_client, serve_server};
use sutura_app::agent_result::AgentFailure;
use sutura_app::prompt::CatalogProse;
use sutura_app::surface::{Adopted, NotAdopted, Surface, SurfaceFailure};
use sutura_app::{Capability, Permitted};
use sutura_domain::identity::RequestContext;
use sutura_domain::pinned::PinnedDefinitions;
use sutura_domain::plan::remote::{LegWire, RemoteLegOutcome};
use sutura_domain::query::{Query, ToolOutcome};
use sutura_domain::raw::{RawOutcome, RawStatement};
use sutura_domain::visibility::HiddenModels;
use sutura_domain::warehouse::ParamValue;
use sutura_domain::warehouse::deadline::Deadline;

use super::{admission, call, reply, served, text_of};
use crate::AgentSurface;
use crate::testing::{self, FailingSurface};

/// A surface whose per-caller narrowing does not return until released, standing in for a source
/// that does not answer the listing.
struct SlowToNarrow {
    inner: FailingSurface,
    held: Arc<AtomicBool>,
}

impl Surface for SlowToNarrow {
    fn definitions(&self) -> Arc<PinnedDefinitions> {
        self.inner.definitions()
    }

    fn adopt(&self, next: PinnedDefinitions) -> Result<Adopted, NotAdopted> {
        self.inner.adopt(next)
    }

    fn answer(&self, context: &RequestContext, query: &Query, deadline: Deadline) -> Result<ToolOutcome, SurfaceFailure> {
        self.inner.answer(context, query, deadline)
    }

    fn run_sql(
        &self,
        context: &RequestContext,
        statement: &RawStatement,
        deadline: Deadline,
    ) -> Result<RawOutcome, SurfaceFailure> {
        self.inner.run_sql(context, statement, deadline)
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

    fn spend_headroom_bytes(&self) -> Option<u64> {
        None
    }

    fn spent_bytes_total(&self) -> Option<u64> {
        None
    }

    fn catalog_dials(&self, _context: &RequestContext) -> bool {
        true
    }

    fn hidden_models(
        &self,
        _context: &RequestContext,
        _pinned: &PinnedDefinitions,
        _deadline: Deadline,
    ) -> Result<HiddenModels, SurfaceFailure> {
        let give_up = Instant::now() + Duration::from_secs(20);
        while self.held.load(Ordering::SeqCst) && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(HiddenModels::none())
    }
}

#[tokio::test]
async fn describe_catalog_answers_inside_the_reply_deadline_when_narrowing_does_not_return() {
    let overlay = "server:\n  request_timeout_seconds: 3\n";
    let held = Arc::new(AtomicBool::new(false));
    let surface = SlowToNarrow {
        inner: FailingSurface::new(),
        held: Arc::clone(&held),
    };
    let client = served(
        surface,
        Permitted::every_capability(),
        CatalogProse::Quoted,
        admission(overlay),
        reply(overlay),
    )
    .await;
    held.store(true, Ordering::SeqCst);
    let asked = client.call_tool(call(Capability::DescribeCatalog.id(), &serde_json::json!({})));
    let answered = tokio::time::timeout(Duration::from_secs(8), asked).await;
    held.store(false, Ordering::SeqCst);
    let result = answered
        .expect("the call answered inside the reply deadline")
        .expect("a bounded wait is a tool failure, not a protocol error");
    assert_eq!(result.is_error, Some(true), "{result:?}");
    let text = text_of(&result);
    assert!(text.contains("the data system did not answer"), "{text}");
    assert!(
        !text.contains("time range"),
        "advice for a question was given for a listing: {text}"
    );
    let structured = result.structured_content.as_ref().expect("a failure carries its code");
    assert_eq!(structured["code"], AgentFailure::Unavailable.code(), "{structured}");
    assert_eq!(structured["retry"], AgentFailure::Unavailable.retry().code(), "{structured}");
    drop(client.cancel().await);
}

#[tokio::test]
async fn initialize_answers_inside_the_reply_deadline_when_narrowing_does_not_return() {
    let overlay = "server:\n  request_timeout_seconds: 3\n";
    let held = Arc::new(AtomicBool::new(true));
    let surface = SlowToNarrow {
        inner: FailingSurface::new(),
        held: Arc::clone(&held),
    };
    let (client_side, server_side) = tokio::io::duplex(64 * 1024);
    let server = serve_server(
        AgentSurface::new(
            Arc::new(surface),
            crate::Asking::TheProcessOwner {
                permitted: Permitted::every_capability(),
            },
            CatalogProse::Quoted,
            admission(overlay),
            reply(overlay),
            testing::instructions(),
            testing::operator_instructions(),
        ),
        server_side,
    );
    let handshake = async {
        let client = serve_client((), client_side);
        tokio::join!(Box::pin(server), Box::pin(client))
    };
    let finished = tokio::time::timeout(Duration::from_secs(8), handshake).await;
    held.store(false, Ordering::SeqCst);
    let (_server, client) = finished.expect("initialize answered inside the reply deadline");
    let Err(error) = client else {
        panic!("a narrowing that timed out must not render the unnarrowed prompt");
    };
    let rmcp::service::ClientInitializeError::JsonRpcError(data) = error else {
        panic!("expected a protocol error, got {error:?}");
    };
    assert_eq!(data.code.0, super::super::catalog::UNAVAILABLE, "{data:?}");
}
