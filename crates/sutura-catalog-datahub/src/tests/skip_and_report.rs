//! The graceful finest-grain skip-and-report tests (`github.com/telekom/sutura#2138` part a/b):
//! a bad field, description or relationship is dropped while the rest of the bundle loads, and
//! every drop is counted and logged.

use super::*;

/// A field `DataHub` cannot carry as a usable identifier is dropped; the rest of the dataset loads
/// (`github.com/telekom/sutura#2138` part a, owner's finest-grain requirement).
#[test]
fn a_dataset_with_one_bad_field_keeps_its_good_fields() {
    let snapshot = Snapshot::new(
        vec![dataset("fct_order", &["amount_cents", "bad col"], "Net revenue orders.")],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("the dataset still loads with its good field kept");
    let model = pinned.definitions().models().values().next().expect("the dataset is a model");
    assert_eq!(
        model.columns().map(|column| column.name().to_string()).collect::<Vec<_>>(),
        ["amount_cents"],
        "the unusable field is dropped, the usable one is kept"
    );
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(report.len(), 1);
    let skip = &report.skips()[0];
    assert!(
        matches!(skip.reason(), SkipReason::InvalidColumn { column } if column == "bad col"),
        "{:?}",
        skip.reason()
    );
    assert_eq!(skip.subject(), "bigquery__fct_order.bad col");
}

/// A dataset's own description is unreadable; the model loads with the good fields kept and the
/// description dropped rather than the whole dataset refused.
#[test]
fn a_dataset_with_a_broken_description_keeps_the_model() {
    let broken = format!("Net revenue{}orders.", '\u{200F}');
    let snapshot = Snapshot::new(vec![dataset("fct_order", &["amount_cents"], &broken)], Vec::new(), Vec::new());
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("the model loads with its description dropped");
    let model = pinned.definitions().models().values().next().expect("the dataset is a model");
    assert_eq!(model.description(), "", "the broken description is dropped, not kept");
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(report.len(), 1);
    assert!(
        matches!(report.skips()[0].reason(), SkipReason::InvalidDescription),
        "{:?}",
        report.skips()[0].reason()
    );
}

/// One bad relationship among good ones is dropped; the rest of the bundle, including the other
/// relationship, loads.
#[test]
fn one_bad_relationship_among_good_ones_is_dropped_the_rest_loads() {
    let corpus = corpus();
    let snapshot = Snapshot::new(
        corpus.datasets().to_vec(),
        vec![
            corpus.relationships()[0].clone(),
            RelationshipAspect::new(
                String::from("customer_to_orders_undeclared"),
                String::from(CUSTOMERS),
                String::from("customer_id"),
                String::from(ORDERS),
                String::from("customer_id"),
                None,
            ),
        ],
        corpus.metrics().to_vec(),
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("the good relationship still loads");
    assert_eq!(
        pinned
            .definitions()
            .relationships()
            .values()
            .map(|r| r.name().to_string())
            .collect::<Vec<_>>(),
        ["orders_to_customer"],
        "the bad relationship is dropped, the good one is kept"
    );
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(report.len(), 1);
    assert!(
        matches!(report.skips()[0].reason(), SkipReason::InvalidRelationship),
        "{:?}",
        report.skips()[0].reason()
    );
    assert_eq!(report.skips()[0].subject(), "customer_to_orders_undeclared");
}

/// An unmapped platform skips that one dataset and is reported; the rest of the bundle loads.
#[test]
fn an_unmapped_platform_is_skipped_and_reported_the_rest_loads() {
    let snapshot = Snapshot::new(
        vec![
            dataset("fct_order", &["amount_cents"], "Net revenue orders."),
            DatasetAspect::new(
                String::from("odd_table"),
                String::from("snowflake"),
                vec![String::from("id")],
                String::new(),
            ),
        ],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("the mapped dataset still loads");
    assert_eq!(pinned.definitions().models().len(), 1);
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(report.len(), 1);
    assert!(
        matches!(report.skips()[0].reason(), SkipReason::UnmappedPlatform { platform } if platform == "snowflake"),
        "{:?}",
        report.skips()[0].reason()
    );
}

/// A dataset with no fields at all - `fields: []` - is skipped and reported; a valid dataset
/// alongside it still loads. The acceptance scenario from `github.com/telekom/sutura#2138`.
#[test]
fn a_fields_empty_dataset_is_skipped_and_reported_a_valid_one_still_loads() {
    let snapshot = Snapshot::new(
        vec![
            dataset("fct_order", &["amount_cents"], "Net revenue orders."),
            dataset("empty_table", &[], ""),
        ],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("the valid dataset still loads");
    assert_eq!(pinned.definitions().models().len(), 1);
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(report.len(), 1);
    assert!(
        matches!(report.skips()[0].reason(), SkipReason::NoFields),
        "{:?}",
        report.skips()[0].reason()
    );
}

/// `strict: true` reproduces today's hard refusal on the same `fields: []` dataset.
#[test]
fn strict_mode_reproduces_the_hard_refusal_on_a_fields_empty_dataset() {
    let snapshot = Snapshot::new(vec![dataset("empty_table", &[], "")], Vec::new(), Vec::new());
    let error = over(snapshot)
        .with_strict(true)
        .load()
        .expect_err("strict mode refuses a fields-empty dataset rather than skip it");
    assert!(
        matches!(error, DataHubError::NoFields { ref model } if model == "bigquery__empty_table"),
        "{error:?}"
    );
}

/// `counts()` tallies each distinct [`SkipReason::code`] separately, not just a total.
#[test]
fn counts_tally_each_distinct_skip_reason() {
    let snapshot = Snapshot::new(
        vec![
            dataset("fct_order", &["amount_cents", "bad col"], "Net revenue orders."),
            DatasetAspect::new(
                String::from("odd_table"),
                String::from("snowflake"),
                vec![String::from("id")],
                String::new(),
            ),
        ],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot);
    catalog.load().expect("the mapped dataset's good column still loads");
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(report.len(), 2, "one skip per distinct cause");
    assert_eq!(
        report.counts(),
        std::collections::BTreeMap::from([("invalid_column", 1), ("unmapped_platform", 1)]),
        "each reason is its own tally, not folded into one count"
    );
}

/// `offenders(DEFAULT_OFFENDER_LIMIT)` truncates rather than naming every skip - the "bounded
/// offender list" `github.com/telekom/sutura#2138` part b asks for.
#[test]
fn offenders_is_bounded_by_the_default_limit() {
    let bad_columns: Vec<String> = (0..crate::DEFAULT_OFFENDER_LIMIT + 5)
        .map(|i| format!("bad col {i}"))
        .collect();
    let mut columns: Vec<&str> = vec!["amount_cents"];
    columns.extend(bad_columns.iter().map(String::as_str));
    let snapshot = Snapshot::new(
        vec![dataset("fct_order", &columns, "Net revenue orders.")],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot);
    catalog.load().expect("the one good column still loads");
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(report.len(), crate::DEFAULT_OFFENDER_LIMIT + 5, "every bad column is counted");
    assert_eq!(
        report.offenders(crate::DEFAULT_OFFENDER_LIMIT).len(),
        crate::DEFAULT_OFFENDER_LIMIT,
        "the offender list itself is bounded, unlike the count"
    );
}

/// A refresh that newly skips something beyond the first load's report logs only the new skip.
#[test]
fn a_refresh_that_newly_skips_something_is_logged_as_new() {
    let mut catalog = over(Snapshot::new(
        vec![dataset("fct_order", &["amount_cents"], "Net revenue orders.")],
        Vec::new(),
        Vec::new(),
    ));
    catalog.load().expect("the first load has nothing to skip");
    assert!(catalog.last_report().expect("a report exists after a load").is_empty());

    catalog.reader.0 = Snapshot::new(
        vec![
            dataset("fct_order", &["amount_cents"], "Net revenue orders."),
            dataset("empty_table", &[], ""),
        ],
        Vec::new(),
        Vec::new(),
    );
    catalog.load().expect("the refresh still loads the valid dataset");
    let report = catalog.last_report().expect("a report exists after the refresh");
    assert_eq!(report.len(), 1, "the refresh's new skip is recorded");
    assert!(matches!(report.skips()[0].reason(), SkipReason::NoFields));
}
