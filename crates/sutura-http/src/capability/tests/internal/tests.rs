//! A matched route no row names keeps the fail-closed refusal.

use crate::capability::{establish_asked, require_capability};

/// A matched route no row names under any method keeps the fail-closed `500`: the `405` is for a
/// wrong method on a governed route only.
#[tokio::test]
async fn a_matched_route_no_row_names_is_still_refused_as_internal() {
    let settings = sutura_config::Settings::load(&sutura_config::Sources::defaults(sutura_config::Environment::Development))
        .expect("the default settings load");
    let service = crate::surface::LocalService::start(
        &crate::testing::catalog_of(crate::testing::bundle()),
        crate::testing::fake_warehouse(),
        crate::testing::sink(),
        crate::testing::broker(),
        sutura_domain::plan::RefusingCombiner,
        1 << 30,
    )
    .expect("the test bundle validates");
    let state = crate::testing::state_over(std::sync::Arc::new(service), settings);
    let app = axum::Router::new()
        .route("/v1/rogue", axum::routing::get(|| async { axum::http::StatusCode::OK }))
        .route_layer(axum::middleware::from_fn_with_state(state.clone(), require_capability))
        .route_layer(axum::middleware::from_fn_with_state(state, establish_asked));
    let mut rogue = crate::testing::request("GET", "/v1/rogue", None, axum::body::Body::empty());
    rogue.extensions_mut().insert(crate::correlation::Drawn([7; 16]));
    let (status, body) = crate::testing::call(&app, rogue).await;
    assert_eq!(status, axum::http::StatusCode::INTERNAL_SERVER_ERROR, "{body}");
    assert!(body.contains(r#""code":"internal""#), "{body}");
}
