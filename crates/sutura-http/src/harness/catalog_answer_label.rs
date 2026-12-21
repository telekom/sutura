//! `GET /v1/catalog` names the column a labelled metric or dimension answers under, and leaves every
//! other entry's JSON exactly as it was.

use axum::body::Body;
use axum::http::StatusCode;
use sutura_config::Environment;
use sutura_domain::catalog::answer_label_bundle;

use super::{over, settings};
use crate::testing::{call, fake_warehouse, request};

#[tokio::test]
async fn a_labelled_entry_carries_its_answer_label_and_an_unlabelled_one_is_unchanged() {
    let app = over(
        answer_label_bundle().expect("the fixture bundle loads"),
        fake_warehouse(),
        settings(Environment::Development, ""),
    );
    let (status, body) = call(&app, request("GET", "/v1/catalog", None, Body::empty())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let parsed: serde_json::Value = serde_json::from_str(&body).expect("a catalog body is JSON");
    let entry = |name: &str| {
        parsed["metrics"]
            .as_array()
            .expect("metrics is an array")
            .iter()
            .find(|metric| metric["name"] == name)
            .unwrap_or_else(|| panic!("{name} is listed: {body}"))
    };
    let period = entry("period");
    assert_eq!(period["answer_label"], "period_value", "{body}");
    assert_eq!(period["dimensions"][0]["name"], "period", "{body}");
    assert_eq!(period["dimensions"][0]["answer_label"], "period_kind", "{body}");
    assert_eq!(
        period["dimensions"][1],
        serde_json::json!({ "name": "region", "description": "", "filterable": false }),
        "an unlabelled dimension keeps its keys: {body}"
    );
    let revenue = entry("revenue");
    assert!(revenue.get("answer_label").is_none(), "{body}");
    assert_eq!(
        revenue["dimensions"][0],
        serde_json::json!({ "name": "region", "description": "", "filterable": false }),
        "{body}"
    );
}
