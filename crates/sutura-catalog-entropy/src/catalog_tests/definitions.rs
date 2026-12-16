//! What a product's linked contracts may and may not do to each other.

use super::*;

fn contract(id: &str, model: &str, properties: &Value) -> Value {
    json!({
        "id": id,
        "kind": "DataContract",
        "apiVersion": "v3.1.0",
        "servers": [{"type": "postgres", "host": "db.example", "database": "ledger", "schema": "public"}],
        "schema": [{"name": model, "properties": [
            {"name": "amount", "physicalType": "integer"},
            {"name": "day", "physicalType": "date"}
        ]}],
        "customProperties": properties
    })
}

fn metric_over(model: &str) -> Value {
    json!([{
        "property": "sutura_metrics",
        "value": [{
            "name": "revenue",
            "definition": {
                "model": model,
                "measure": {"simple": {"aggregate": "sum", "column": "amount"}},
                "time_column": "day",
                "grains": ["month"]
            }
        }]
    }])
}

/// One product with a port per contract, both bound by the same server binding.
fn linked(first: &Value, second: &Value) -> (EntropyCatalog, FakeServer) {
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "product-1"}])),
        Scripted::ok(&json!([first, second])),
        Scripted::ok(&json!({
            "id": "product-1",
            "kind": "DataProduct",
            "apiVersion": "v1.0.0",
            "outputPorts": [
                {"name": "first", "contractId": "contract-1"},
                {"name": "second", "contractId": "contract-2"}
            ]
        })),
    ]);
    let binding = Binding::new(
        Backend::Postgres,
        String::from("postgres"),
        BTreeMap::from([(String::from("host"), String::from("db.example"))]),
        SourceName::parse("warehouse").expect("valid source name"),
    )
    .expect("binding has a field beyond type");
    (catalog(&server, vec![binding]), server)
}

#[test]
fn a_contract_metric_on_another_contracts_model_is_skipped_and_counted() {
    let (catalog, server) = linked(
        &contract("contract-1", "orders", &metric_over("invoices")),
        &contract("contract-2", "invoices", &json!([])),
    );
    let bundle = catalog.load().expect("one bad metric does not refuse the load");
    assert_eq!(bundle.definitions().models().len(), 2);
    assert!(bundle.definitions().metrics().is_empty());
    assert_eq!(catalog.load_status().counts().get("metric_model"), Some(&1));
    drop(server.finish());
}

#[test]
fn a_contract_metric_on_its_own_model_loads() {
    let (catalog, server) = linked(
        &contract("contract-1", "orders", &metric_over("orders")),
        &contract("contract-2", "invoices", &json!([])),
    );
    let bundle = catalog.load().expect("a metric over the contract's own model loads");
    assert_eq!(bundle.definitions().metrics().len(), 1);
    drop(server.finish());
}

#[test]
fn two_linked_contracts_with_one_model_name_are_both_dropped() {
    let (catalog, server) = linked(
        &contract("contract-1", "orders", &json!([])),
        &contract("contract-2", "orders", &json!([])),
    );
    assert!(matches!(catalog.load().err(), Some(CatalogError::Empty)));
    let status = catalog.load_status();
    assert_eq!(status.counts().get("duplicate_model"), Some(&2), "{status:?}");
    drop(server.finish());
}
