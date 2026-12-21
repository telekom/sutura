//! What a failed catalog search logs: the cause chain for a failure that is the deployment's, and
//! nothing for a request the caller can correct.

use sutura_app::catalog_search::{FederatedPage, SearchError};
use sutura_app::catalog_search_cursor::CursorError;
use sutura_app::catalog_search_merge::MergeOrder;
use sutura_domain::catalog::CatalogSearchRequest;
use sutura_domain::identity::RequestContext;
use sutura_domain::pinned::PinnedDefinitions;
use sutura_domain::plan::remote::{LegWire, RemoteLegOutcome};
use sutura_domain::warehouse::ParamValue;
use sutura_domain::warehouse::deadline::Deadline;

use super::fixtures::{captured, json_lines};
use super::*;
use crate::surface::{Surface, SurfaceFailure};
use crate::testing::state_over;
use sutura_app::surface::{Adopted, NotAdopted};

/// A service that answers everything as `inner` does except a catalog search, which fails as `error` says.
struct SearchFails {
    inner: Arc<dyn Surface>,
    error: fn() -> SearchError,
}

impl Surface for SearchFails {
    fn definitions(&self) -> Arc<PinnedDefinitions> {
        self.inner.definitions()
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

    fn adopt(&self, next: PinnedDefinitions) -> Result<Adopted, NotAdopted> {
        self.inner.adopt(next)
    }

    fn answer(
        &self,
        context: &RequestContext,
        query: &sutura_domain::query::Query,
        deadline: Deadline,
    ) -> Result<sutura_domain::query::ToolOutcome, SurfaceFailure> {
        self.inner.answer(context, query, deadline)
    }

    fn run_sql(
        &self,
        context: &RequestContext,
        statement: &sutura_domain::raw::RawStatement,
        deadline: Deadline,
    ) -> Result<sutura_domain::raw::RawOutcome, SurfaceFailure> {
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
        self.inner.spend_headroom_bytes()
    }

    fn spent_bytes_total(&self) -> Option<u64> {
        self.inner.spent_bytes_total()
    }

    fn catalog_dials(&self, context: &RequestContext) -> bool {
        self.inner.catalog_dials(context)
    }

    fn hidden_models(
        &self,
        context: &RequestContext,
        pinned: &PinnedDefinitions,
        deadline: Deadline,
    ) -> Result<sutura_domain::visibility::HiddenModels, SurfaceFailure> {
        self.inner.hidden_models(context, pinned, deadline)
    }
}

/// `POST /v1/catalog/search` against a service whose search fails as `error` says: the status and
/// what was logged.
fn searched(error: fn() -> SearchError) -> (StatusCode, String, String) {
    let inner = LocalService::start(
        &catalog_of(bundle()),
        fake_warehouse(),
        sink(),
        crate::testing::broker(),
        sutura_domain::plan::RefusingCombiner,
        1 << 30,
    )
    .expect("the test bundle validates");
    let state = state_over(
        Arc::new(SearchFails {
            inner: Arc::new(inner),
            error,
        }),
        settings(Environment::Development, ""),
    );
    let app = crate::router(&state).expect("the test router assembles");
    captured(
        sutura_config::LogFormat::Bunyan,
        &app,
        request("POST", "/v1/catalog/search", None, Body::from(r#"{"limit":10}"#)),
    )
}

#[test]
fn an_internal_search_failure_logs_the_cause_behind_it() {
    let (status, body, rendered) = searched(|| SearchError::Cursor(CursorError::Entropy(getrandom::Error::UNSUPPORTED)));
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
    let line = json_lines(&rendered)
        .into_iter()
        .find(|line| {
            line["msg"]
                .as_str()
                .is_some_and(|msg| msg.contains("the catalog search could not answer"))
        })
        .unwrap_or_else(|| panic!("the failure was not logged: {rendered}"));
    let deepest = getrandom::Error::UNSUPPORTED.to_string();
    assert!(
        line["causes"].as_str().is_some_and(|causes| causes.contains(&deepest)),
        "the chain behind the error was not logged: {line}"
    );
    assert!(!body.contains(&deepest), "{body}");
}

#[test]
fn a_search_request_the_caller_can_correct_logs_no_error_on_http() {
    let (status, body, rendered) = searched(|| SearchError::InvalidRequest);
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(!rendered.contains("could not answer"), "{rendered}");
    assert!(
        json_lines(&rendered)
            .iter()
            .all(|line| line["level"].as_u64().is_some_and(|level| level < 50)),
        "{rendered}"
    );
}
