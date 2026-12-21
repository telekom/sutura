//! A names listing cuts its metrics page by the exact bytes the models page was charged.

use std::collections::BTreeSet;

use sutura_domain::catalog::{Audience, Description, Metric, Model};
use sutura_domain::measure::{AggregatedColumn, Measure, Term};
use sutura_domain::model::{Aggregate, ColumnName, Grain, MetricName, ModelName, SourceName, TableName};

use super::names_index_page;

fn models(table_len: usize) -> Vec<Model> {
    (0..8)
        .map(|index| {
            Model::new(
                ModelName::parse(format!("m{index}")).expect("a test model is a model"),
                SourceName::parse("local").expect("a test source is a source"),
                TableName::parse(format!("t{}", "a".repeat(table_len - 1))).expect("a test table is a table"),
                BTreeSet::<ColumnName>::new(),
                Description::default(),
            )
        })
        .collect()
}

fn metrics() -> Vec<Metric> {
    let amount = ColumnName::parse("amount").expect("a test column is a column");
    (0..600)
        .map(|index| {
            Metric::new(
                MetricName::parse(format!("m{index:062}")).expect("a test metric is a metric"),
                ModelName::parse(format!("o{}", "r".repeat(62))).expect("a test model is a model"),
                Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, amount.clone()))),
                Vec::new(),
                amount.clone(),
                BTreeSet::from([Grain::Day]),
                Vec::new(),
                None,
                Description::default(),
                Audience::Open,
            )
            .expect("no dimensions to duplicate")
        })
        .collect()
}

/// 8 models whose table names are `table_len` long, then 600 metrics: the models all fit, so the
/// metrics page is cut by the bytes the models page was charged.
fn metrics_on_the_page(table_len: usize) -> usize {
    let (models, metrics) = (models(table_len), metrics());
    let (model_page, metric_page, _) = names_index_page(models.iter(), metrics.iter(), None, None).expect("a first page");
    assert_eq!(model_page.len(), models.len());
    metric_page.len()
}

/// A table name of 8 characters is the last that leaves room for 448 metrics and 9 the first that
/// leaves 447: the two sit either side of the budget's own edge, so a model charged a couple of
/// bytes more or less moves one of them.
#[test]
fn the_metrics_page_is_cut_by_the_exact_bytes_the_models_page_was_charged() {
    assert_eq!(metrics_on_the_page(8), 448);
    assert_eq!(metrics_on_the_page(9), 447);
}
