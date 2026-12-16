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
    let binding = warehouse();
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

fn warehouse() -> Binding {
    Binding::new(
        Backend::Postgres,
        String::from("postgres"),
        BTreeMap::from([(String::from("host"), String::from("db.example"))]),
        SourceName::parse("warehouse").expect("valid source name"),
    )
    .expect("binding has a field beyond type")
}

/// A load's outcome and the status it left behind.
type Loaded = (
    Result<sutura_domain::pinned::PinnedDefinitions, CatalogError>,
    sutura_domain::pinned::CatalogLoadStatus,
);

fn load_with_assemblies(contracts: &[Value], product: &Value, rounds: usize) -> Loaded {
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "product-1"}])),
        Scripted::ok(&json!(contracts)),
        Scripted::ok(product),
    ]);
    let binding = warehouse();
    let catalog = catalog(&server, vec![binding]).with_assemblies(rounds);
    let loaded = catalog.load();
    let status = catalog.load_status();
    drop(server.finish());
    (loaded, status)
}

#[test]
fn a_load_that_spends_its_assemblies_is_refused_and_a_clean_one_settles_in_one() {
    let (contracts, product) = single_contract();
    assert!(matches!(
        load_with_assemblies(&contracts, &product, 0).0,
        Err(CatalogError::Reassembly)
    ));
    let settled = load_with_assemblies(&contracts, &product, 1)
        .0
        .expect("one assembly settles a load with nothing to exclude");
    assert_eq!(settled.definitions().models().len(), 1);
}

#[test]
fn a_metric_the_consistency_check_names_is_dropped_by_one_more_assembly() {
    let mut properties = metric_over("model_0");
    let mut broken = properties[0]["value"][0].clone();
    broken["name"] = json!("broken");
    broken["definition"]["measure"]["simple"]["column"] = json!("missing");
    properties[0]["value"].as_array_mut().expect("a list").push(broken);
    let contracts = vec![contract("contract-0", "model_0", &properties)];
    let product = json!({
        "id": "product-1", "kind": "DataProduct", "apiVersion": "v1.0.0",
        "outputPorts": [{"name": "port_0", "contractId": "contract-0"}]
    });
    assert!(matches!(
        load_with_assemblies(&contracts, &product, 1).0,
        Err(CatalogError::Reassembly)
    ));
    let (loaded, status) = load_with_assemblies(&contracts, &product, 2);
    let settled = loaded.expect("a second assembly drops the named metric");
    assert_eq!(status.counts().get("inconsistent_metric"), Some(&1), "{status:?}");
    let names: Vec<&str> = settled
        .definitions()
        .metrics()
        .keys()
        .map(sutura_domain::model::MetricName::as_str)
        .collect();
    assert_eq!(names, ["revenue"]);
}

/// One product with one port to one contract that declares nothing to exclude.
fn single_contract() -> (Vec<Value>, Value) {
    let contracts = vec![contract("contract-0", "model_0", &metric_over("model_0"))];
    let product = json!({
        "id": "product-1", "kind": "DataProduct", "apiVersion": "v1.0.0",
        "outputPorts": [{"name": "port_0", "contractId": "contract-0"}]
    });
    (contracts, product)
}
