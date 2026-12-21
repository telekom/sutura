//! Which documents and fields never become a metric: a dataset that does not resolve skips its whole
//! document, and a field is a column only by its physical name.

use super::*;

fn skipped(catalog: &EntropyCatalog, server: FakeServer) {
    assert_eq!(metric_names(catalog), Vec::<String>::new());
    assert_eq!(catalog.load_status().counts().get("ossie_model_not_loaded"), Some(&1));
    drop(server.finish());
}

fn naming(contract: &str, schema: &str) -> Value {
    json!([{
        "vendor_name": "ENTROPY_DATA",
        "data": json!({"data_product": "product-1", "data_contract": contract, "schema": schema}).to_string()
    }])
}

#[test]
fn a_dataset_on_a_metadata_only_contract_is_skipped() {
    let semantic = Scripted::ok(&json!([model("contract-1", vec![good("recurring_revenue")])]));
    let (catalog, server) = marketplace_with(json!([]), semantic, 0x0001_0000, "unbound.example", |_contract| {});
    skipped(&catalog, server);
    assert_eq!(catalog.load_status().counts().get("unbound_server"), Some(&1));
}

#[test]
fn a_dataset_naming_another_schema_is_skipped() {
    let mut document = model("contract-1", vec![good("recurring_revenue")]);
    document["datasets"][0]["custom_extensions"] = naming("contract-1", "invoices");
    let (catalog, server) = listed(vec![document]);
    skipped(&catalog, server);
}

#[test]
fn a_partly_resolving_document_is_skipped_whole() {
    let mut document = model("contract-1", vec![good("recurring_revenue")]);
    let mut other = dataset("contract-1");
    other["name"] = json!("elsewhere");
    other["custom_extensions"] = naming("not-a-loaded-contract", "subscriptions");
    document["datasets"] = json!([dataset("contract-1"), other]);
    let (catalog, server) = listed(vec![document]);
    skipped(&catalog, server);
}

#[test]
fn a_field_must_equal_the_physical_name() {
    let mut document = model(
        "contract-1",
        vec![
            metric(
                "by_physical",
                "SUM(subscriptions.physical)",
                extension(&["subscriptions.month"], None),
            ),
            metric(
                "by_logical",
                "SUM(subscriptions.logical)",
                extension(&["subscriptions.month"], None),
            ),
        ],
    );
    document["datasets"][0]["fields"] = json!([
        field("physical", "mrr_p"),
        field("logical", "mrr_cents"),
        field("month", "month")
    ]);
    let (catalog, server) = marketplace_with(
        json!([]),
        Scripted::ok(&json!([document])),
        0x0001_0000,
        "db.example",
        |contract| contract["schema"][0]["properties"][0]["physicalName"] = json!("mrr_p"),
    );
    assert_eq!(metric_names(&catalog), ["by_physical"]);
    assert_eq!(catalog.load_status().counts().get("ossie_metric_not_a_column"), Some(&1));
    drop(server.finish());
}

#[test]
fn a_repeated_vendor_extension_is_refused() {
    let doubled = |extensions: &Value| {
        let mut twice = extensions.clone();
        twice.as_array_mut().expect("a list").push(extensions[0].clone());
        twice
    };
    let mut on_the_metric = good("m");
    on_the_metric["custom_extensions"] = doubled(&on_the_metric["custom_extensions"]);
    assert_eq!(
        compiled(on_the_metric).expect_err("two extensions").reason(),
        "ossie_metric_extension"
    );
    let mut on_the_dataset = model("contract-1", vec![good("m")]);
    on_the_dataset["datasets"][0]["custom_extensions"] = doubled(&on_the_dataset["datasets"][0]["custom_extensions"]);
    let (catalog, server) = listed(vec![on_the_dataset]);
    skipped(&catalog, server);
}

#[test]
fn a_repeated_dialect_entry_is_refused() {
    let mut twice = good("m");
    twice["expression"]["dialects"] = json!([
        {"dialect": "OSSIE_SQL_2026", "expression": "SUM(subscriptions.mrr_cents)"},
        {"dialect": "OSSIE_SQL_2026", "expression": "MAX(subscriptions.mrr_cents)"}
    ]);
    assert_eq!(
        compiled(twice).expect_err("two expressions").reason(),
        "ossie_metric_repeated_dialect"
    );
    let mut field_twice = model("contract-1", vec![good("m")]);
    field_twice["datasets"][0]["fields"][0]["expression"]["dialects"]
        .as_array_mut()
        .expect("a list")
        .push(json!({"dialect": "OSSIE_SQL_2026", "expression": "status"}));
    let (document, executable) = (
        serde_json::from_value::<Document>(field_twice).expect("a well-formed document"),
        executable(),
    );
    assert_eq!(
        render(&document, &executable)
            .expect_err("a field with two expressions")
            .reason(),
        "ossie_metric_not_a_column"
    );
}
