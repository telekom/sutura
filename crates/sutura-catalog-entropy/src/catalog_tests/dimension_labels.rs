//! A contract metric's dimension may declare the label its answer column carries, in the document
//! every catalog that reads a metric document shares. A dimension a rule refuses drops its metric
//! and the other metrics of the contract load.

use super::*;

/// A metric over `model_0` grouped by one dimension, `answer_label` as written, or none.
fn grouped(name: &str, dimension: &str, answer_label: Option<Value>) -> Value {
    let mut by = json!({"name": dimension, "column": "amount"});
    if let Some(label) = answer_label {
        by["answer_label"] = label;
    }
    json!({"name": name, "definition": {
        "model": "model_0",
        "measure": {"simple": {"aggregate": "sum", "column": "amount"}},
        "time_column": "day",
        "grains": ["month"],
        "dimensions": [by]
    }})
}

/// A metric's name with the answer labels of its dimensions.
type Labelled = (String, Vec<String>);

/// What a load served: each metric's name with the answer labels of its dimensions, and the skips by reason.
struct Served {
    metrics: Vec<Labelled>,
    skipped: BTreeMap<&'static str, usize>,
}

impl Served {
    fn count(&self, reason: &str) -> usize {
        self.skipped.get(reason).copied().unwrap_or_default()
    }

    fn names(&self) -> Vec<&str> {
        self.metrics.iter().map(|(name, _labels)| name.as_str()).collect()
    }
}

fn serve(metrics: &[Value]) -> Served {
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
    let bundle = catalog.load().expect("a dropped metric does not refuse the load");
    let status = catalog.load_status();
    drop(server.finish());
    Served {
        metrics: bundle
            .definitions()
            .metrics()
            .values()
            .map(|metric| {
                let labels = metric
                    .dimensions()
                    .values()
                    .map(|dimension| dimension.answer_label().to_owned());
                (metric.name().as_str().to_owned(), labels.collect())
            })
            .collect(),
        skipped: status.counts().clone(),
    }
}

#[test]
fn a_dimension_named_period_loads_under_its_label_and_without_one_drops_its_metric() {
    let labelled = serve(&[
        grouped("revenue", "period", Some(json!("period_value"))),
        grouped("orders", "region", None),
    ]);
    assert_eq!(
        labelled.metrics,
        [
            (String::from("orders"), vec![String::from("region")]),
            (String::from("revenue"), vec![String::from("period_value")]),
        ]
    );
    assert_eq!(labelled.count("inconsistent_metric"), 0);

    let plain = serve(&[grouped("revenue", "period", None), grouped("orders", "region", None)]);
    assert_eq!(plain.names(), ["orders"]);
    assert_eq!(plain.count("inconsistent_metric"), 1);
}

#[test]
fn an_unusable_dimension_label_drops_its_metric_and_the_others_load() {
    let served = serve(&[
        grouped("kept", "region", Some(json!("area"))),
        grouped("a", "region", Some(json!("period"))),
        grouped("b", "region", Some(json!("1st"))),
        grouped("c", "region", Some(json!("two words"))),
        grouped("d", "region", Some(json!(7))),
    ]);
    assert_eq!(served.metrics, [(String::from("kept"), vec![String::from("area")])]);
    assert_eq!(served.count("invalid_metric"), 4);
}

#[test]
fn one_dimension_name_under_two_labels_drops_both_metrics_and_one_label_keeps_them() {
    let disagreeing = serve(&[
        grouped("a", "region", Some(json!("area"))),
        grouped("b", "region", Some(json!("zone"))),
        grouped("kept", "segment", None),
    ]);
    assert_eq!(disagreeing.names(), ["kept"]);
    assert_eq!(disagreeing.count("inconsistent_metric"), 2);

    let agreeing = serve(&[
        grouped("a", "region", Some(json!("area"))),
        grouped("b", "region", Some(json!("area"))),
    ]);
    assert_eq!(agreeing.names(), ["a", "b"]);
    assert_eq!(agreeing.count("inconsistent_metric"), 0);
}

#[test]
fn a_label_equal_to_the_name_is_the_name_and_agrees_with_a_dimension_that_has_none() {
    let served = serve(&[grouped("a", "region", Some(json!("region"))), grouped("b", "region", None)]);
    assert_eq!(
        served.metrics,
        [
            (String::from("a"), vec![String::from("region")]),
            (String::from("b"), vec![String::from("region")]),
        ]
    );
    assert_eq!(served.count("inconsistent_metric"), 0);
}
