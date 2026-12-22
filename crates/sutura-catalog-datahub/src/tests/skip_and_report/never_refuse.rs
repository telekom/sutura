//! A record the consistency check refuses is left out and counted, and the rest of the catalog
//! loads. `strict` refuses the load naming the cause.

use sutura_domain::catalog::DefinitionsByteBound;

use super::*;
use crate::{ElementPath, LoadReport};

type Cause = InconsistentDefinitions;

const GHOST: &str = "bigquery__ghost";

fn column(name: &str) -> ColumnName {
    ColumnName::parse(name).expect("a test column is a column")
}

fn term_on(aggregate: Aggregate, model: &str) -> Term {
    Term::Aggregate(AggregatedColumn::on_model(
        aggregate,
        column("customer_id"),
        ModelName::parse(model).expect("a test model is a model"),
    ))
}

fn measuring(name: &str, model: &str, measure: Measure) -> MetricAspect {
    MetricAspect::with_sutura(
        name.to_owned(),
        String::from("ANSI_SQL"),
        String::from("COUNT(customer_id)"),
        SuturaContent::new(model.to_owned(), measure, String::from("order_date"), vec![Grain::Month]),
    )
}

fn counting_on(name: &str, model: &str) -> MetricAspect {
    measuring(
        name,
        model,
        Measure::Simple(Term::Aggregate(AggregatedColumn::new(
            Aggregate::Count,
            column("customer_id"),
        ))),
    )
}

/// `name` over `ORDERS`, grouped by a dimension reached through `relationship`.
fn grouped_through(name: &str, relationship: &str) -> MetricAspect {
    MetricAspect::with_sutura(
        name.to_owned(),
        String::from("ANSI_SQL"),
        String::from("COUNT(order_id)"),
        SuturaContent::full(
            String::from(ORDERS),
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Count, column("order_id")))),
            String::from("order_date"),
            vec![Grain::Month],
            String::new(),
            Vec::new(),
            vec![SuturaDimension::new(
                DimensionName::parse("by_segment").expect("a test dimension name is a name"),
                column("segment"),
                Some(
                    ViaChain::of(vec![
                        RelationshipName::parse(relationship).expect("a test relationship is a name"),
                    ])
                    .expect("a one-hop chain has hops"),
                ),
                None,
                Description::default(),
            )],
            None,
        ),
    )
}

fn joining(name: &str, from: &str, from_column: &str, to: &str, to_column: &str) -> RelationshipAspect {
    RelationshipAspect::new(
        name.to_owned(),
        from.to_owned(),
        from_column.to_owned(),
        to.to_owned(),
        to_column.to_owned(),
        Some(Cardinality::NOne),
    )
}

/// The corpus (two models, `orders_to_customer`, `revenue`) with more records beside it.
fn with(more_datasets: Vec<DatasetAspect>, relationships: Vec<RelationshipAspect>, metrics: Vec<MetricAspect>) -> Snapshot {
    let base = corpus();
    Snapshot::new(
        base.datasets().iter().cloned().chain(more_datasets).collect(),
        base.relationships().iter().cloned().chain(relationships).collect(),
        base.metrics().iter().cloned().chain(metrics).collect(),
    )
}

fn served(pinned: &sutura_domain::pinned::PinnedDefinitions) -> Vec<&str> {
    pinned.definitions().metrics().keys().map(MetricName::as_str).collect()
}

fn skip_of<'a>(report: &'a LoadReport, label: &str) -> &'a crate::Skip {
    report
        .skips()
        .iter()
        .find(|skip| skip.label() == label)
        .expect("the record is reported")
}

fn strict_cause(snapshot: Snapshot) -> Cause {
    match over(snapshot)
        .with_strict(true)
        .load()
        .expect_err("strict mode refuses the load")
    {
        DataHubError::Inconsistent { cause } => cause,
        other => panic!("strict mode refuses with the consistency check's cause, not {other:?}"),
    }
}

#[test]
fn a_metric_on_a_model_no_dataset_offers_is_skipped_beside_a_collision() {
    let colliding = vec![
        dataset("orders-db.public.customers", &["customer_id"], ""),
        dataset("orders_db.public.customers", &["customer_id"], ""),
    ];
    let ghost = || vec![counting_on("ghost", "does_not_exist")];
    let catalog = over(with(colliding, Vec::new(), ghost()));
    let pinned = catalog.load().expect("a metric on an unknown model does not refuse the load");
    assert_eq!(served(&pinned), ["revenue"]);
    let report = catalog.last_report().expect("the skips are reported");
    assert_eq!(report.counts().get("inconsistent_metric"), Some(&1));
    assert_eq!(report.counts().get("duplicate_model"), Some(&2));
    let skip = skip_of(&report, "ghost");
    assert_eq!(skip.element().map(ElementPath::as_str), Some("does_not_exist"));
    assert!(
        skip.to_string().contains("does_not_exist"),
        "the log line names the model: {skip}"
    );
    assert!(
        matches!(strict_cause(with(Vec::new(), Vec::new(), ghost())), Cause::UnknownModel { ref metric, ref model }
            if metric.as_str() == "ghost" && model.as_str() == "does_not_exist")
    );
}

#[test]
fn a_ratio_term_on_a_model_no_dataset_offers_is_skipped() {
    let ratio = || {
        measuring(
            "per_ghost",
            ORDERS,
            Measure::Ratio {
                numerator: Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount_cents"))),
                denominator: term_on(Aggregate::Sum, GHOST),
                zero_denominator: ZeroDenominator::Null,
            },
        )
    };
    let catalog = over(with(Vec::new(), Vec::new(), vec![ratio()]));
    let pinned = catalog
        .load()
        .expect("a ratio term on an unknown model does not refuse the load");
    assert_eq!(served(&pinned), ["revenue"]);
    let report = catalog.last_report().expect("the skip is reported");
    assert_eq!(report.counts().get("inconsistent_metric"), Some(&1));
    assert_eq!(skip_of(&report, "per_ghost").element().map(ElementPath::as_str), Some(GHOST));
    assert!(
        matches!(strict_cause(with(Vec::new(), Vec::new(), vec![ratio()])), Cause::UnknownTermModel { ref metric, ref model }
            if metric.as_str() == "per_ghost" && model.as_str() == GHOST)
    );
}

#[test]
fn a_ratio_term_on_a_dropped_model_is_skipped() {
    let colliding = || {
        vec![
            dataset("orders-db.public.customers", &["customer_id"], ""),
            dataset("orders_db.public.customers", &["customer_id"], ""),
        ]
    };
    let dropped = "bigquery__orders_db__public__customers";
    let ratio = || {
        measuring(
            "per_dropped",
            ORDERS,
            Measure::Ratio {
                numerator: Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount_cents"))),
                denominator: term_on(Aggregate::Sum, dropped),
                zero_denominator: ZeroDenominator::Null,
            },
        )
    };
    let catalog = over(with(colliding(), Vec::new(), vec![ratio()]));
    let pinned = catalog
        .load()
        .expect("a ratio term on a dropped model does not refuse the load");
    assert_eq!(served(&pinned), ["revenue"]);
    let report = catalog.last_report().expect("the skips are reported");
    assert_eq!(report.counts().get("inconsistent_metric"), Some(&1));
    assert_eq!(
        skip_of(&report, "per_dropped").element().map(ElementPath::as_str),
        Some(dropped)
    );
}

/// The relationship is left out, and so is the metric whose dimension reaches it, on the next round.
fn dangling_relationship(relationship: &RelationshipAspect, element: &str) -> Cause {
    let name = relationship.name().to_owned();
    let snapshot = || {
        with(
            Vec::new(),
            vec![relationship.clone()],
            vec![grouped_through("by_edge", &name)],
        )
    };
    let catalog = over(snapshot());
    let pinned = catalog
        .load()
        .expect("a relationship that does not hold together does not refuse the load");
    assert_eq!(
        served(&pinned),
        ["revenue"],
        "the metric that reaches the relationship is left out with it"
    );
    assert_eq!(
        pinned.definitions().relationships().len(),
        1,
        "only orders_to_customer is kept"
    );
    let report = catalog.last_report().expect("the skips are reported");
    assert_eq!(report.counts().get("invalid_relationship"), Some(&1));
    assert_eq!(report.counts().get("inconsistent_metric"), Some(&1));
    let skip = skip_of(&report, &name);
    assert_eq!(skip.element().map(ElementPath::as_str), Some(element));
    assert!(skip.to_string().contains(element), "the log line names the element: {skip}");
    assert_eq!(
        skip_of(&report, "by_edge").element().map(ElementPath::as_str),
        Some("by_segment")
    );
    strict_cause(snapshot())
}

#[test]
fn a_relationship_to_a_model_no_dataset_offers_is_skipped() {
    let cause = dangling_relationship(
        &joining("orders_to_ghost", ORDERS, "customer_id", GHOST, "customer_id"),
        GHOST,
    );
    assert!(
        matches!(cause, Cause::RelationshipToUnknownModel { ref relationship, ref model }
        if relationship.as_str() == "orders_to_ghost" && model.as_str() == GHOST)
    );
}

#[test]
fn a_relationship_from_a_model_no_dataset_offers_is_skipped() {
    let cause = dangling_relationship(
        &joining("ghost_to_orders", GHOST, "customer_id", ORDERS, "customer_id"),
        GHOST,
    );
    assert!(
        matches!(cause, Cause::RelationshipFromUnknownModel { ref relationship, ref model }
        if relationship.as_str() == "ghost_to_orders" && model.as_str() == GHOST)
    );
}

#[test]
fn a_relationship_on_a_column_its_model_lacks_is_skipped() {
    let cause = dangling_relationship(
        &joining("orders_by_missing", ORDERS, "no_such_column", CUSTOMERS, "customer_id"),
        "no_such_column",
    );
    assert!(
        matches!(cause, Cause::RelationshipUnknownColumn { ref relationship, ref column, .. }
        if relationship.as_str() == "orders_by_missing" && column.as_str() == "no_such_column")
    );
}

#[test]
fn a_relationship_to_a_files_source_model_is_skipped() {
    let files = "my.bucket/orders.parquet";
    let files_model = crate::model_name("s3", files);
    let relationship = joining("orders_to_files", ORDERS, "customer_id", &files_model, "amount");
    let snapshot = || {
        with(
            vec![DatasetAspect::new(
                files.to_owned(),
                String::from("s3"),
                vec![String::from("amount")],
                String::new(),
            )],
            vec![relationship.clone()],
            vec![grouped_through("by_files", "orders_to_files")],
        )
    };
    let sources = BTreeMap::from([(String::from("bigquery"), name()), (String::from("s3"), name())]);
    let catalog = DataHubCatalog::new(name(), version(), sources.clone(), Stub(snapshot()));
    let pinned = catalog
        .load()
        .expect("a relationship to a files-source model does not refuse the load");
    assert_eq!(served(&pinned), ["revenue"]);
    assert_eq!(pinned.definitions().models().len(), 3, "the files-source model is kept");
    let report = catalog.last_report().expect("the skips are reported");
    assert_eq!(
        skip_of(&report, "orders_to_files").element().map(ElementPath::as_str),
        Some(files_model.as_str())
    );
    let refused = DataHubCatalog::new(name(), version(), sources, Stub(snapshot()))
        .with_strict(true)
        .load()
        .expect_err("strict mode refuses the load");
    assert!(
        matches!(
            refused,
            DataHubError::Inconsistent {
                cause: Cause::RelationshipObjectStoreModel { .. }
            }
        ),
        "{refused:?}"
    );
}

/// Neither of two relationships of one name is kept: which came first is not a reason to keep one.
#[test]
fn two_relationships_of_one_name_are_both_skipped() {
    let twin = joining("orders_to_customer", ORDERS, "order_id", CUSTOMERS, "customer_id");
    let catalog = over(with(Vec::new(), vec![twin.clone()], Vec::new()));
    let pinned = catalog.load().expect("two relationships of one name do not refuse the load");
    assert_eq!(served(&pinned), ["revenue"]);
    assert!(pinned.definitions().relationships().is_empty());
    let report = catalog.last_report().expect("the skips are reported");
    assert_eq!(report.counts().get("invalid_relationship"), Some(&2));
    assert_eq!(
        skip_of(&report, "orders_to_customer").element().map(ElementPath::as_str),
        Some("relationship")
    );
    assert!(
        matches!(strict_cause(with(Vec::new(), vec![twin], Vec::new())), Cause::DuplicateRelationship { ref relationship }
            if relationship.as_str() == "orders_to_customer")
    );
}

/// 100 metrics and 40 relationships each cost one round, and the old bound was 32.
#[test]
fn a_catalog_of_defective_records_loads_whatever_their_number() {
    let metrics = (0..100)
        .map(|index| counting_on(&format!("ghost_{index:03}"), &format!("missing_{index:03}")))
        .collect();
    let relationships = (0..40)
        .map(|index| {
            joining(
                &format!("edge_{index:02}"),
                ORDERS,
                "customer_id",
                &format!("missing_{index:02}"),
                "customer_id",
            )
        })
        .collect();
    let catalog = over(with(Vec::new(), relationships, metrics));
    let pinned = catalog.load().expect("defective records never refuse the load");
    assert_eq!(served(&pinned), ["revenue"]);
    let counts = catalog.last_report().expect("the skips are reported").counts();
    assert_eq!(counts.get("inconsistent_metric"), Some(&100), "{counts:?}");
    assert_eq!(counts.get("invalid_relationship"), Some(&40), "{counts:?}");
}

/// The one refusal left is a byte cap over the whole set, which no choice of records to drop fits
/// fairly. The defective metric is left out first, so it is the cap that refuses and not the metric.
#[test]
fn a_catalog_over_its_byte_cap_is_refused_for_the_cap_and_not_a_defective_record() {
    let refused = over(with(Vec::new(), Vec::new(), vec![counting_on("ghost", "does_not_exist")]))
        .with_definitions_bound(DefinitionsByteBound::parse(10).expect("ten bytes is a bound"))
        .load()
        .expect_err("a catalog over its byte cap does not load");
    assert!(
        matches!(
            refused,
            DataHubError::Inconsistent {
                cause: Cause::DefinitionsTooLarge { .. }
            }
        ),
        "{refused:?}"
    );
}
