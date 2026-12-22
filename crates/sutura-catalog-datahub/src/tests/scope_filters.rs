//! The `environments`/`exclude_environments`/`urn_prefixes`/`exclude_urn_prefixes` scope filters
//! (`github.com/telekom/sutura#2138` part c): a dataset a declared filter excludes is scoped out -
//! never offered as a model candidate, but counted in the `LoadReport` under
//! `SkipReason::OutOfScope`, the same in strict and non-strict mode. `domains`/`tags` filters are
//! explicitly out of scope and are not tested here.

use super::*;
use crate::document::DatasetUrn;

/// `fct_order` in `PROD`, `dim_customer` in `DEV` - one dataset per environment, otherwise the
/// same corpus shape [`super::dataset`] builds.
fn two_environments() -> Snapshot {
    let prod = dataset("fct_order", &["order_id"], "orders")
        .with_urn(DatasetUrn::parse("urn:li:dataset:(urn:li:dataPlatform:bigquery,fct_order,PROD)").expect("a test urn parses"));
    let dev = dataset("dim_customer", &["customer_id"], "customers").with_urn(
        DatasetUrn::parse("urn:li:dataset:(urn:li:dataPlatform:bigquery,dim_customer,DEV)").expect("a test urn parses"),
    );
    Snapshot::new(vec![prod, dev], Vec::new(), Vec::new())
}

#[test]
fn an_environments_allow_list_keeps_only_the_matching_dataset_and_counts_the_rest() {
    let catalog = over(two_environments())
        .with_scope_filters(vec![String::from("PROD")], Vec::new(), Vec::new(), Vec::new())
        .expect("a single allow-listed environment is a usable filter");
    let pinned = catalog.load().expect("the in-scope dataset still loads");
    assert_eq!(
        pinned
            .definitions()
            .models()
            .keys()
            .map(ModelName::to_string)
            .collect::<Vec<_>>(),
        ["bigquery__fct_order"],
        "only the PROD dataset becomes a model"
    );
    let report = catalog.last_report().expect("a report always exists after a load");
    assert_eq!(
        report.counts(),
        std::collections::BTreeMap::from([("out_of_scope", 1)]),
        "the DEV dataset is scoped out, not a skip, but still counted"
    );
}

#[test]
fn an_exclude_environments_deny_list_drops_the_matching_dataset_and_counts_it() {
    let catalog = over(two_environments())
        .with_scope_filters(Vec::new(), vec![String::from("DEV")], Vec::new(), Vec::new())
        .expect("a single deny-listed environment is a usable filter");
    let pinned = catalog.load().expect("the non-excluded dataset still loads");
    assert_eq!(
        pinned
            .definitions()
            .models()
            .keys()
            .map(ModelName::to_string)
            .collect::<Vec<_>>(),
        ["bigquery__fct_order"],
        "the DEV dataset is excluded, PROD is kept"
    );
    let report = catalog.last_report().expect("a report always exists after a load");
    assert_eq!(report.counts(), std::collections::BTreeMap::from([("out_of_scope", 1)]));
}

/// `exclude_environments` matches case-insensitively ([`crate::scope::Environment::matches`]): a
/// deny-list entry spelled `dev` still excludes a urn whose own environment token is `DEV`.
#[test]
fn an_exclude_environments_entry_matches_a_differently_cased_dataset_environment() {
    let catalog = over(two_environments())
        .with_scope_filters(Vec::new(), vec![String::from("dev")], Vec::new(), Vec::new())
        .expect("a single deny-listed environment is a usable filter");
    let pinned = catalog.load().expect("the non-excluded dataset still loads");
    assert_eq!(
        pinned
            .definitions()
            .models()
            .keys()
            .map(ModelName::to_string)
            .collect::<Vec<_>>(),
        ["bigquery__fct_order"],
        "the DEV dataset is excluded despite the lower-case filter spelling"
    );
}

#[test]
fn a_urn_prefixes_allow_list_keeps_only_the_matching_dataset() {
    let catalog = over(two_environments())
        .with_scope_filters(
            Vec::new(),
            Vec::new(),
            vec![String::from("urn:li:dataset:(urn:li:dataPlatform:bigquery,fct")],
            Vec::new(),
        )
        .expect("a single allow-listed urn prefix is a usable filter");
    let pinned = catalog.load().expect("the matching-prefix dataset still loads");
    assert_eq!(
        pinned
            .definitions()
            .models()
            .keys()
            .map(ModelName::to_string)
            .collect::<Vec<_>>(),
        ["bigquery__fct_order"]
    );
    let report = catalog.last_report().expect("a report always exists after a load");
    assert_eq!(report.counts(), std::collections::BTreeMap::from([("out_of_scope", 1)]));
}

/// An expected exclusion is counted under `out_of_scope` but is not a defect: it neither raises
/// the defect total an exit code reads nor takes a slot in the bounded offender list.
#[test]
fn a_scoped_out_dataset_is_counted_but_is_not_an_offender() {
    let catalog = over(two_environments())
        .with_scope_filters(
            Vec::new(),
            Vec::new(),
            vec![String::from("urn:li:dataset:(urn:li:dataPlatform:bigquery,fct")],
            Vec::new(),
        )
        .expect("a single allow-listed urn prefix is a usable filter");
    catalog.load().expect("the matching-prefix dataset still loads");
    let report = catalog.last_report().expect("a report always exists after a load");
    assert_eq!(report.counts(), std::collections::BTreeMap::from([("out_of_scope", 1)]));
    assert_eq!(report.len(), 0, "an expected exclusion is not a defect");
    assert!(report.skips().is_empty(), "an expected exclusion takes no offender slot");
}

#[test]
fn an_exclude_urn_prefixes_deny_list_drops_the_matching_dataset() {
    let catalog = over(two_environments())
        .with_scope_filters(
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![String::from("urn:li:dataset:(urn:li:dataPlatform:bigquery,dim")],
        )
        .expect("a single deny-listed urn prefix is a usable filter");
    let pinned = catalog.load().expect("the non-excluded dataset still loads");
    assert_eq!(
        pinned
            .definitions()
            .models()
            .keys()
            .map(ModelName::to_string)
            .collect::<Vec<_>>(),
        ["bigquery__fct_order"]
    );
    let report = catalog.last_report().expect("a report always exists after a load");
    assert_eq!(report.counts(), std::collections::BTreeMap::from([("out_of_scope", 1)]));
}

/// No filter declared on an axis means every dataset on that axis loads - the empty-is-permissive
/// default [`DataHubCatalog::in_scope`] documents.
#[test]
fn no_filters_declared_keeps_every_dataset() {
    let catalog = over(two_environments());
    let pinned = catalog.load().expect("with no filters declared, both datasets load");
    assert_eq!(pinned.definitions().models().len(), 2);
}

/// Scoping applies the same way under `strict: true` - a scoped-out dataset is not a defect the
/// way an unusable field or an unmapped platform is, so strict mode does not turn it into a
/// refusal.
#[test]
fn scope_filters_apply_the_same_way_in_strict_mode() {
    let catalog = over(two_environments())
        .with_scope_filters(vec![String::from("PROD")], Vec::new(), Vec::new(), Vec::new())
        .expect("a single allow-listed environment is a usable filter")
        .with_strict(true);
    let pinned = catalog
        .load()
        .expect("strict mode still loads with the DEV dataset scoped out, not refused");
    assert_eq!(
        pinned
            .definitions()
            .models()
            .keys()
            .map(ModelName::to_string)
            .collect::<Vec<_>>(),
        ["bigquery__fct_order"]
    );
}

/// A relationship naming a model whose only dataset was scoped out is dropped and recorded in
/// non-strict mode, the scope-filter half of the `#2138` part a cascade
/// (`SkipReason::RelationshipOutOfScopeModel`) - exactly as a relationship naming an ordinarily
/// dropped model (a collision, say) is cascade-skipped rather than failing the whole load. Strict
/// mode is unaffected: see
/// `tests::skip_and_report::a_relationship_naming_a_collision_dropped_model_is_skipped_the_rest_loads`
/// for the ordinary-drop half of the same cascade, and
/// `tests::skip_and_report::never_refuse::a_metric_on_a_model_no_dataset_offers_is_skipped_beside_a_collision`
/// for a name NO dataset ever offered at all, which is skipped too.
#[test]
fn a_relationship_naming_a_scoped_out_models_name_is_skipped_the_rest_loads() {
    let snapshot = Snapshot::new(
        vec![
            dataset("fct_order", &["order_id", "customer_id"], "orders"),
            dataset("dim_customer", &["customer_id"], "customers").with_urn(
                DatasetUrn::parse("urn:li:dataset:(urn:li:dataPlatform:bigquery,dim_customer,DEV)").expect("a test urn parses"),
            ),
        ],
        vec![RelationshipAspect::new(
            String::from("orders_to_customer"),
            String::from(ORDERS),
            String::from("customer_id"),
            String::from(CUSTOMERS),
            String::from("customer_id"),
            Some(Cardinality::NOne),
        )],
        Vec::new(),
    );
    let catalog = over(snapshot)
        .with_scope_filters(vec![String::from("PROD")], Vec::new(), Vec::new(), Vec::new())
        .expect("a single allow-listed environment is a usable filter");
    let pinned = catalog.load().expect("the order model still loads without its relationship");
    assert_eq!(pinned.definitions().models().len(), 1, "only the in-scope model survives");
    assert_eq!(
        pinned.definitions().relationships().len(),
        0,
        "the relationship naming the scoped-out model is dropped"
    );
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(
        report.counts(),
        std::collections::BTreeMap::from([("out_of_scope", 1), ("relationship_out_of_scope_model", 1)])
    );
    let cascade = report
        .skips()
        .iter()
        .find(|skip| skip.reason().code() == "relationship_out_of_scope_model")
        .expect("the cascade skip is in the report");
    assert!(
        matches!(
            cascade.reason(),
            SkipReason::RelationshipOutOfScopeModel { field, model }
                if *field == "target" && model.as_str() == CUSTOMERS
        ),
        "{:?}",
        cascade.reason()
    );
}

/// The metric-side mirror of the relationship cascade above: a metric naming a model whose only
/// dataset was scoped out is dropped and recorded (`SkipReason::MetricOutOfScopeModel`) rather
/// than failing the whole load.
#[test]
fn a_metric_naming_a_scoped_out_models_name_is_skipped_the_rest_loads() {
    let snapshot = Snapshot::new(
        vec![
            dataset("fct_order", &["order_id"], "orders"),
            dataset("dim_customer", &["customer_id"], "customers").with_urn(
                DatasetUrn::parse("urn:li:dataset:(urn:li:dataPlatform:bigquery,dim_customer,DEV)").expect("a test urn parses"),
            ),
        ],
        Vec::new(),
        vec![MetricAspect::with_sutura(
            String::from("customer_count"),
            String::from("ANSI_SQL"),
            String::from("COUNT(*)"),
            SuturaContent::new(
                String::from(CUSTOMERS),
                Measure::Simple(Term::Aggregate(AggregatedColumn::new(
                    Aggregate::Count,
                    ColumnName::parse("customer_id").expect("a test column is a column"),
                ))),
                String::from("customer_id"),
                vec![Grain::Month],
            ),
        )],
    );
    let catalog = over(snapshot)
        .with_scope_filters(vec![String::from("PROD")], Vec::new(), Vec::new(), Vec::new())
        .expect("a single allow-listed environment is a usable filter");
    let pinned = catalog.load().expect("the load still succeeds with the metric dropped");
    assert_eq!(
        pinned.definitions().metrics().len(),
        0,
        "the metric naming the scoped-out model is dropped"
    );
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(
        report.counts(),
        std::collections::BTreeMap::from([("metric_out_of_scope_model", 1), ("out_of_scope", 1)])
    );
    let cascade = report
        .skips()
        .iter()
        .find(|skip| skip.reason().code() == "metric_out_of_scope_model")
        .expect("the cascade skip is in the report");
    assert!(
        matches!(
            cascade.reason(),
            SkipReason::MetricOutOfScopeModel { model } if model.as_str() == CUSTOMERS
        ),
        "{:?}",
        cascade.reason()
    );
}
