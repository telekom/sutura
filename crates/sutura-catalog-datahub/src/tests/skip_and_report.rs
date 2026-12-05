//! The graceful finest-grain skip-and-report tests (`github.com/telekom/sutura#2138` part a/b):
//! a bad field, description or relationship is dropped while the rest of the bundle loads, and
//! every drop is counted and logged.

use super::*;

/// A field `DataHub` cannot carry as a usable identifier is dropped; the rest of the dataset loads
/// (`github.com/telekom/sutura#2138` part a, owner's finest-grain requirement).
#[test]
fn a_dataset_with_one_bad_field_keeps_its_good_fields() {
    // `bad"col`, not `bad\"col` - `github.com/telekom/sutura#2152` part a widened `ColumnName` to
    // admit a space, so a space-named field no longer belongs in this fixture; a quote is still
    // refused, because it would let the quoted identifier the generator wraps it in stop being one.
    let snapshot = Snapshot::new(
        vec![dataset("fct_order", &["amount_cents", "bad\"col"], "Net revenue orders.")],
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
        matches!(skip.reason(), SkipReason::InvalidColumn { column } if column == "bad\"col"),
        "{:?}",
        skip.reason()
    );
    assert_eq!(skip.label(), "bigquery__fct_order.bad\"col");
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
    assert_eq!(report.skips()[0].label(), "customer_to_orders_undeclared");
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

/// `strict: true` refuses the same `fields: []` dataset non-strict mode would skip, and the
/// refusal names the dataset's own urn and platform, not only the derived model name
/// (`github.com/telekom/sutura#2138` part a, a strict error must name the record to act on).
#[test]
fn strict_mode_reproduces_the_hard_refusal_on_a_fields_empty_dataset() {
    let snapshot = Snapshot::new(vec![dataset("empty_table", &[], "")], Vec::new(), Vec::new());
    let error = over(snapshot)
        .with_strict(true)
        .load()
        .expect_err("strict mode refuses a fields-empty dataset rather than skip it");
    assert!(
        matches!(
            error,
            DataHubError::NoFields { ref model, ref urn, ref platform }
                if model == "bigquery__empty_table"
                    && urn == "urn:li:dataset:(urn:li:dataPlatform:bigquery,empty_table,PROD)"
                    && platform == "bigquery"
        ),
        "{error:?}"
    );
}

/// `strict: true` on a dataset whose platform has no declared source names the dataset's own urn
/// and platform, not just the derived model name.
#[test]
fn strict_mode_on_an_unmapped_platform_names_the_urn_and_platform() {
    let snapshot = Snapshot::new(
        vec![DatasetAspect::new(
            String::from("odd_table"),
            String::from("snowflake"),
            vec![String::from("id")],
            String::new(),
        )],
        Vec::new(),
        Vec::new(),
    );
    let error = over(snapshot)
        .with_strict(true)
        .load()
        .expect_err("strict mode refuses an unmapped-platform dataset rather than skip it");
    assert!(
        matches!(
            error,
            DataHubError::UnknownPlatform { ref model, ref urn, ref platform }
                if model == "snowflake__odd_table"
                    && urn == "urn:li:dataset:(urn:li:dataPlatform:snowflake,odd_table,PROD)"
                    && platform == "snowflake"
        ),
        "{error:?}"
    );
}

/// `counts()` tallies each distinct [`SkipReason::code`] separately, not just a total.
#[test]
fn counts_tally_each_distinct_skip_reason() {
    let snapshot = Snapshot::new(
        vec![
            dataset("fct_order", &["amount_cents", "bad\"col"], "Net revenue orders."),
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
        .map(|i| format!("bad\"col {i}"))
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
    assert_eq!(
        report.len(),
        crate::DEFAULT_OFFENDER_LIMIT + 5,
        "every bad\"column is counted"
    );
    assert_eq!(
        report.offenders(crate::DEFAULT_OFFENDER_LIMIT).len(),
        crate::DEFAULT_OFFENDER_LIMIT,
        "the offender list itself is bounded, unlike the count"
    );
}

/// `skips()` itself is bounded storage, not a full history `offenders` merely slices a view of -
/// `len()`/`counts()` stay exact totals while the retained `Skip` detail is capped, so a catalog
/// with many bad elements costs a bounded amount of memory for the life of the report
/// (`github.com/telekom/sutura#2138` part b, "bounded storage").
#[test]
fn skips_storage_itself_is_capped_not_just_the_offenders_view() {
    let bad_columns: Vec<String> = (0..crate::DEFAULT_OFFENDER_LIMIT + 5)
        .map(|i| format!("bad\"col {i}"))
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
    assert_eq!(
        report.len(),
        crate::DEFAULT_OFFENDER_LIMIT + 5,
        "the exact total is still unbounded"
    );
    assert_eq!(
        report.counts(),
        std::collections::BTreeMap::from([("invalid_column", crate::DEFAULT_OFFENDER_LIMIT + 5)]),
        "the per-reason tally stays exact too"
    );
    assert_eq!(
        report.skips().len(),
        crate::DEFAULT_OFFENDER_LIMIT,
        "skips() exposes only the retained examples - storage is bounded, not just the offenders() view of it"
    );
}

/// Two datasets collide on one model name in non-strict mode: BOTH are skipped, not "first wins",
/// per `github.com/telekom/sutura#2138` part a's cascade requirement. A naive single-pass
/// `insert`-and-check can only catch the second; this asserts zero models of that name survive
/// and both colliding datasets, including the one that would have been first, are reported.
#[test]
fn a_model_name_collision_skips_every_dataset_none_survives() {
    let snapshot = Snapshot::new(
        vec![
            dataset("orders-db.public.customers", &["customer_id"], "first"),
            dataset("orders_db.public.customers", &["customer_id"], "second"),
        ],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot);
    let pinned = catalog
        .load()
        .expect("the load still succeeds, just with nothing under that name");
    assert!(
        !pinned
            .definitions()
            .models()
            .contains_key(&ModelName::parse("bigquery__orders_db__public__customers").expect("a test name parses")),
        "no dataset wins the collision"
    );
    assert_eq!(pinned.definitions().models().len(), 0, "both colliding datasets are dropped");
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(
        report.len(),
        2,
        "every colliding dataset is its own skip, including the first"
    );
    assert_eq!(report.counts(), std::collections::BTreeMap::from([("duplicate_model", 2)]));
}

/// A relationship naming a model that collided (so was dropped) is itself skipped rather than
/// failing the whole load - the cascade half of `github.com/telekom/sutura#2138` part a. The
/// relationship's own fields are otherwise fine; only the model behind them is gone.
#[test]
fn a_relationship_naming_a_collision_dropped_model_is_skipped_the_rest_loads() {
    let snapshot = Snapshot::new(
        vec![
            dataset("fct_order", &["order_id", "customer_id"], "Net revenue orders."),
            dataset("orders-db.public.customers", &["customer_id"], ""),
            dataset("orders_db.public.customers", &["customer_id"], ""),
        ],
        vec![RelationshipAspect::new(
            String::from("orders_to_customer"),
            String::from(ORDERS),
            String::from("customer_id"),
            String::from("bigquery__orders_db__public__customers"),
            String::from("customer_id"),
            Some(Cardinality::NOne),
        )],
        Vec::new(),
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("the order model still loads without its relationship");
    assert_eq!(pinned.definitions().models().len(), 1, "only the un-collided model survives");
    assert_eq!(
        pinned.definitions().relationships().len(),
        0,
        "the dangling relationship is dropped"
    );
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(
        report.counts(),
        std::collections::BTreeMap::from([("duplicate_model", 2), ("relationship_dropped_model", 1)])
    );
    let cascade = report
        .skips()
        .iter()
        .find(|skip| skip.reason().code() == "relationship_dropped_model")
        .expect("the cascade skip is in the report");
    assert!(
        matches!(
            cascade.reason(),
            SkipReason::RelationshipDroppedModel { field, model }
                if *field == "target" && model.as_str() == "bigquery__orders_db__public__customers"
        ),
        "{:?}",
        cascade.reason()
    );
}

/// A relationship naming a model on a platform this catalog never declared is itself skipped
/// rather than failing the whole load with `Inconsistent`/`RelationshipToUnknownModel` -
/// `github.com/telekom/sutura#2138`'s own reported scenario. An unmapped-platform dataset is a
/// dropped candidate exactly like a collision, not a name no dataset ever offered.
#[test]
fn a_relationship_naming_an_unmapped_platform_model_is_skipped_the_rest_loads() {
    let snapshot = Snapshot::new(
        vec![
            dataset("fct_order", &["order_id", "customer_id"], "Net revenue orders."),
            DatasetAspect::new(
                String::from("dim_customer"),
                String::from("dbt"),
                vec![String::from("customer_id")],
                String::new(),
            ),
        ],
        vec![RelationshipAspect::new(
            String::from("orders_to_customer"),
            String::from(ORDERS),
            String::from("customer_id"),
            String::from("dbt__dim_customer"),
            String::from("customer_id"),
            Some(Cardinality::NOne),
        )],
        Vec::new(),
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("the order model still loads without its relationship");
    assert_eq!(
        pinned.definitions().models().len(),
        1,
        "only the mapped-platform model survives"
    );
    assert_eq!(
        pinned.definitions().relationships().len(),
        0,
        "the dangling relationship is dropped"
    );
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(
        report.counts(),
        std::collections::BTreeMap::from([("unmapped_platform", 1), ("relationship_dropped_model", 1)])
    );
    let cascade = report
        .skips()
        .iter()
        .find(|skip| skip.reason().code() == "relationship_dropped_model")
        .expect("the cascade skip is in the report");
    assert!(
        matches!(
            cascade.reason(),
            SkipReason::RelationshipDroppedModel { field, model }
                if *field == "target" && model.as_str() == "dbt__dim_customer"
        ),
        "{:?}",
        cascade.reason()
    );
}

/// A metric naming a model that collided (so was dropped) is itself skipped rather than failing
/// the whole load - the metric-side cascade of `github.com/telekom/sutura#2138` part a.
#[test]
fn a_metric_naming_a_collision_dropped_model_is_skipped_the_rest_loads() {
    let snapshot = Snapshot::new(
        vec![
            dataset("orders-db.public.customers", &["customer_id"], ""),
            dataset("orders_db.public.customers", &["customer_id"], ""),
        ],
        Vec::new(),
        vec![MetricAspect::with_sutura(
            String::from("customer_count"),
            String::from("ANSI_SQL"),
            String::from("COUNT(*)"),
            SuturaContent::new(
                String::from("bigquery__orders_db__public__customers"),
                Measure::Simple(Term::Aggregate(AggregatedColumn::new(
                    Aggregate::Count,
                    ColumnName::parse("customer_id").expect("a test column is a column"),
                ))),
                String::from("customer_id"),
                vec![Grain::Month],
            ),
        )],
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("the load still succeeds with the metric dropped");
    assert_eq!(pinned.definitions().metrics().len(), 0, "the dangling metric is dropped");
    let report = catalog.last_report().expect("a load that skipped something reports it");
    assert_eq!(
        report.counts(),
        std::collections::BTreeMap::from([("duplicate_model", 2), ("metric_dropped_model", 1)])
    );
    let cascade = report
        .skips()
        .iter()
        .find(|skip| skip.reason().code() == "metric_dropped_model")
        .expect("the cascade skip is in the report");
    assert!(
        matches!(
            cascade.reason(),
            SkipReason::MetricDroppedModel { model } if model.as_str() == "bigquery__orders_db__public__customers"
        ),
        "{:?}",
        cascade.reason()
    );
}

/// A metric naming a model NO dataset ever offered - not one that was dropped - still hard-fails
/// through the domain exactly as before the cascade was added: a typo or a genuinely unknown
/// model is a content defect, not a graceful-degradation case, so it must not be silently
/// swallowed by the new cascade-skip path. Pins the split `dropped_models` draws against
/// `tests::a_metric_that_does_not_hold_together_is_refused_by_its_own_defect`'s own
/// `does_not_exist` case, from the other direction - a model collision is present here at all,
/// to prove the cascade check does not accidentally widen to catch this too.
#[test]
fn a_metric_naming_a_model_no_dataset_ever_offered_still_refuses_the_load() {
    let snapshot = Snapshot::new(
        vec![
            dataset("orders-db.public.customers", &["customer_id"], ""),
            dataset("orders_db.public.customers", &["customer_id"], ""),
        ],
        Vec::new(),
        vec![MetricAspect::with_sutura(
            String::from("customer_count"),
            String::from("ANSI_SQL"),
            String::from("COUNT(*)"),
            SuturaContent::new(
                String::from("does_not_exist"),
                Measure::Simple(Term::Aggregate(AggregatedColumn::new(
                    Aggregate::Count,
                    ColumnName::parse("customer_id").expect("a test column is a column"),
                ))),
                String::from("customer_id"),
                vec![Grain::Month],
            ),
        )],
    );
    let refused = over(snapshot)
        .load()
        .expect_err("a metric naming a never-real model does not load");
    assert!(
        matches!(
            refused,
            DataHubError::Inconsistent {
                cause: InconsistentDefinitions::UnknownModel { .. }
            }
        ),
        "{refused:?}"
    );
}

/// `strict: true` is unaffected by the cascade: the two pre-existing collision tests
/// (`tests::two_paths_that_read_as_one_model_name_are_refused_as_a_duplicate_model` and
/// `tests::two_long_paths_that_differ_only_where_a_character_became_an_underscore_are_refused_as_a_duplicate_model`)
/// already pin that a collision is refused by `Definitions::assemble_bounded`'s own
/// `DuplicateModel`, not skipped - this just names the invariant here too, next to its non-strict
/// counterpart, so the split between the two modes is visible in one file.
#[test]
fn strict_mode_still_refuses_a_collision_rather_than_skip_it() {
    let snapshot = Snapshot::new(
        vec![
            dataset("orders-db.public.customers", &["customer_id"], "first"),
            dataset("orders_db.public.customers", &["customer_id"], "second"),
        ],
        Vec::new(),
        Vec::new(),
    );
    let refused = over(snapshot)
        .with_strict(true)
        .load()
        .expect_err("strict mode refuses the collision rather than skip every dataset");
    assert!(
        matches!(
            refused,
            DataHubError::Inconsistent {
                cause: InconsistentDefinitions::DuplicateModel { ref model }
            } if model.as_str() == "bigquery__orders_db__public__customers"
        ),
        "{refused:?}"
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

/// A subscriber that writes `info` and above into a buffer, and the buffer - same pairing
/// `sutura-http`'s `inbound::tests::router::captured` uses, not a second writer.
fn captured() -> (
    sutura_runtime::testing::Capture,
    impl tracing::Subscriber + Send + Sync + 'static,
) {
    let sink = sutura_runtime::testing::Capture::new();
    let telemetry = sutura_config::TelemetrySettings::new(
        sutura_config::ServiceName::parse("sutura-test").expect("a test service name is a name"),
        sutura_config::LogFilter::parse("info").expect("a test directive is a directive"),
        sutura_config::LogFormat::Bunyan,
        true,
    );
    let subscriber =
        sutura_runtime::telemetry::subscriber(&telemetry, sink.clone()).expect("a valid directive builds a subscriber");
    (sink, subscriber)
}

/// A refresh whose skip changed reason entirely (one column's reason swaps from `InvalidColumn`
/// to the dataset's own `InvalidDescription`) is logged with exact per-reason count deltas: the
/// old code's count clears by one, the new code's count newly breaks by one - not merely a
/// bounded example list (`github.com/telekom/sutura#2138` part b correction).
#[test]
fn a_refresh_logs_exact_newly_broken_and_cleared_counts() {
    let mut catalog = over(Snapshot::new(
        vec![dataset("fct_order", &["amount_cents", "bad\"col"], "Net revenue orders.")],
        Vec::new(),
        Vec::new(),
    ));
    catalog.load().expect("the first load skips the one bad\"column");

    let broken = format!("Net revenue{}orders.", '\u{200F}');
    catalog.reader.0 = Snapshot::new(vec![dataset("fct_order", &["amount_cents"], &broken)], Vec::new(), Vec::new());

    let (sink, subscriber) = captured();
    tracing::subscriber::with_default(subscriber, || {
        catalog.load().expect("the refresh still loads the model");
    });
    let rendered = sink.contents();
    let line = rendered
        .lines()
        .find(|line| line.contains("DataHub catalog refresh skips changed"))
        .expect("the refresh logs a skips-changed line");
    let parsed: serde_json::Value = serde_json::from_str(line).expect("the captured line is one JSON object");
    // Bunyan renders each `?`-formatted field as a string holding `Debug`'s own `{"k": v}`
    // syntax, which happens to be valid JSON - parsed again rather than matched as a substring.
    let newly_broken: serde_json::Value =
        serde_json::from_str(parsed["newly_broken"].as_str().expect("a string field")).expect("valid JSON");
    let cleared: serde_json::Value =
        serde_json::from_str(parsed["cleared"].as_str().expect("a string field")).expect("valid JSON");
    assert_eq!(newly_broken["invalid_description"], 1, "{parsed}");
    assert_eq!(cleared["invalid_column"], 1, "{parsed}");
}

/// A refresh whose snapshot is byte-for-byte identical to the first load's stays quiet: nothing
/// changed, by either count or identity (`github.com/telekom/sutura#2138` part b).
#[test]
fn an_identical_refresh_stays_quiet() {
    let mut catalog = over(Snapshot::new(
        vec![dataset("fct_order", &["amount_cents", "bad\"col"], "Net revenue orders.")],
        Vec::new(),
        Vec::new(),
    ));
    catalog.load().expect("the first load skips the one bad\"column");

    catalog.reader.0 = Snapshot::new(
        vec![dataset("fct_order", &["amount_cents", "bad\"col"], "Net revenue orders.")],
        Vec::new(),
        Vec::new(),
    );

    let (sink, subscriber) = captured();
    tracing::subscriber::with_default(subscriber, || {
        catalog.load().expect("the refresh still loads the model");
    });
    let rendered = sink.contents();
    assert!(
        !rendered.contains("DataHub catalog refresh skips changed"),
        "an identical refresh should not be logged as a change: {rendered}"
    );
}

/// A refresh that swaps WHICH column is bad, while the per-reason counts stay exactly the same
/// (one `invalid_column` clears, a different one newly breaks, net zero), is still logged: the
/// diff is over counts AND retained example identities, not counts alone, so a swap under one
/// unchanged code is not silently dropped (`github.com/telekom/sutura#2138` part b correction).
#[test]
fn a_refresh_that_swaps_the_offending_column_under_an_unchanged_count_is_logged() {
    let mut catalog = over(Snapshot::new(
        vec![dataset(
            "fct_order",
            &["amount_cents", "first bad\"col"],
            "Net revenue orders.",
        )],
        Vec::new(),
        Vec::new(),
    ));
    catalog.load().expect("the first load skips the one bad\"column");

    catalog.reader.0 = Snapshot::new(
        vec![dataset(
            "fct_order",
            &["amount_cents", "second bad\"col"],
            "Net revenue orders.",
        )],
        Vec::new(),
        Vec::new(),
    );

    let (sink, subscriber) = captured();
    tracing::subscriber::with_default(subscriber, || {
        catalog.load().expect("the refresh still loads the model");
    });
    let rendered = sink.contents();
    let line = rendered
        .lines()
        .find(|line| line.contains("DataHub catalog refresh skips changed"))
        .expect("a count-neutral identity swap is still logged as a change");
    let parsed: serde_json::Value = serde_json::from_str(line).expect("the captured line is one JSON object");
    // Bunyan renders each `?`-formatted field as a string holding `Debug`'s own `{"k": v}`
    // syntax, which happens to be valid JSON - parsed again rather than matched as a substring.
    let newly_broken: serde_json::Value =
        serde_json::from_str(parsed["newly_broken"].as_str().expect("a string field")).expect("valid JSON");
    let cleared: serde_json::Value =
        serde_json::from_str(parsed["cleared"].as_str().expect("a string field")).expect("valid JSON");
    assert!(
        newly_broken.get("invalid_column").is_none(),
        "{parsed} the count did not change"
    );
    assert!(cleared.get("invalid_column").is_none(), "{parsed} the count did not change");
    let new_examples: serde_json::Value =
        serde_json::from_str(parsed["new_examples"].as_str().expect("a string field")).expect("valid JSON");
    assert!(
        new_examples
            .as_array()
            .expect("an array field")
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("second bad\"col")),
        "{parsed}"
    );
    let cleared_examples: serde_json::Value =
        serde_json::from_str(parsed["cleared_examples"].as_str().expect("a string field")).expect("valid JSON");
    assert!(
        cleared_examples
            .as_array()
            .expect("an array field")
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("first bad\"col")),
        "{parsed}"
    );
}

/// The first load's startup line names the exact skipped total, the per-reason counts, and lines
/// each retained offender (urn, platform, element path, reason) - and, because this dataset skips
/// more columns than [`crate::DEFAULT_OFFENDER_LIMIT`], a trailing `"+N more"` marker saying the
/// list itself was truncated rather than silently stopping short.
#[test]
fn a_startup_log_lists_counts_offenders_and_a_more_marker_when_over_the_bound() {
    let bad_columns: Vec<String> = (0..crate::DEFAULT_OFFENDER_LIMIT + 5)
        .map(|i| format!("bad\"col {i}"))
        .collect();
    let mut columns: Vec<&str> = vec!["amount_cents"];
    columns.extend(bad_columns.iter().map(String::as_str));
    let catalog = over(Snapshot::new(
        vec![dataset("fct_order", &columns, "Net revenue orders.")],
        Vec::new(),
        Vec::new(),
    ));

    let (sink, subscriber) = captured();
    tracing::subscriber::with_default(subscriber, || {
        catalog.load().expect("the one good column still loads");
    });
    let rendered = sink.contents();
    let line = rendered
        .lines()
        .find(|line| line.contains("DataHub catalog loaded with skipped elements"))
        .expect("the first load logs a startup line");
    let parsed: serde_json::Value = serde_json::from_str(line).expect("the captured line is one JSON object");

    assert_eq!(
        parsed["skipped"],
        crate::DEFAULT_OFFENDER_LIMIT + 5,
        "the summary names the exact total, not the bounded retention: {parsed}"
    );

    // Bunyan renders each `?`-formatted field as a string holding `Debug`'s own `{"k": v}`
    // syntax, which happens to be valid JSON - parsed again rather than matched as a substring.
    let counts: serde_json::Value = serde_json::from_str(parsed["counts"].as_str().expect("a string field")).expect("valid JSON");
    assert_eq!(counts["invalid_column"], crate::DEFAULT_OFFENDER_LIMIT + 5, "{parsed}");

    let offenders: Vec<String> = serde_json::from_str(parsed["offenders"].as_str().expect("a string field")).expect("valid JSON");
    assert_eq!(
        offenders.len(),
        crate::DEFAULT_OFFENDER_LIMIT + 1,
        "the bounded offender lines, plus the trailing more-marker: {offenders:?}"
    );
    assert_eq!(
        offenders.last().map(String::as_str),
        Some("+5 more"),
        "the line says how many offenders it left out: {offenders:?}"
    );
    assert!(
        offenders[0].contains("urn:li:dataset:(urn:li:dataPlatform:bigquery,fct_order,PROD)")
            && offenders[0].contains("(bigquery)")
            && offenders[0].contains("bad\"col 0")
            && offenders[0].contains("is not a usable identifier"),
        "each offender line names the urn (not just the derived label), platform, element path \
         and reason: {}",
        offenders[0]
    );
}

/// The first load emits one line PER retained offender, in addition to the summary line - bounded
/// at [`crate::DEFAULT_OFFENDER_LIMIT`] rather than one line per skip, so a catalog with many bad
/// columns still produces a bounded number of log lines (`github.com/telekom/sutura#2138` part b,
/// the startup log's own offender detail).
#[test]
fn a_startup_log_also_lines_one_entry_per_offender_bounded() {
    let bad_columns: Vec<String> = (0..crate::DEFAULT_OFFENDER_LIMIT + 5)
        .map(|i| format!("bad\"col {i}"))
        .collect();
    let mut columns: Vec<&str> = vec!["amount_cents"];
    columns.extend(bad_columns.iter().map(String::as_str));
    let catalog = over(Snapshot::new(
        vec![dataset("fct_order", &columns, "Net revenue orders.")],
        Vec::new(),
        Vec::new(),
    ));

    let (sink, subscriber) = captured();
    tracing::subscriber::with_default(subscriber, || {
        catalog.load().expect("the one good column still loads");
    });
    let rendered = sink.contents();
    let per_offender_lines: Vec<&str> = rendered
        .lines()
        .filter(|line| line.contains("DataHub catalog element skipped"))
        .collect();
    assert_eq!(
        per_offender_lines.len(),
        crate::DEFAULT_OFFENDER_LIMIT,
        "one line per retained offender, bounded by the retention limit, not the full total: {per_offender_lines:?}"
    );
    let first: serde_json::Value =
        serde_json::from_str(per_offender_lines[0]).expect("each per-offender line is one JSON object");
    assert_eq!(first["reason"], "invalid_column", "{first}");
    assert!(
        first["skip"]
            .as_str()
            .expect("a string field")
            .contains("bigquery__fct_order"),
        "the per-offender line names the urn too: {first}"
    );

    let summary_lines: Vec<&str> = rendered
        .lines()
        .filter(|line| line.contains("DataHub catalog loaded with skipped elements"))
        .collect();
    assert_eq!(
        summary_lines.len(),
        1,
        "the per-offender lines are in ADDITION to the one summary line, not a replacement: {summary_lines:?}"
    );
}

/// A platform-instance table path (`<instance>.<db>.<schema>.<table>`, `#2141`) resolves through
/// `platform_instances`, with the instance segment stripped before the rest is parsed as the
/// table.
#[test]
fn a_platform_instance_table_path_resolves_through_the_declared_source() {
    let snapshot = Snapshot::new(
        vec![dataset(
            "warehouse1.acme.sales.orders",
            &["amount_cents"],
            "Net revenue orders.",
        )],
        Vec::new(),
        Vec::new(),
    );
    let instance_source = SourceName::parse("bq_warehouse1").expect("a test source name is a name");
    let pinned = over(snapshot)
        .with_platform_instances(&BTreeMap::from([(
            crate::DataHubPlatform::parse("bigquery").expect("a test platform is a platform"),
            BTreeMap::from([(
                crate::PlatformInstanceKey::parse("warehouse1").expect("a test instance key is a key"),
                instance_source.clone(),
            )]),
        )]))
        .load()
        .expect("a mapped platform instance loads");
    let model = pinned.definitions().models().values().next().expect("the dataset is a model");
    assert_eq!(
        model.source(),
        &instance_source,
        "the model binds to the instance's own source"
    );
    let expected = sutura_domain::model::QualifiedTable::parse("acme.sales.orders")
        .expect("the instance segment is stripped before the table is parsed");
    assert_eq!(
        model.table(),
        &expected,
        "the instance segment never reaches QualifiedTable::parse"
    );
    assert_eq!(
        model.name(),
        &ModelName::parse("bigquery__warehouse1__acme__sales__orders").expect("a test model name is a name"),
        "the instance token is kept in the model name, not just stripped from the table path (#2146)"
    );
}

/// `#2146`: two platform instances resolving the SAME `<db>.<schema>.<table>` get distinct model
/// names - the instance token in the name is what tells them apart, since `QualifiedTable` itself
/// is identical for both.
#[test]
fn two_platform_instances_sharing_a_table_path_get_distinct_model_names() {
    let snapshot = Snapshot::new(
        vec![
            dataset("warehouse1.acme.sales.orders", &["amount_cents"], "Instance 1."),
            dataset("warehouse2.acme.sales.orders", &["amount_cents"], "Instance 2."),
        ],
        Vec::new(),
        Vec::new(),
    );
    let source1 = SourceName::parse("bq_warehouse1").expect("a test source name is a name");
    let source2 = SourceName::parse("bq_warehouse2").expect("a test source name is a name");
    let pinned = over(snapshot)
        .with_platform_instances(&BTreeMap::from([(
            crate::DataHubPlatform::parse("bigquery").expect("a test platform is a platform"),
            BTreeMap::from([
                (
                    crate::PlatformInstanceKey::parse("warehouse1").expect("a test instance key is a key"),
                    source1,
                ),
                (
                    crate::PlatformInstanceKey::parse("warehouse2").expect("a test instance key is a key"),
                    source2,
                ),
            ]),
        )]))
        .load()
        .expect("two instances of the same platform, each mapped, both load");
    let names: std::collections::BTreeSet<_> = pinned
        .definitions()
        .models()
        .values()
        .map(sutura_domain::catalog::Model::name)
        .collect();
    assert_eq!(
        names.len(),
        2,
        "two distinct instances must not collide on model name: {names:?}"
    );
    assert!(names.contains(&ModelName::parse("bigquery__warehouse1__acme__sales__orders").expect("a test model name is a name")));
    assert!(names.contains(&ModelName::parse("bigquery__warehouse2__acme__sales__orders").expect("a test model name is a name")));
}

/// A platform-instance segment with no `platform_instances` entry is skipped and reported under
/// its own reason, naming the instance - never the generic `InvalidTablePath`.
#[test]
fn an_unmapped_platform_instance_is_skipped_and_reported_by_name() {
    let snapshot = Snapshot::new(
        vec![
            dataset("fct_order", &["amount_cents"], "Net revenue orders."),
            dataset("warehouse1.acme.sales.orders", &["amount_cents"], ""),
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
        matches!(
            report.skips()[0].reason(),
            SkipReason::UnmappedPlatformInstance { instance, platform }
                if instance == "warehouse1" && platform == "bigquery"
        ),
        "{:?}",
        report.skips()[0].reason()
    );
}

/// `strict: true` on an unmapped platform instance refuses the load, naming the instance, the
/// platform and the dataset's own urn - not just the derived model name.
#[test]
fn strict_mode_on_an_unmapped_platform_instance_names_the_instance_and_urn() {
    let snapshot = Snapshot::new(
        vec![dataset("warehouse1.acme.sales.orders", &["amount_cents"], "")],
        Vec::new(),
        Vec::new(),
    );
    let error = over(snapshot)
        .with_strict(true)
        .load()
        .expect_err("strict mode refuses an unmapped platform instance rather than skip it");
    assert!(
        matches!(
            error,
            DataHubError::UnknownPlatformInstance { ref model, ref urn, ref platform, ref instance }
                if model == "bigquery__warehouse1__acme__sales__orders"
                    && urn == "urn:li:dataset:(urn:li:dataPlatform:bigquery,warehouse1.acme.sales.orders,PROD)"
                    && platform == "bigquery"
                    && instance == "warehouse1"
        ),
        "{error:?}"
    );
}
