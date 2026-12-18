//! Two metrics whose names differ only in case are one result label: the consistency check refuses
//! the group, and the load drops every twin rather than serving any under a name another also has.

use super::*;

fn metric(name: &str) -> Value {
    json!({"name": name, "definition": {
        "model": "model_0",
        "measure": {"simple": {"aggregate": "sum", "column": "amount"}},
        "time_column": "day",
        "grains": ["month"]
    }})
}

/// Loads one contract declaring a metric under each of `names`, over a `model_0` they all read.
/// The metric names a load served, and how many metrics it dropped as inconsistent.
pub(super) type Outcome = (Vec<String>, Option<usize>);

pub(super) fn load_metrics(names: &[&str]) -> Outcome {
    let metrics: Vec<Value> = names.iter().map(|name| metric(name)).collect();
    let contract = json!({
        "id": "contract-0",
        "kind": "DataContract",
        "apiVersion": "v3.1.0",
        "servers": [{"type": "postgres", "host": "db.example", "database": "ledger", "schema": "public"}],
        "schema": [{"name": "model_0", "properties": [
            {"name": "amount", "physicalType": "integer"},
            {"name": "day", "physicalType": "date"}
        ]}],
        "customProperties": [{"property": "sutura_metrics", "value": metrics}]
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
    let catalog = catalog(&server, vec![binding]).with_assemblies(4);
    let bundle = catalog.load().expect("a folded group is dropped, not refused");
    let status = catalog.load_status();
    drop(server.finish());
    let kept = bundle
        .definitions()
        .metrics()
        .keys()
        .map(|name| name.as_str().to_owned())
        .collect();
    (kept, status.counts().get("inconsistent_metric").copied())
}

#[test]
fn metrics_that_differ_only_in_case_are_both_dropped_and_the_rest_load() {
    let (kept, dropped) = load_metrics(&["revenue", "Revenue", "orders_total"]);
    assert_eq!(kept, ["orders_total"]);
    assert_eq!(dropped, Some(2));
}
