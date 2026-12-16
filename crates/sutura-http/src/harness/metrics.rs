//! `/metrics`, through the assembled router.
//!
//! Its own file for the same mechanical reason `catalog_prose` has one: `harness.rs` is at the
//! `max-lines` bound. These are the tests `docs/adr/0015` asks for - the separate credential, the
//! exact series set, the governance-versus-fault split, the disclosure exclusions, and a scrape that
//! does not block on work in flight - each driven through the real router rather than a bare
//! registry, because the wiring is the half a component test cannot see.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::StatusCode;
use sutura_config::Environment;
use sutura_domain::identity::Presented;
use sutura_domain::model::SourceName;
use sutura_domain::plan::{
    AnchorPlan, ArmLegs, DrillAcrossCombiner, DrillAcrossPlan, Executable, FederatedAnswerRefusal, FederatedPlan,
    FederationCombiner, Legs, NothingCombined,
};
use sutura_domain::source::{AcknowledgementReason, ImpersonationCapability, SharedIdentityDeclared, SourcePosture};
use sutura_domain::warehouse::arrow::of_rows;
use sutura_domain::warehouse::deadline::Deadline;
use sutura_domain::warehouse::estimate::EstimatedBytes;
use sutura_domain::warehouse::{AnchorRows, PreFlight, ResultBatches, RowSet, Value, Warehouse};

use super::{app, metrics_settings, over};
use crate::testing::{
    A_QUESTION, ANCHORED_VALUE, WarehouseThatFailsToExecute, broker, bundle, call, catalog_of, request, sink, source, state_over,
    two_source_bundle, unanchored_bundle, warehouse_that_answers_past_the_row_cap, warehouse_that_can_be_held,
};

/// The metrics credential, distinct from the API token, for the cases that configure one.
const METRICS_TOKEN: &str = "0123456789abcdef0123456789abcdf0";

fn metrics_settings_with(server: &str, additional: &str) -> sutura_config::Settings {
    super::settings(
        Environment::Development,
        &format!(
            "security:\n  access_token: \"{}\"\n  tls_termination: \"sidecar\"\n  \
             metrics_token: \"{METRICS_TOKEN}\"\nserver:\n  host: \"0.0.0.0\"\n{server}runtime:\n  \
             engine_worker_threads: 3\n  max_concurrent_queries: 4\n{additional}",
            super::TOKEN
        ),
    )
}

async fn scrape(app: &axum::Router) -> String {
    let (status, body) = call(app, request("GET", "/metrics", Some(METRICS_TOKEN), Body::empty())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

fn sample(exposition: &str, name: &str) -> u64 {
    let prefix = format!("{name} ");
    exposition
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("the exposition has no sample named {name}: {exposition}"))
        .parse()
        .unwrap_or_else(|cause| panic!("{name} is not an integer sample: {cause}"))
}

fn question_total(exposition: &str) -> u64 {
    exposition
        .lines()
        .filter_map(|line| line.strip_prefix("sutura_questions_total{"))
        .map(|sample| {
            sample
                .split_once(' ')
                .unwrap_or_else(|| panic!("a question sample has no value: {sample}"))
                .1
                .parse::<u64>()
                .unwrap_or_else(|cause| panic!("a question sample is not an integer: {cause}"))
        })
        .sum()
}

/// The rendered exposition of a freshly assembled router, exactly.
///
/// **The snapshot the issue asks for, and its job is review.** Every series and every label this
/// deployment can ever export is one line in here, so an added label or family is a visible diff
/// rather than a silent cardinality or disclosure change. It is deterministic because the test
/// settings pin `runtime.engine_worker_threads` and a fresh router has observed nothing.
const EXPECTED_EXPOSITION: &str = r#"# TYPE sutura_questions_total counter
sutura_questions_total{code="answer"} 0
sutura_questions_total{code="at_capacity"} 0
sutura_questions_total{code="budget_exhausted"} 0
sutura_questions_total{code="host_not_allowed"} 0
sutura_questions_total{code="identity_not_linked"} 0
sutura_questions_total{code="identity_unavailable"} 0
sutura_questions_total{code="insufficient_scope"} 0
sutura_questions_total{code="internal"} 0
sutura_questions_total{code="method_not_allowed"} 0
sutura_questions_total{code="no_randomness"} 0
sutura_questions_total{code="not_a_question"} 0
sutura_questions_total{code="rate_limited"} 0
sutura_questions_total{code="refused"} 0
sutura_questions_total{code="timeout"} 0
sutura_questions_total{code="too_large"} 0
sutura_questions_total{code="tool_not_enabled"} 0
sutura_questions_total{code="unauthorized"} 0
sutura_questions_total{code="unavailable"} 0
sutura_questions_total{code="unusable_bill_to"} 0
# TYPE sutura_refusals_total counter
sutura_refusals_total{reason="address_outside_domains"} 0
sutura_refusals_total{reason="bill_to_not_allowed"} 0
sutura_refusals_total{reason="budget_exhausted"} 0
sutura_refusals_total{reason="credential_unavailable"} 0
sutura_refusals_total{reason="cross_model_ratio_link_ambiguous"} 0
sutura_refusals_total{reason="cross_model_ratio_without_shared_calendar"} 0
sutura_refusals_total{reason="cross_model_ratio_without_shared_dimension"} 0
sutura_refusals_total{reason="deadline_exceeded"} 0
sutura_refusals_total{reason="dimension_not_conformed"} 0
sutura_refusals_total{reason="dimension_not_filterable"} 0
sutura_refusals_total{reason="dimension_not_permitted"} 0
sutura_refusals_total{reason="dimension_value_not_allowed"} 0
sutura_refusals_total{reason="duplicate_dimension"} 0
sutura_refusals_total{reason="duplicate_metric_name"} 0
sutura_refusals_total{reason="federated_answer_not_well_formed"} 0
sutura_refusals_total{reason="federation_link_type_mismatch"} 0
sutura_refusals_total{reason="federation_not_executable"} 0
sutura_refusals_total{reason="grain_not_supported"} 0
sutura_refusals_total{reason="metric_unknown"} 0
sutura_refusals_total{reason="no_billing_project"} 0
sutura_refusals_total{reason="node_lost"} 0
sutura_refusals_total{reason="plan_needs_too_many_lookup_legs"} 0
sutura_refusals_total{reason="plan_spans_too_many_sources"} 0
sutura_refusals_total{reason="plan_tables_share_an_identifier"} 0
sutura_refusals_total{reason="question_needs_too_many_legs"} 0
sutura_refusals_total{reason="remote_leg_not_certified"} 0
sutura_refusals_total{reason="resources_exhausted"} 0
sutura_refusals_total{reason="result_too_large"} 0
sutura_refusals_total{reason="source_refused"} 0
sutura_refusals_total{reason="source_unavailable"} 0
sutura_refusals_total{reason="time_range_too_long"} 0
sutura_refusals_total{reason="too_many_dimensions"} 0
sutura_refusals_total{reason="too_many_filters"} 0
sutura_refusals_total{reason="too_many_metrics"} 0
sutura_refusals_total{reason="top_over_uncertified_rows"} 0
sutura_refusals_total{reason="workers_not_ready"} 0
# TYPE sutura_question_duration_seconds histogram
sutura_question_duration_seconds_bucket{le="0.01"} 0
sutura_question_duration_seconds_bucket{le="0.05"} 0
sutura_question_duration_seconds_bucket{le="0.1"} 0
sutura_question_duration_seconds_bucket{le="0.5"} 0
sutura_question_duration_seconds_bucket{le="1"} 0
sutura_question_duration_seconds_bucket{le="2"} 0
sutura_question_duration_seconds_bucket{le="5"} 0
sutura_question_duration_seconds_bucket{le="10"} 0
sutura_question_duration_seconds_bucket{le="30"} 0
sutura_question_duration_seconds_bucket{le="60"} 0
sutura_question_duration_seconds_bucket{le="+Inf"} 0
sutura_question_duration_seconds_sum 0
sutura_question_duration_seconds_count 0
# TYPE sutura_execution_slots gauge
sutura_execution_slots 4
# TYPE sutura_execution_slots_in_use gauge
sutura_execution_slots_in_use 0
# TYPE sutura_admission_shed_total counter
sutura_admission_shed_total 0
# TYPE sutura_admission_wait_seconds histogram
sutura_admission_wait_seconds_bucket{le="0.001"} 0
sutura_admission_wait_seconds_bucket{le="0.01"} 0
sutura_admission_wait_seconds_bucket{le="0.1"} 0
sutura_admission_wait_seconds_bucket{le="1"} 0
sutura_admission_wait_seconds_bucket{le="5"} 0
sutura_admission_wait_seconds_bucket{le="30"} 0
sutura_admission_wait_seconds_bucket{le="+Inf"} 0
sutura_admission_wait_seconds_sum 0
sutura_admission_wait_seconds_count 0
# TYPE sutura_rate_limited_total counter
sutura_rate_limited_total{tier="public"} 0
sutura_rate_limited_total{tier="general"} 0
sutura_rate_limited_total{tier="metrics"} 0
# TYPE sutura_rate_limit_buckets gauge
sutura_rate_limit_buckets{tier="public"} 0
sutura_rate_limit_buckets{tier="general"} 0
sutura_rate_limit_buckets{tier="metrics"} 0
# TYPE sutura_unauthorized_total counter
sutura_unauthorized_total 0
# TYPE sutura_answer_rows histogram
sutura_answer_rows_bucket{le="1"} 0
sutura_answer_rows_bucket{le="10"} 0
sutura_answer_rows_bucket{le="100"} 0
sutura_answer_rows_bucket{le="1000"} 0
sutura_answer_rows_bucket{le="10000"} 0
sutura_answer_rows_bucket{le="100000"} 0
sutura_answer_rows_bucket{le="+Inf"} 0
sutura_answer_rows_sum 0
sutura_answer_rows_count 0
# TYPE sutura_engine_worker_threads gauge
sutura_engine_worker_threads 3
# TYPE sutura_catalog_metrics gauge
sutura_catalog_metrics 1
# TYPE sutura_catalog_skips_total gauge
sutura_catalog_skips_total 0
"#;

#[tokio::test]
async fn the_metrics_token_is_separate_from_the_api_token() {
    let app = app(metrics_settings(Environment::Development));
    // No credential is refused.
    assert_eq!(
        call(&app, request("GET", "/metrics", None, Body::empty())).await.0,
        StatusCode::UNAUTHORIZED
    );
    // The ORDINARY API token is refused - this is the whole separation `docs/adr/0015` Decision 1
    // exists for. A holder of the API token can ask any question, so reusing it for a scrape is the
    // privilege escalation the separate credential prevents.
    assert_eq!(
        call(&app, request("GET", "/metrics", Some(super::TOKEN), Body::empty()))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    // A wrong credential is refused.
    assert_eq!(
        call(
            &app,
            request("GET", "/metrics", Some("0123456789abcdef0123456789abcdfF"), Body::empty())
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    // The metrics credential succeeds.
    assert_eq!(
        call(&app, request("GET", "/metrics", Some(METRICS_TOKEN), Body::empty()))
            .await
            .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn two_authorization_lines_are_refused_on_metrics_even_when_each_carries_the_metrics_token() {
    let app = app(metrics_settings(Environment::Development));
    let mut twice = request("GET", "/metrics", Some(METRICS_TOKEN), Body::empty());
    let line = twice.headers().get("authorization").expect("the bearer line").clone();
    assert!(twice.headers_mut().append("authorization", line));
    assert_eq!(call(&app, twice).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn metrics_and_non_question_routes_never_move_the_question_family() {
    let app = app(metrics_settings(Environment::Development));
    assert_eq!(
        call(&app, request("GET", "/metrics", None, Body::empty())).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, request("GET", "/v1/catalog", Some(super::TOKEN), Body::empty()))
            .await
            .0,
        StatusCode::OK
    );

    let exposition = scrape(&app).await;
    assert_eq!(question_total(&exposition), 0, "{exposition}");
    assert_eq!(
        sample(&exposition, "sutura_question_duration_seconds_count"),
        0,
        "{exposition}"
    );
    assert_eq!(sample(&exposition, "sutura_unauthorized_total"), 1, "{exposition}");
}

#[tokio::test]
async fn a_non_question_rate_limit_moves_only_the_surface_counter() {
    let app = app(metrics_settings_with(
        "",
        "rate_limit:\n  enabled: true\n  api_per_second: 1\n  api_burst: 1\n",
    ));
    assert_eq!(
        call(&app, request("GET", "/v1/catalog", Some(super::TOKEN), Body::empty()))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, request("GET", "/v1/catalog", Some(super::TOKEN), Body::empty()))
            .await
            .0,
        StatusCode::TOO_MANY_REQUESTS
    );

    let exposition = scrape(&app).await;
    assert_eq!(question_total(&exposition), 0, "{exposition}");
    assert_eq!(
        sample(&exposition, "sutura_question_duration_seconds_count"),
        0,
        "{exposition}"
    );
    assert_eq!(
        sample(&exposition, r#"sutura_rate_limited_total{tier="general"}"#),
        1,
        "{exposition}"
    );
}

#[tokio::test]
async fn every_terminal_question_moves_one_code_and_one_duration() {
    let app = app(metrics_settings(Environment::Development));

    assert_eq!(
        call(&app, request("POST", "/v1/query", None, Body::from(A_QUESTION))).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from("{")))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION)))
            .await
            .0,
        StatusCode::OK
    );

    let exposition = scrape(&app).await;
    assert_eq!(question_total(&exposition), 3, "{exposition}");
    assert_eq!(
        sample(&exposition, r#"sutura_questions_total{code="unauthorized"}"#),
        1,
        "{exposition}"
    );
    assert_eq!(
        sample(&exposition, r#"sutura_questions_total{code="not_a_question"}"#),
        1,
        "{exposition}"
    );
    assert_eq!(
        sample(&exposition, r#"sutura_questions_total{code="answer"}"#),
        1,
        "{exposition}"
    );
    assert_eq!(
        sample(&exposition, "sutura_question_duration_seconds_count"),
        3,
        "{exposition}"
    );
    assert_eq!(
        sample(&exposition, "sutura_admission_wait_seconds_count"),
        1,
        "only the answered request reaches admission: {exposition}"
    );
    assert_eq!(sample(&exposition, "sutura_answer_rows_count"), 1, "{exposition}");
}

#[tokio::test]
async fn a_query_rejected_by_the_body_bound_is_counted_once() {
    let app = app(metrics_settings_with(
        "  max_body_bytes: 8\n",
        "rate_limit:\n  enabled: true\n",
    ));
    assert_eq!(
        call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION)))
            .await
            .0,
        StatusCode::PAYLOAD_TOO_LARGE
    );

    let exposition = scrape(&app).await;
    assert_eq!(question_total(&exposition), 1, "{exposition}");
    assert_eq!(
        sample(&exposition, r#"sutura_questions_total{code="too_large"}"#),
        1,
        "{exposition}"
    );
    assert_eq!(
        sample(&exposition, "sutura_question_duration_seconds_count"),
        1,
        "{exposition}"
    );
}

#[tokio::test]
async fn a_rate_limited_query_moves_both_the_surface_and_question_counters() {
    let app = app(metrics_settings_with(
        "",
        "rate_limit:\n  enabled: true\n  api_per_second: 1\n  api_burst: 1\n",
    ));
    assert_eq!(
        call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION)))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION)))
            .await
            .0,
        StatusCode::TOO_MANY_REQUESTS
    );

    let exposition = scrape(&app).await;
    assert_eq!(question_total(&exposition), 2, "{exposition}");
    assert_eq!(
        sample(&exposition, r#"sutura_questions_total{code="rate_limited"}"#),
        1,
        "{exposition}"
    );
    assert_eq!(
        sample(&exposition, r#"sutura_rate_limited_total{tier="general"}"#),
        1,
        "{exposition}"
    );
    assert_eq!(
        sample(&exposition, "sutura_question_duration_seconds_count"),
        2,
        "{exposition}"
    );
}

#[tokio::test]
async fn a_timed_out_query_is_counted_once() {
    let (engine, held) = warehouse_that_can_be_held();
    // Two seconds is the smallest bound `RequestTimeout::parse` accepts - one second cannot afford
    // `docs/adr/0029`'s reply margin.
    let app = over(
        bundle(),
        engine,
        metrics_settings_with("  request_timeout_seconds: 2\n", "rate_limit:\n  enabled: true\n"),
    );
    held.arm();
    let (status, _) = call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION))).await;
    held.release();
    assert_eq!(status, StatusCode::REQUEST_TIMEOUT);

    let exposition = scrape(&app).await;
    assert_eq!(question_total(&exposition), 1, "{exposition}");
    assert_eq!(
        sample(&exposition, r#"sutura_questions_total{code="timeout"}"#),
        1,
        "{exposition}"
    );
    assert_eq!(
        sample(&exposition, "sutura_question_duration_seconds_count"),
        1,
        "{exposition}"
    );
}

#[tokio::test]
async fn the_rendered_exposition_is_exactly_these_series() {
    // The exact-set test `docs/adr/0015` Decision 5 asks for as the second layer: the label TYPE
    // stops caller text, and this stops an author adding a family or a label dimension. A scrape of
    // the real router, so the deployment-wide gauges `ServiceState::new` registers are in it too.
    let app = app(metrics_settings(Environment::Development));
    let (status, body) = call(&app, request("GET", "/metrics", Some(METRICS_TOKEN), Body::empty())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, EXPECTED_EXPOSITION);
}

#[tokio::test]
async fn a_refusal_and_a_fault_are_different_series() {
    // **The paging decision, and the reason this whole issue exists.** A governance refusal is a
    // correct outcome and must not page anybody; a fault must. Both are counted on the same family,
    // separated by `code`, so an operator can alert on the fault codes without silence around them.
    let app = app(metrics_settings(Environment::Development));
    // `dimension_not_permitted` is a `ToolOutcome::Refusal`: the catalog governed it.
    let (status, refused) = call(
        &app,
        request(
            "POST",
            "/v1/query",
            Some(super::TOKEN),
            Body::from(
                r#"{"metrics":["revenue"],"grain":"month","range":{"start":"2026-06-01","end":"2026-07-01"},"dimensions":["channel"]}"#,
            ),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{refused}");
    assert!(refused.contains(r#""outcome":"refusal""#), "{refused}");
    assert!(refused.contains(r#""code":"dimension_not_permitted""#), "{refused}");

    let faulting = over(
        unanchored_bundle(),
        WarehouseThatFailsToExecute::new(source()),
        metrics_settings(Environment::Development),
    );
    let (status, body) = call(
        &faulting,
        request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION)),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");

    let (_, body) = call(&app, request("GET", "/metrics", Some(METRICS_TOKEN), Body::empty())).await;
    assert!(body.contains(r#"sutura_questions_total{code="refused"} 1"#), "{body}");
    // A refusal did NOT page: no fault code moved, and no unauthorized attempt was invented.
    assert!(body.contains(r#"sutura_questions_total{code="unavailable"} 0"#), "{body}");
    assert!(body.contains(r#"sutura_questions_total{code="internal"} 0"#), "{body}");
    assert_eq!(
        refusals(&body, "dimension_not_permitted"),
        1,
        "the refusal has its own reason: {body}"
    );

    let (_, body) = call(&faulting, request("GET", "/metrics", Some(METRICS_TOKEN), Body::empty())).await;
    assert!(body.contains(r#"sutura_questions_total{code="unavailable"} 1"#), "{body}");
    assert!(body.contains(r#"sutura_questions_total{code="refused"} 0"#), "{body}");
    assert!(
        !body
            .lines()
            .any(|line| line.starts_with("sutura_refusals_total{") && !line.ends_with(" 0")),
        "a fault is not a refusal, so it moves no reason: {body}"
    );
}

/// Reads one `sutura_refusals_total{reason}` sample, and fails loudly on a reason the family was not
/// registered with rather than reading it as zero.
fn refusals(exposition: &str, reason: &str) -> u64 {
    sample(exposition, &format!(r#"sutura_refusals_total{{reason="{reason}"}}"#))
}

#[tokio::test]
async fn an_answer_past_the_row_cap_is_counted_under_result_too_large() {
    // The rate `docs/adr/0015`'s `refused` bucket could not give: how often the row cap refuses,
    // separate from every other governance refusal. One question over the single-source path.
    let app = over(
        unanchored_bundle(),
        warehouse_that_answers_past_the_row_cap(),
        metrics_settings(Environment::Development),
    );
    let (status, body) = call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION))).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");

    let exposition = scrape(&app).await;
    assert_eq!(refusals(&exposition, "result_too_large"), 1, "{exposition}");
    assert_eq!(refusals(&exposition, "metric_unknown"), 0, "{exposition}");
    assert_eq!(
        sample(&exposition, r#"sutura_questions_total{code="refused"}"#),
        1,
        "the coarse family still counts the same refusal once: {exposition}"
    );
}

#[tokio::test]
async fn a_filter_count_past_the_limit_is_counted_under_too_many_filters() {
    let app = app(metrics_settings(Environment::Development));
    let filter = serde_json::json!({"op": "eq", "dimension": "region", "value": "north"});
    let question = serde_json::json!({
        "metrics": ["revenue"],
        "grain": "month",
        "range": {"start": "2026-06-01", "end": "2026-07-01"},
        "filters": vec![filter; 17],
    });
    let (status, body) = call(
        &app,
        request("POST", "/v1/query", Some(super::TOKEN), Body::from(question.to_string())),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    let exposition = scrape(&app).await;
    assert_eq!(refusals(&exposition, "too_many_filters"), 1, "{exposition}");
    assert_eq!(refusals(&exposition, "too_many_dimensions"), 0, "{exposition}");
}

/// A data system that runs a federated leg and answers one cell, over no data system at all.
///
/// `EXECUTES_LEGS` is an associated const of the port, so a fixture that answers `true` is its own
/// type: the shared fakes decline a leg.
struct LegWarehouse {
    source: SourceName,
    posture: SourcePosture,
    result: RowSet,
}

impl Warehouse for LegWarehouse {
    type Error = Infallible;

    const IMPERSONATION: ImpersonationCapability = ImpersonationCapability::NoPlaceForASubject;
    const EXECUTES_LEGS: bool = true;

    fn source(&self) -> &SourceName {
        &self.source
    }

    fn posture(&self) -> &SourcePosture {
        &self.posture
    }

    fn dry_run(
        &self,
        _executable: Executable<'_>,
        _presented: &Presented,
        _deadline: Deadline,
    ) -> Result<PreFlight, Self::Error> {
        Ok(PreFlight::NotAsked)
    }

    fn execute(
        &self,
        _executable: Executable<'_>,
        _presented: &Presented,
        _deadline: Deadline,
    ) -> Result<ResultBatches, Self::Error> {
        Ok(crate::testing::canned(&self.result))
    }

    fn verify_anchor(&self, _plan: AnchorPlan<'_>) -> Result<AnchorRows, Self::Error> {
        Ok(AnchorRows::of(self.result.clone()))
    }
}

/// `two_source_bundle`'s two sources, each a [`LegWarehouse`]: the per-leg gate looks a source up
/// before it asks that source's capability, so one open source would refuse the other first.
fn leg_warehouses() -> sutura_app::Warehouses<LegWarehouse> {
    let leg = |source: SourceName| LegWarehouse {
        source,
        // The reason text `crate::testing::broker`'s grant carries, as `app_with_a_spend_ceiling` writes it.
        posture: SourcePosture::SharedServiceUser {
            declared: SharedIdentityDeclared::of(
                AcknowledgementReason::parse("a transport-layer fake over no data system, in this process")
                    .expect("a fixture reason is a reason"),
            ),
        },
        result: RowSet::new(vec![String::from("revenue")], vec![vec![Value::Integer(197_122)]])
            .expect("a one-cell result is a result set"),
    };
    sutura_app::Warehouses::of(leg(source()))
        .and(leg(SourceName::parse("elsewhere").expect("a test source is a source")))
        .expect("two distinct sources, one registry")
}

/// A combiner whose combined answer is `rows` rows of one column, whatever the legs returned.
///
/// A fake over the port, never a mocked engine: it is what lets a transport test reach the federated
/// bounds `RefusingCombiner` is built to keep it away from.
struct CombinesTo(usize);

impl FederationCombiner for CombinesTo {
    type Error = NothingCombined;

    fn combine(
        &self,
        _plan: &FederatedPlan,
        _legs: Legs<'_>,
        _working_set_bytes: u64,
        _deadline: Deadline,
    ) -> Result<ResultBatches, Self::Error> {
        let columns = [String::from("revenue")];
        // A one-column answer is always well formed, so `NothingCombined` is the arm nothing reaches.
        of_rows(&columns, &vec![vec![Value::Integer(1)]; self.0]).map_err(|_malformed| NothingCombined)
    }

    fn working_set_exhausted(&self, _error: &Self::Error) -> Option<u64> {
        None
    }

    fn answer_not_well_formed(&self, _error: &Self::Error) -> Option<FederatedAnswerRefusal> {
        None
    }

    fn workers_not_ready(&self, _error: &Self::Error) -> Option<sutura_domain::plan::WorkersShort> {
        None
    }

    fn node_lost(&self, _error: &Self::Error) -> bool {
        false
    }
}

impl DrillAcrossCombiner for CombinesTo {
    fn merge(
        &self,
        _plan: &DrillAcrossPlan,
        _arms: &[ArmLegs<'_>],
        _working_set_bytes: u64,
        _deadline: Deadline,
    ) -> Result<ResultBatches, Self::Error> {
        Err(NothingCombined)
    }
}

#[tokio::test]
async fn a_combined_answer_past_the_federated_row_cap_is_counted_under_result_too_large() {
    // The same refusal reached on the federated path: both legs run, the combiner assembles one row
    // more than the cap, and `answer_federated` refuses the combined set. `federation_not_executable`
    // staying at zero is what shows the question got past the per-leg gate to the combine.
    let rows = usize::try_from(sutura_domain::plan::MAX_ROWS).expect("the row cap fits a usize") + 1;
    let service = crate::surface::LocalService::start(
        &catalog_of(two_source_bundle()),
        leg_warehouses(),
        sink(),
        broker(),
        CombinesTo(rows),
        1 << 30,
    )
    .expect("the two-source test bundle validates");
    let app = crate::router(&state_over(Arc::new(service), metrics_settings(Environment::Development)))
        .expect("the test router assembles");
    let asked =
        r#"{"metrics":["revenue"],"grain":"month","range":{"start":"2026-06-01","end":"2026-07-01"},"dimensions":["region"]}"#;
    let (status, body) = call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(asked))).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    assert!(body.contains(r#""code":"result_too_large""#), "{body}");

    let exposition = scrape(&app).await;
    assert_eq!(refusals(&exposition, "result_too_large"), 1, "{exposition}");
    assert_eq!(refusals(&exposition, "federation_not_executable"), 0, "{exposition}");
}

#[tokio::test]
async fn no_series_names_a_source_or_a_question() {
    // `docs/adr/0015`'s disclosure exclusions, asserted over the rendered output rather than
    // assumed: no question text, no metric or dimension name, no source name, no caller address and
    // no credential. The question carries a sentinel no series could contain.
    let app = app(metrics_settings(Environment::Development));
    let sentinel = "sentinel_q7x9";
    let asked = format!(r#"{{"metrics":["{sentinel}"],"grain":"month","range":{{"start":"2026-06-01","end":"2026-07-01"}}}}"#);
    let (status, _) = call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(asked))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, body) = call(&app, request("GET", "/metrics", Some(METRICS_TOKEN), Body::empty())).await;
    assert_eq!(status, StatusCode::OK);
    for forbidden in [
        sentinel,
        // A metric the served catalog defines: a label must never be a question or a catalog name.
        "revenue",
        // The source name the fake bundle declares.
        "local",
        // The credentials, in any form.
        super::TOKEN,
        METRICS_TOKEN,
        // A caller address. `testing::request` inserts a peer address, so this is the address the
        // scrape could have exported as a label and must not.
        "203.0.113",
    ] {
        assert!(!body.contains(forbidden), "the exposition carried `{forbidden}`: {body}");
    }
}

#[tokio::test]
async fn a_scrape_answers_while_a_question_holds_its_slot() {
    // **"A scrape must not make the service work", at the strongest point.** A slot is held until
    // the WORK finishes, and the metrics route is deliberately outside the admission bound, so a
    // scrape during the busiest possible moment answers immediately and OBSERVES the in-flight work
    // rather than blocking on it. The held warehouse is what makes the question stay in flight.
    let (engine, held) = warehouse_that_can_be_held();
    let router = over(bundle(), engine, metrics_settings(Environment::Development));
    held.arm();

    let asking = tokio::spawn({
        let router = router.clone();
        async move {
            call(
                &router,
                request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION)),
            )
            .await
        }
    });

    // Poll rather than sleep: the assertion is that the slot is counted while the work is in
    // flight, and a fixed sleep either makes the test slow or flakes on a loaded machine.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let observed = loop {
        let (status, body) = call(&router, request("GET", "/metrics", Some(METRICS_TOKEN), Body::empty())).await;
        assert_eq!(status, StatusCode::OK);
        if body.contains("sutura_execution_slots_in_use 1") {
            break body;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the in-flight slot was never observed: {body}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    // The scrape saw the work that is holding a slot, which a request counter cannot show.
    assert!(observed.contains("sutura_execution_slots_in_use 1"), "{observed}");

    held.release();
    asking.await.expect("the question task did not panic");
}

/// What every dry run [`PricedWarehouse`] answers is priced at.
const PRICE_BYTES: u64 = 500;

/// A data system whose dry run reports a real byte price - `github.com/telekom/sutura#892`'s own
/// finding is that nothing in this crate's fixtures ever does: every fake `crate::testing` gives
/// answers `PreFlight::NotAsked` or `Accepted { estimated_bytes: None }`, and `sutura_app::lib`'s
/// own comment on `budget_exhausted` says the ledger "only ever refuses for the one adapter that
/// prices today (`BigQuery`)" - which needs a real project this suite cannot reach. This fake is
/// what lets `governance.per_replica_spend_ceiling` move the ledger through the REAL router
/// without one.
struct PricedWarehouse {
    source: SourceName,
    posture: SourcePosture,
    result: RowSet,
}

impl Warehouse for PricedWarehouse {
    type Error = Infallible;

    const IMPERSONATION: ImpersonationCapability = ImpersonationCapability::NoPlaceForASubject;
    const PRICES_DRY_RUN: bool = true;

    fn source(&self) -> &SourceName {
        &self.source
    }

    fn posture(&self) -> &SourcePosture {
        &self.posture
    }

    fn dry_run(
        &self,
        _executable: Executable<'_>,
        _presented: &Presented,
        _deadline: Deadline,
    ) -> Result<PreFlight, Self::Error> {
        Ok(PreFlight::Accepted {
            estimated_bytes: Some(EstimatedBytes::parse(PRICE_BYTES)),
        })
    }

    fn execute(
        &self,
        _executable: Executable<'_>,
        _presented: &Presented,
        _deadline: Deadline,
    ) -> Result<ResultBatches, Self::Error> {
        Ok(crate::testing::canned(&self.result))
    }

    fn verify_anchor(&self, _plan: AnchorPlan<'_>) -> Result<AnchorRows, Self::Error> {
        Ok(AnchorRows::of(self.result.clone()))
    }
}

/// The router over [`PricedWarehouse`], with a real spend ledger read off `settings`'s own
/// `governance.per_replica_spend_ceiling`.
///
/// **`super::over` cannot be reused here.** Every router it assembles keeps
/// `sutura_app::surface::LocalService::start`'s default `SpendLedger::no_budget()` - wiring a
/// configured one is a composition root's own job, `crates/sutura-cli/src/serve.rs`'s
/// `spend_ledger` helper reading `settings.spend_budget()` the same way this does. Mirrored here
/// rather than exercised through `sutura-cli`'s served binary: that binary can only open `files`,
/// `postgres` or `bigquery`, and only `bigquery` ever prices a dry run - so a served-binary version
/// of this cell would need a real `BigQuery` project to drive a single admitted charge, let alone a
/// refusal.
fn app_with_a_spend_ceiling(settings: sutura_config::Settings) -> axum::Router {
    let budget = settings.spend_budget().expect("this settings overlay wrote a ceiling");
    let result = RowSet::new(
        vec![String::from("revenue")],
        vec![vec![Value::Integer(
            ANCHORED_VALUE.parse().expect("the anchored value is an integer"),
        )]],
    )
    .expect("a one-cell result is a result set");
    // The exact reason text `crate::testing::broker`'s grant carries - `Presented::agrees_with`
    // compares the whole acknowledgement, so a fixture posture declaring a different sentence
    // would be refused as a mismatch rather than answer anything.
    let posture = SourcePosture::SharedServiceUser {
        declared: SharedIdentityDeclared::of(
            AcknowledgementReason::parse("a transport-layer fake over no data system, in this process")
                .expect("a fixture reason is a reason"),
        ),
    };
    let warehouses = sutura_app::Warehouses::of(PricedWarehouse {
        source: source(),
        posture,
        result,
    });
    let service = crate::surface::LocalService::start(
        &catalog_of(bundle()),
        warehouses,
        sink(),
        broker(),
        sutura_domain::plan::RefusingCombiner,
        1 << 30,
    )
    .expect("the test bundle validates")
    .with_spend_ledger(sutura_app::SpendLedger::new(Some(sutura_app::SpendBudget::new(
        budget.ceiling_bytes(),
        budget.window(),
    ))));
    crate::router(&state_over(Arc::new(service), settings)).expect("the test router assembles")
}

#[tokio::test]
async fn spend_headroom_moves_with_admitted_calls_and_a_refusal_does_not_reset_it() {
    // The property `github.com/telekom/sutura#892` names as unobserved: the gauge has to track the
    // ledger's CURRENT reading after every answered call, not the one it was registered with at
    // boot. Ceiling and window are chosen so three calls at `PRICE_BYTES` each land on admitted,
    // admitted-exactly-to-the-ceiling, and refused.
    let app = app_with_a_spend_ceiling(metrics_settings_with(
        "",
        "rate_limit:\n  enabled: true\ngovernance:\n  per_replica_spend_ceiling:\n    bytes: 1000\n    window_seconds: 3600\n",
    ));

    // Before any call: the untouched ceiling - the same reading a gauge that never pushed again
    // would still show for the rest of this test, which is exactly what makes the next two
    // assertions worth having rather than one.
    let untouched = scrape(&app).await;
    assert_eq!(sample(&untouched, "sutura_spend_headroom_bytes"), 1_000, "{untouched}");

    assert_eq!(
        call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION)))
            .await
            .0,
        StatusCode::OK
    );
    let after_first = scrape(&app).await;
    // Neither the boot reading nor zero: this is the sample a single-reading assertion could not
    // tell apart from a gauge set once and never touched again.
    assert_eq!(sample(&after_first, "sutura_spend_headroom_bytes"), 500, "{after_first}");

    // 500 + 500 = 1000, exactly the ceiling - `sutura_app::spend`'s own cell holds "spending
    // exactly the ceiling is admitted", so this is still a `200` and drains headroom to zero.
    assert_eq!(
        call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION)))
            .await
            .0,
        StatusCode::OK
    );
    let drained = scrape(&app).await;
    assert_eq!(sample(&drained, "sutura_spend_headroom_bytes"), 0, "{drained}");

    // A third call would put the subject over the ceiling. The refusal itself charges nothing
    // further, so headroom HOLDS at zero rather than reverting to the boot reading - and the route
    // still has to push it, which is the half of the wiring a refusal-shaped answer could skip.
    let (status, body) = call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert!(body.contains(r#""code":"budget_exhausted""#), "{body}");
    let after_refusal = scrape(&app).await;
    assert_eq!(sample(&after_refusal, "sutura_spend_headroom_bytes"), 0, "{after_refusal}");
}

/// The running `sutura_spend_bytes_total` counter moves with the same fixture and the same calls
/// the headroom cell above drives: the route's post-answer push has to raise the counter to the
/// ledger's fresh reading, a refusal charges nothing but must still leave the counter at its
/// current total, and the counter must not reset when the headroom does.
///
/// **The byte amounts are the fixture's own, not chosen here.** `PRICE_BYTES` is 500 and the
/// ceiling overlay is 1000, so two admitted calls take the running total to 500 then 1000 - the
/// same calls, in the same order, as the headroom cell, read off the counter the route pushes
/// rather than the gauge. The series does not exist on a tree without the counter's registration,
/// so this cell is red there; and because the push raises to a reading that already carries every
/// byte admitted so far, an `add`-shaped push (a double-count) would read 1500 after the second
/// call instead of 1000 - this cell reddens that too.
#[tokio::test]
async fn spend_bytes_total_moves_with_admitted_calls_and_a_refusal_does_not_reset_it() {
    // Same ceiling, window and fixture as the headroom cell: three calls at `PRICE_BYTES` each
    // land on admitted, admitted-exactly-to-the-ceiling, and refused.
    let app = app_with_a_spend_ceiling(metrics_settings_with(
        "",
        "rate_limit:\n  enabled: true\ngovernance:\n  per_replica_spend_ceiling:\n    bytes: 1000\n    window_seconds: 3600\n",
    ));

    // Before any call: zero - the untouched total genuinely is zero, unlike the headroom gauge,
    // whose boot reading is the ceiling itself.
    let untouched = scrape(&app).await;
    assert_eq!(sample(&untouched, "sutura_spend_bytes_total"), 0, "{untouched}");

    assert_eq!(
        call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION)))
            .await
            .0,
        StatusCode::OK
    );
    let after_first = scrape(&app).await;
    assert_eq!(sample(&after_first, "sutura_spend_bytes_total"), 500, "{after_first}");

    // 500 + 500 = 1000, exactly the ceiling - the second call is still a `200` and the total
    // doubles. An `add`-shaped push of the fresh 1000 reading over the 500 already held would
    // read 1500 here, which is the double-count this cell exists to refuse.
    assert_eq!(
        call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION)))
            .await
            .0,
        StatusCode::OK
    );
    let drained = scrape(&app).await;
    assert_eq!(sample(&drained, "sutura_spend_bytes_total"), 1_000, "{drained}");

    // A third call is refused and charges nothing further, so the total HOLDS at 1000 - the
    // counter is cumulative across windows and never reset by a refusal, unlike the headroom
    // gauge whose sibling assertion above holds at zero for the opposite reason. The route still
    // has to push on the refusal-shaped answer; a push that stopped here would be invisible on
    // this series but is caught on the gauge's, so the pair covers both halves.
    let (status, body) = call(&app, request("POST", "/v1/query", Some(super::TOKEN), Body::from(A_QUESTION))).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert!(body.contains(r#""code":"budget_exhausted""#), "{body}");
    let after_refusal = scrape(&app).await;
    assert_eq!(sample(&after_refusal, "sutura_spend_bytes_total"), 1_000, "{after_refusal}");
}
