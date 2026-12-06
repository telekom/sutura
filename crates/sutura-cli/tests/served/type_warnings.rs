//! Startup names each model omitted from planned SQL and the declarations responsible.

use crate::harness::{TOKEN, raw_sql_settings, start_configured, v1};

#[test]
fn startup_summarises_models_and_columns_omitted_from_planned_sql() {
    let served = start_configured("planned-type-warnings", &raw_sql_settings("planned-type-warnings"));
    let warnings: Vec<serde_json::Value> = served
        .startup
        .iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .filter(|line: &serde_json::Value| {
            line["msg"] == "models excluded from planned run_sql because column types are unsupported or undeclared"
        })
        .collect();
    assert_eq!(warnings.len(), 1, "one startup summary covers all exclusions: {warnings:?}");
    let warning = warnings.first().expect("fallbacks produce a startup summary");
    assert_eq!(warning["level"], 40, "{warning}");
    assert!(warning["excluded_models"].as_u64().unwrap_or_default() > 0, "{warning}");
    assert!(warning["unsupported_columns"].as_u64().unwrap_or_default() > 0, "{warning}");
    assert_eq!(warning["undeclared_columns"], 0, "{warning}");
    assert!(!warning.to_string().contains(TOKEN));
    let reply = served.post(
        &v1(sutura_http::constants::base_paths::RUN_SQL),
        Some(TOKEN),
        &serde_json::json!({"statement": "select * from fct_subscription_monthly"}).to_string(),
    );
    assert_eq!(reply.status, 422, "{}", reply.body);
}
