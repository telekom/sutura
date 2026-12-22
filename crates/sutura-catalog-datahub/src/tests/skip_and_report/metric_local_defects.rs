//! A metric whose own declaration the consistency check refuses is skipped, and the rest loads.
//! `strict` refuses the load naming the cause.

use sutura_domain::catalog::MAX_VALUES_PER_DIMENSION;

use super::*;
use crate::ElementPath;

type Cause = InconsistentDefinitions;

const DEFECTIVE: &str = "defective";

/// What the defective metric declares. [`Declared::sound`] is a metric that holds together.
struct Declared {
    model: &'static str,
    measure: Measure,
    time_column: &'static str,
    grains: Vec<Grain>,
    filters: Vec<RequiredFilter>,
    dimensions: Vec<SuturaDimension>,
    anchor: Option<SuturaAnchor>,
}

fn column(name: &str) -> ColumnName {
    ColumnName::parse(name).expect("a test column is a column")
}

fn relationship(name: &str) -> RelationshipName {
    RelationshipName::parse(name).expect("a test relationship is a name")
}

fn summing(name: &str) -> Term {
    Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column(name)))
}

/// The dimension `name` over `on`, reached through `via` when it names relationships.
fn dimension(name: &str, on: &str, via: &[&str], values: Option<BTreeSet<DimensionValue>>) -> SuturaDimension {
    let chain = (!via.is_empty())
        .then(|| ViaChain::of(via.iter().map(|hop| relationship(hop)).collect()).expect("a test chain has hops"));
    SuturaDimension::new(
        DimensionName::parse(name).expect("a test dimension name is a name"),
        column(on),
        chain,
        values,
        Description::default(),
    )
}

/// A metric on [`CUSTOMERS`], which declares `customer_id` and `segment`.
fn on_customers_model(dimensions: Vec<SuturaDimension>) -> Declared {
    Declared {
        model: CUSTOMERS,
        measure: Measure::Simple(summing("customer_id")),
        time_column: "customer_id",
        dimensions,
        ..Declared::sound()
    }
}

/// A sum over `customer_id` on [`CUSTOMERS`], the second model of a cross-model ratio.
fn customer_term(aggregate: Aggregate) -> Term {
    Term::Aggregate(AggregatedColumn::on_model(
        aggregate,
        column("customer_id"),
        ModelName::parse(CUSTOMERS).expect("a test model is a model"),
    ))
}

fn ratio_over(denominator: Term) -> Measure {
    Measure::Ratio {
        numerator: summing("amount_cents"),
        denominator,
        zero_denominator: ZeroDenominator::Null,
    }
}

impl Declared {
    fn sound() -> Self {
        Self {
            model: ORDERS,
            measure: Measure::Simple(summing("amount_cents")),
            time_column: "order_date",
            grains: vec![Grain::Month],
            filters: Vec::new(),
            dimensions: Vec::new(),
            anchor: None,
        }
    }

    fn aspect(self) -> MetricAspect {
        MetricAspect::with_sutura(
            String::from(DEFECTIVE),
            String::from("ANSI_SQL"),
            String::from("SUM(amount_cents)"),
            SuturaContent::full(
                String::from(self.model),
                self.measure,
                String::from(self.time_column),
                self.grains,
                String::new(),
                self.filters,
                self.dimensions,
                self.anchor,
            ),
        )
    }
}

/// The corpus, a one-to-many relationship from customers back to orders, and `revenue` beside
/// `defective`.
fn serving(defective: Declared) -> Snapshot {
    let base = corpus();
    let mut relationships = base.relationships().to_vec();
    relationships.push(RelationshipAspect::new(
        String::from("customer_to_orders"),
        String::from(CUSTOMERS),
        String::from("customer_id"),
        String::from(ORDERS),
        String::from("customer_id"),
        Some(Cardinality::OneN),
    ));
    let metrics = vec![revenue_metric(), defective.aspect()];
    Snapshot::new(base.datasets().to_vec(), relationships, metrics)
}

fn is_defective(metric: &MetricName) -> bool {
    metric.as_str() == DEFECTIVE
}

/// By default the defective metric is skipped at `element` and `revenue` loads. Under `strict` the
/// load is refused and `names_cause` accepts the cause it names.
fn settles(defective: impl Fn() -> Declared, element: &str, names_cause: impl Fn(&Cause) -> bool) {
    let catalog = over(serving(defective()));
    let pinned = catalog.load().expect("a skipped metric does not refuse the load");
    let served: Vec<&str> = pinned.definitions().metrics().keys().map(MetricName::as_str).collect();
    assert_eq!(served, ["revenue"], "the defective metric is never served");
    assert_eq!(pinned.definitions().models().len(), 2, "no model is lost with the metric");
    let report = catalog.last_report().expect("the skipped metric is reported");
    assert_eq!(report.len(), 1);
    let skip = &report.skips()[0];
    assert_eq!(skip.reason().code(), "inconsistent_metric");
    assert_eq!(skip.label(), DEFECTIVE);
    assert_eq!(skip.element().map(ElementPath::as_str), Some(element));

    let refused = over(serving(defective()))
        .with_strict(true)
        .load()
        .expect_err("strict mode refuses the load rather than skip the metric");
    assert!(
        matches!(&refused, DataHubError::Inconsistent { cause } if names_cause(cause)),
        "{refused:?}"
    );
}

#[test]
fn a_measure_column_its_model_lacks_skips_the_metric() {
    settles(
        || Declared {
            measure: Measure::Simple(summing("no_such_column")),
            ..Declared::sound()
        },
        "no_such_column",
        |cause| matches!(cause, Cause::UnknownMeasureColumn { metric, column, .. } if is_defective(metric) && column.as_str() == "no_such_column"),
    );
}

#[test]
fn a_required_filter_column_its_model_lacks_skips_the_metric() {
    settles(
        || Declared {
            filters: vec![RequiredFilter::Equals {
                column: column("no_such_column"),
                value: DimensionValue::parse("active").expect("a test value is a value"),
            }],
            ..Declared::sound()
        },
        "no_such_column",
        |cause| matches!(cause, Cause::UnknownRequiredFilterColumn { metric, column, .. } if is_defective(metric) && column.as_str() == "no_such_column"),
    );
}

#[test]
fn a_time_column_its_model_lacks_skips_the_metric() {
    settles(
        || Declared {
            time_column: "no_such_column",
            ..Declared::sound()
        },
        "no_such_column",
        |cause| matches!(cause, Cause::UnknownTimeColumn { metric, column, .. } if is_defective(metric) && column.as_str() == "no_such_column"),
    );
}

#[test]
fn a_metric_with_no_grain_is_skipped() {
    settles(
        || Declared {
            grains: Vec::new(),
            ..Declared::sound()
        },
        "metric",
        |cause| matches!(cause, Cause::NoGrains { metric } if is_defective(metric)),
    );
}

#[test]
fn a_dimension_column_its_model_lacks_skips_the_metric() {
    settles(
        || Declared {
            dimensions: vec![dimension("by_nothing", "no_such_column", &[], None)],
            ..Declared::sound()
        },
        "by_nothing",
        |cause| matches!(cause, Cause::UnknownDimensionColumn { metric, dimension, .. } if is_defective(metric) && dimension.as_str() == "by_nothing"),
    );
}

#[test]
fn a_dimension_reached_through_an_undeclared_relationship_skips_the_metric() {
    settles(
        || on_customers_model(vec![dimension("by_segment", "segment", &["no_such_relationship"], None)]),
        "by_segment",
        |cause| matches!(cause, Cause::UnknownRelationship { metric, dimension, .. } if is_defective(metric) && dimension.as_str() == "by_segment"),
    );
}

/// The relationship is declared, but many-to-many cannot be carried, so the reader drops it and the
/// dimension names a relationship the catalog no longer has.
#[test]
fn a_dimension_reached_through_a_relationship_the_reader_dropped_skips_the_metric() {
    let dropped = || {
        let base = serving(Declared::sound());
        let mut relationships = base.relationships().to_vec();
        relationships.push(RelationshipAspect::new(
            String::from("customer_to_orders_many"),
            String::from(CUSTOMERS),
            String::from("customer_id"),
            String::from(ORDERS),
            String::from("customer_id"),
            Some(Cardinality::NN),
        ));
        let defective = on_customers_model(vec![dimension("by_status", "status", &["customer_to_orders_many"], None)]);
        Snapshot::new(
            base.datasets().to_vec(),
            relationships,
            vec![revenue_metric(), defective.aspect()],
        )
    };
    let catalog = over(dropped());
    let pinned = catalog
        .load()
        .expect("a dropped relationship and its metric do not refuse the load");
    let served: Vec<&str> = pinned.definitions().metrics().keys().map(MetricName::as_str).collect();
    assert_eq!(served, ["revenue"], "the defective metric is never served");
    let report = catalog.last_report().expect("the skips are reported");
    let counts = report.counts();
    assert_eq!(counts.get("invalid_relationship"), Some(&1), "{counts:?}");
    assert_eq!(counts.get("inconsistent_metric"), Some(&1), "{counts:?}");
    let skip = report
        .skips()
        .iter()
        .find(|skip| skip.label() == DEFECTIVE)
        .expect("the metric is reported");
    assert_eq!(skip.element().map(ElementPath::as_str), Some("by_status"));

    let refused = over(dropped())
        .with_strict(true)
        .load()
        .expect_err("strict mode refuses the load on the relationship it cannot carry");
    assert!(
        matches!(refused, DataHubError::CardinalityUnrepresentable { .. }),
        "{refused:?}"
    );
}

#[test]
fn a_dimension_reached_through_a_relationship_from_another_model_skips_the_metric() {
    settles(
        || on_customers_model(vec![dimension("by_segment", "segment", &["orders_to_customer"], None)]),
        "by_segment",
        |cause| matches!(cause, Cause::RelationshipNotFromMetricModel { metric, dimension, .. } if is_defective(metric) && dimension.as_str() == "by_segment"),
    );
}

#[test]
fn a_dimension_joined_along_a_one_to_many_relationship_skips_the_metric() {
    settles(
        || on_customers_model(vec![dimension("by_status", "status", &["customer_to_orders"], None)]),
        "by_status",
        |cause| matches!(cause, Cause::JoinWouldDuplicateRows { metric, dimension, .. } if is_defective(metric) && dimension.as_str() == "by_status"),
    );
}

#[test]
fn a_relationship_chain_that_does_not_join_up_skips_the_metric() {
    settles(
        || Declared {
            dimensions: vec![dimension(
                "by_segment",
                "segment",
                &["orders_to_customer", "orders_to_customer"],
                None,
            )],
            ..Declared::sound()
        },
        "by_segment",
        |cause| matches!(cause, Cause::ChainDoesNotJoinUp { metric, dimension, .. } if is_defective(metric) && dimension.as_str() == "by_segment"),
    );
}

#[test]
fn a_dimension_with_an_empty_allowlist_skips_the_metric() {
    settles(
        || Declared {
            dimensions: vec![dimension("by_status", "status", &[], Some(BTreeSet::new()))],
            ..Declared::sound()
        },
        "by_status",
        |cause| matches!(cause, Cause::EmptyAllowlist { metric, dimension } if is_defective(metric) && dimension.as_str() == "by_status"),
    );
}

#[test]
fn a_dimension_with_more_values_than_the_bound_skips_the_metric() {
    let values = || {
        (0..=MAX_VALUES_PER_DIMENSION)
            .map(|index| DimensionValue::parse(format!("value_{index:02}")).expect("a test value is a value"))
            .collect()
    };
    settles(
        || Declared {
            dimensions: vec![dimension("by_status", "status", &[], Some(values()))],
            ..Declared::sound()
        },
        "by_status",
        |cause| matches!(cause, Cause::TooManyValues { metric, dimension, .. } if is_defective(metric) && dimension.as_str() == "by_status"),
    );
}

#[test]
fn an_anchor_on_a_cross_model_ratio_skips_the_metric() {
    settles(
        || Declared {
            measure: ratio_over(customer_term(Aggregate::Sum)),
            anchor: Some(SuturaAnchor::new(
                TimeRange::new(
                    Date::parse("2026-06-01").expect("a test date is a date"),
                    Date::parse("2026-07-01").expect("a test date is a date"),
                )
                .expect("a one-month range is a range"),
                AnchorValue::parse("412345").expect("a test anchor value is a value"),
            )),
            ..Declared::sound()
        },
        "metric",
        |cause| matches!(cause, Cause::AnchorOnCrossModelRatio { metric } if is_defective(metric)),
    );
}

#[test]
fn a_cross_model_ratio_term_with_no_value_over_no_rows_skips_the_metric() {
    settles(
        || Declared {
            measure: ratio_over(customer_term(Aggregate::Avg)),
            ..Declared::sound()
        },
        "metric",
        |cause| matches!(cause, Cause::CrossModelTermHasNoEmptyValue { metric, .. } if is_defective(metric)),
    );
}

#[test]
fn a_cross_model_ratio_term_that_cannot_be_re_aggregated_skips_the_metric() {
    settles(
        || Declared {
            measure: ratio_over(customer_term(Aggregate::CountDistinct)),
            ..Declared::sound()
        },
        "metric",
        |cause| matches!(cause, Cause::CrossModelTermDoesNotReaggregate { metric, .. } if is_defective(metric)),
    );
}
