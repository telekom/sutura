use std::error::Error as _;

use super::*;
use crate::{ElementPath, Skip};

/// A count of orders on [`ORDERS`] that declares one dimension, `dimension`.
fn counting(name: &str, dimension: &str) -> MetricAspect {
    counting_over(ORDERS, "order_id", name, dimension)
}

/// A count of `column` on `model` that declares one dimension, `dimension`, over the same column.
fn counting_over(model: &str, column: &str, name: &str, dimension: &str) -> MetricAspect {
    MetricAspect::with_sutura(
        name.to_owned(),
        String::from("ANSI_SQL"),
        format!("COUNT({column})"),
        SuturaContent::full(
            String::from(model),
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(
                Aggregate::Count,
                ColumnName::parse(column).expect("a test column is a column"),
            ))),
            String::from("order_date"),
            vec![Grain::Month],
            String::new(),
            Vec::new(),
            vec![SuturaDimension::new(
                DimensionName::parse(dimension).expect("a test dimension name is a name"),
                ColumnName::parse(column).expect("a test column is a column"),
                None,
                None,
                Description::default(),
            )],
            None,
        ),
    )
}

/// The corpus's models and relationship with the `revenue` metric and then `more`.
fn serving(more: Vec<MetricAspect>) -> Snapshot {
    let base = corpus();
    let metrics = std::iter::once(revenue_metric()).chain(more).collect();
    Snapshot::new(base.datasets().to_vec(), base.relationships().to_vec(), metrics)
}

fn loaded_metric_names(pinned: &sutura_domain::pinned::PinnedDefinitions) -> Vec<&str> {
    pinned.definitions().metrics().keys().map(MetricName::as_str).collect()
}

/// A dimension named `period` is refused by `Definitions::assemble`, not by `Metric::new`, so the
/// metric converts and the whole set is refused. Non-strict mode leaves that one metric out.
#[test]
fn a_dimension_named_for_the_time_bucket_skips_its_metric_and_strict_refuses_it() {
    let catalog = over(serving(vec![counting("orders_by_period", "period")]));
    let pinned = catalog.load().expect("a skipped metric does not refuse the load");
    assert_eq!(loaded_metric_names(&pinned), ["revenue"]);
    assert_eq!(pinned.definitions().models().len(), 2, "no model is lost with the metric");
    let report = catalog.last_report().expect("the skipped metric is reported");
    assert_eq!(report.len(), 1);
    let skip = &report.skips()[0];
    assert_eq!(skip.reason().code(), "inconsistent_metric");
    assert_eq!(skip.label(), "orders_by_period");
    assert_eq!(skip.element().map(ElementPath::as_str), Some("period"));

    let refused = over(serving(vec![counting("orders_by_period", "period")]))
        .with_strict(true)
        .load()
        .expect_err("strict mode refuses the load rather than skip the metric");
    assert!(
        matches!(
            refused,
            DataHubError::Inconsistent {
                cause: InconsistentDefinitions::DimensionShadowsTimeBucket { ref metric, ref dimension },
            } if metric.as_str() == "orders_by_period" && dimension.as_str() == "period"
        ),
        "{refused:?}"
    );
}

#[test]
fn a_dimension_named_for_its_own_metric_skips_that_metric() {
    let catalog = over(serving(vec![counting("orders_by_status", "orders_by_status")]));
    let pinned = catalog.load().expect("a skipped metric does not refuse the load");
    assert_eq!(loaded_metric_names(&pinned), ["revenue"]);
    let report = catalog.last_report().expect("the skipped metric is reported");
    assert_eq!(report.counts().get("inconsistent_metric"), Some(&1));
    assert_eq!(report.skips()[0].element().map(ElementPath::as_str), Some("orders_by_status"));
}

#[test]
fn a_dimension_named_for_a_table_the_metric_reads_skips_that_metric() {
    let catalog = over(serving(vec![counting("orders_by_table", "fct_order")]));
    let pinned = catalog.load().expect("a skipped metric does not refuse the load");
    assert_eq!(loaded_metric_names(&pinned), ["revenue"]);
    let report = catalog.last_report().expect("the skipped metric is reported");
    assert_eq!(report.counts().get("inconsistent_metric"), Some(&1));
    assert_eq!(report.skips()[0].element().map(ElementPath::as_str), Some("fct_order"));
}

/// Neither twin is kept: which of two names that differ only in case came first is not a reason to
/// serve one.
#[test]
fn metrics_whose_names_fold_together_are_all_skipped() {
    let catalog = over(serving(vec![counting("Revenue", "status"), counting("volume", "status")]));
    let pinned = catalog.load().expect("skipped metrics do not refuse the load");
    assert_eq!(loaded_metric_names(&pinned), ["volume"]);
    let report = catalog.last_report().expect("the skipped metrics are reported");
    assert_eq!(report.counts().get("inconsistent_metric"), Some(&2));
    let mut labels: Vec<&str> = report.skips().iter().map(Skip::label).collect();
    labels.sort_unstable();
    assert_eq!(labels, ["Revenue", "revenue"]);
}

#[test]
fn two_metrics_declared_under_one_name_are_both_skipped() {
    let catalog = over(serving(vec![counting("revenue", "status"), counting("volume", "status")]));
    let pinned = catalog.load().expect("skipped metrics do not refuse the load");
    assert_eq!(loaded_metric_names(&pinned), ["volume"]);
    let report = catalog.last_report().expect("the skipped metrics are reported");
    assert_eq!(report.counts().get("inconsistent_metric"), Some(&2));
}

/// Each metric here has its own name and one dimension named `period`, so each costs one refusal.
/// 32 assemblies are the most one load takes, so 31 such refusals settle and a 32nd is refused.
#[test]
fn a_load_that_needs_more_assemblies_than_the_bound_is_refused_and_one_inside_it_loads() {
    let colliding = |count: usize| {
        (0..count)
            .map(|index| counting(&format!("orders_{index:02}"), "period"))
            .collect::<Vec<_>>()
    };

    let catalog = over(serving(colliding(31)));
    let pinned = catalog
        .load()
        .expect("31 skipped metrics need 32 assemblies, which a load may take");
    assert_eq!(loaded_metric_names(&pinned), ["revenue"]);
    let report = catalog.last_report().expect("the skipped metrics are reported");
    assert_eq!(report.counts().get("inconsistent_metric"), Some(&31));

    let refused = over(serving(colliding(32)))
        .load()
        .expect_err("a 32nd skipped metric needs a 33rd assembly, which a load may not take");
    assert!(refused.to_string().contains("32 assemblies"), "{refused}");
    assert!(
        refused.source().is_some_and(|cause| cause.to_string().contains("period")),
        "the refusal keeps the cause the last assembly named: {refused:?}"
    );
}

/// A metric whose name an earlier refusal excluded is still reported under the model it was dropped
/// with, when that model was dropped before assembly.
#[test]
fn a_metric_on_a_dropped_model_keeps_its_own_reason_beside_an_excluded_namesake() {
    let base = serving(vec![
        counting("bad", "period"),
        counting_over("bigquery__orders_db__public__customers", "customer_id", "bad", "segment"),
    ]);
    let mut datasets = base.datasets().to_vec();
    datasets.push(dataset("orders-db.public.customers", &["customer_id", "segment"], "first"));
    datasets.push(dataset("orders_db.public.customers", &["customer_id", "segment"], "second"));
    let snapshot = Snapshot::new(datasets, base.relationships().to_vec(), base.metrics().to_vec());
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("skipped metrics do not refuse the load");
    assert_eq!(loaded_metric_names(&pinned), ["revenue"]);
    let counts = catalog.last_report().expect("the skipped metrics are reported").counts();
    assert_eq!(counts.get("inconsistent_metric"), Some(&1), "{counts:?}");
    assert_eq!(counts.get("metric_dropped_model"), Some(&1), "{counts:?}");
}
