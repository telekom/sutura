//! `GET /v1/catalog` over a deployment whose catalog is narrowed per caller by a source it must dial:
//! a request whose parameters cannot be asked, whatever the caller may see, costs no dial, and a dial
//! is counted as work in flight until it ends.

use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::http::StatusCode;
use sutura_app::visibility::CatalogVisibility;
use sutura_config::Environment;
use sutura_domain::identity::Presented;
use sutura_domain::visibility::{CallerListing, VisibleTables};
use sutura_domain::warehouse::deadline::Deadline;

use super::fixtures::{METRICS_TOKEN, TOKEN, settings};
use crate::surface::LocalService;
use crate::testing::{broker, bundle, call, catalog_of, fake_warehouse, request, sink, source, state_over};

/// The longest a held listing is held, whatever the test does.
const HELD_AT_MOST: Duration = Duration::from_secs(20);

/// A source's listing that counts how often it is asked and, while `held`, does not answer.
pub(super) struct Listing {
    pub(super) calls: Arc<AtomicUsize>,
    pub(super) held: Arc<AtomicBool>,
}

impl CallerListing for Listing {
    type Error = Infallible;

    fn visible_to(&self, _credential: &Presented, _deadline: Deadline) -> Result<VisibleTables, Self::Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let until = Instant::now() + HELD_AT_MOST;
        while self.held.load(Ordering::SeqCst) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(VisibleTables::default())
    }
}

/// A scrapable deployment on loopback, where no rate limit is required, so a scrape that polls for a
/// state is never the reason the answer is a `429`.
fn scrapable() -> sutura_config::Settings {
    settings(
        Environment::Development,
        &format!("security:\n  access_token: \"{TOKEN}\"\n  metrics_token: \"{METRICS_TOKEN}\"\n"),
    )
}

pub(super) fn narrowed_by(listing: Listing, settings: sutura_config::Settings) -> Router {
    let service = LocalService::start(
        &catalog_of(bundle()),
        fake_warehouse(),
        sink(),
        broker(),
        sutura_domain::plan::RefusingCombiner,
        1 << 30,
    )
    .expect("the test bundle validates")
    .with_catalog_visibility(CatalogVisibility::new().listing(source(), listing));
    crate::router(&state_over(Arc::new(service), settings)).expect("the test router assembles")
}

#[tokio::test]
async fn a_catalog_request_wrong_by_its_parameters_dials_no_source() {
    let calls = Arc::new(AtomicUsize::new(0));
    let app = narrowed_by(
        Listing {
            calls: Arc::clone(&calls),
            held: Arc::new(AtomicBool::new(false)),
        },
        settings(Environment::Development, ""),
    );

    let (status, body) = call(
        &app,
        request("GET", "/v1/catalog?model=orders&metric=revenue", None, Body::empty()),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "a refused request dialled the source");

    let (status, body) = call(&app, request("GET", "/v1/catalog", None, Body::empty())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "a request that is answered dials the source once"
    );
}

#[tokio::test]
async fn a_catalog_request_is_counted_as_work_in_flight_while_it_dials() {
    let held = Arc::new(AtomicBool::new(true));
    let calls = Arc::new(AtomicUsize::new(0));
    let router = narrowed_by(
        Listing {
            calls: Arc::clone(&calls),
            held: Arc::clone(&held),
        },
        scrapable(),
    );

    let asking = tokio::spawn({
        let router = router.clone();
        async move { call(&router, request("GET", "/v1/catalog", Some(TOKEN), Body::empty())).await }
    });

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let observed = loop {
        let (status, body) = call(&router, request("GET", "/metrics", Some(METRICS_TOKEN), Body::empty())).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        if body.contains("sutura_execution_slots_in_use 1") {
            break body;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the dialling request was never counted in flight: {body}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    assert!(observed.contains("sutura_execution_slots_in_use 1"), "{observed}");

    held.store(false, Ordering::SeqCst);
    let (status, body) = asking.await.expect("the catalog task did not panic");
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = call(&router, request("GET", "/metrics", Some(METRICS_TOKEN), Body::empty())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(
        body.contains("sutura_execution_slots_in_use 0"),
        "the slot was not released when the request ended: {body}"
    );
}
