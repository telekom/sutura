//! A metric document's dimension may declare the label its answer column carries, so a dimension
//! named like the time bucket loads when it does. A `DataHub` metric has a label only through `answer_label_property`.

use super::*;
use crate::ElementPath;

fn carrying_dimension(dimension: &str) -> Snapshot {
    corpus_carrying(&format!(
        r#"{{"model":"bigquery__fct_order","measure":{{"simple":{{"aggregate":"sum","column":"amount_cents"}}}},"time_column":"order_date","grains":["month"],"dimensions":[{dimension}]}}"#
    ))
}

#[test]
fn a_dimension_named_period_loads_under_its_label_and_without_one_skips_its_metric() {
    let pinned = over(carrying_dimension(
        r#"{"name":"period","column":"status","answer_label":"period_value"}"#,
    ))
    .load()
    .expect("a labelled dimension loads");
    let revenue = pinned
        .definitions()
        .metrics()
        .get(&MetricName::parse("revenue").expect("a test metric name is a name"))
        .expect("the metric loads");
    let dimension = revenue
        .dimension(&DimensionName::parse("period").expect("a test dimension name is a name"))
        .expect("the dimension loads under its name");
    assert_eq!(dimension.answer_label(), "period_value");

    let catalog = over(carrying_dimension(r#"{"name":"period","column":"status"}"#));
    let pinned = catalog.load().expect("a skipped metric does not refuse the load");
    assert!(pinned.definitions().metrics().is_empty());
    let report = catalog.last_report().expect("the skipped metric is reported");
    let skip = &report.skips()[0];
    assert_eq!(skip.reason().code(), "inconsistent_metric");
    assert_eq!(skip.element().map(ElementPath::as_str), Some("period"));
}

#[test]
fn an_unusable_dimension_label_skips_its_metric_and_strict_refuses_the_property() {
    let usable = over(carrying_dimension(
        r#"{"name":"region","column":"status","answer_label":"area"}"#,
    ))
    .load()
    .expect("a usable label loads");
    assert_eq!(usable.definitions().metrics().len(), 1);

    let dimension = r#"{"name":"region","column":"status","answer_label":"two words"}"#;
    let catalog = over(carrying_dimension(dimension));
    let pinned = catalog.load().expect("a skipped metric does not refuse the load");
    assert!(pinned.definitions().metrics().is_empty());
    let report = catalog.last_report().expect("the skipped metric is reported");
    assert_eq!(report.skips()[0].reason().code(), "invalid_metric");

    let refused = over(carrying_dimension(dimension))
        .with_strict(true)
        .load()
        .expect_err("strict mode refuses the property");
    assert!(
        matches!(refused, DataHubError::Sutura { ref metric, .. } if metric == "revenue"),
        "{refused:?}"
    );
}
