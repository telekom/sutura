use super::*;
use crate::ElementPath;

fn period_metric() -> MetricAspect {
    MetricAspect::with_sutura(
        String::from("period"),
        String::from("ANSI_SQL"),
        String::from("SUM(amount_cents)"),
        SuturaContent::new(
            String::from(ORDERS),
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(
                Aggregate::Sum,
                ColumnName::parse("amount_cents").expect("a test column is a column"),
            ))),
            String::from("order_date"),
            vec![Grain::Month],
        ),
    )
}

#[test]
fn a_metric_named_for_the_time_bucket_is_skipped_at_its_name() {
    let base = corpus();
    let snapshot = Snapshot::new(base.datasets().to_vec(), base.relationships().to_vec(), vec![period_metric()]);
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("a skipped metric does not refuse the load");
    assert!(pinned.definitions().metrics().is_empty(), "the shadowing metric is dropped");
    let report = catalog.last_report().expect("the dropped metric is reported");
    let skip = &report.skips()[0];
    assert_eq!(skip.reason().code(), "invalid_metric");
    assert_eq!(skip.element().map(ElementPath::as_str), Some("metric"));
}
