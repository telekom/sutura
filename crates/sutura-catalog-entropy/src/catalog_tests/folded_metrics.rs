//! Two metrics whose names differ only in case are one result label: the consistency check refuses
//! the pair, and the load drops both rather than serving either under a name its twin also has.

use super::*;

fn metric(name: &str) -> Value {
    json!({"name": name, "definition": {
        "model": "model_0",
        "measure": {"simple": {"aggregate": "sum", "column": "amount"}},
        "time_column": "day",
        "grains": ["month"]
    }})
}

#[test]
fn metrics_that_differ_only_in_case_are_both_dropped_and_the_rest_load() {
    let contract = json!({
        "id": "contract-0",
        "kind": "DataContract",
        "apiVersion": "v3.1.0",
        "servers": [{"type": "postgres", "host": "db.example", "database": "ledger", "schema": "public"}],
        "schema": [{"name": "model_0", "properties": [
            {"name": "amount", "physicalType": "integer"},
            {"name": "day", "physicalType": "date"}
        ]}],
        "customProperties": [{
            "property": "sutura_metrics",
            "value": [metric("revenue"), metric("Revenue"), metric("orders_total")]
        }]
    });
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "product-1"}])),
        Scripted::ok(&json!([contract])),
        Scripted::ok(&json!({
            "id": "product-1", "kind": "DataProduct", "apiVersion": "v1.0.0",
            "outputPorts": [{"name": "port_0", "contractId": "contract-0"}]
        })),
    ]);
    let binding = Binding::new(
        Backend::Postgres,
        String::from("postgres"),
        BTreeMap::from([(String::from("host"), String::from("db.example"))]),
        SourceName::parse("warehouse").expect("valid source name"),
    )
    .expect("binding has a field beyond type");
    let catalog = catalog(&server, vec![binding]).with_assemblies(3);
    let bundle = catalog.load().expect("a folded pair is dropped, not refused");
    let status = catalog.load_status();
    drop(server.finish());
    let names: Vec<&str> = bundle
        .definitions()
        .metrics()
        .keys()
        .map(sutura_domain::model::MetricName::as_str)
        .collect();
    assert_eq!(names, ["orders_total"]);
    assert_eq!(status.counts().get("inconsistent_metric"), Some(&2), "{status:?}");
}
