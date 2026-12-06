//! Startup summarizes models omitted from planned SQL by reason.

use crate::harness::{TOKEN, config_path, derived_beside, example_root, raw_sql_settings, start_configured, v1};

#[test]
fn startup_summarises_models_and_columns_omitted_from_planned_sql() {
    let case = "planned-type-warnings";
    let original = example_root().join("catalog");
    let settings = raw_sql_settings(case);
    let catalog = derived_beside(&config_path(case));
    let mut directories = vec![(original.clone(), catalog.clone())];
    while let Some((source, target)) = directories.pop() {
        std::fs::create_dir_all(&target).expect("the warning fixture directory is writable");
        for entry in std::fs::read_dir(source).expect("the example catalog section is readable") {
            let entry = entry.expect("the example catalog document is readable");
            let destination = target.join(entry.file_name());
            if entry.path().is_dir() {
                directories.push((entry.path(), destination));
            } else {
                std::fs::copy(entry.path(), destination).expect("the example catalog document is copyable");
            }
        }
    }
    let customers = catalog.join("models/customers.md");
    let text = std::fs::read_to_string(&customers).expect("the customers model is readable");
    let undeclared = text.replace("  - name: region\n    type: VARCHAR\n", "  - name: region\n");
    assert_ne!(undeclared, text, "the region fixture must lose its declared type");
    std::fs::write(customers, undeclared).expect("the model with an undeclared type is written");
    let settings = settings.replace(
        &format!("dir: \"{}\"", original.display()),
        &format!("dir: \"{}\"", catalog.display()),
    );
    let served = start_configured(case, &settings);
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
    assert_eq!(warning["excluded_models"], 2, "{warning}");
    assert_eq!(warning["unsupported_columns"], 1, "{warning}");
    assert_eq!(warning["undeclared_columns"], 1, "{warning}");
    assert!(!warning.to_string().contains(TOKEN));
    let reply = served.post(
        &v1(sutura_http::constants::base_paths::RUN_SQL),
        Some(TOKEN),
        &serde_json::json!({"statement": "select * from fct_subscription_monthly"}).to_string(),
    );
    assert_eq!(reply.status, 422, "{}", reply.body);
    assert_eq!(reply.json()["code"], "unknown_table", "{}", reply.body);
}
