//! The graceful finest-grain skip-and-report tests (`github.com/telekom/sutura#2138` part a/b):
//! a bad field, description or relationship is dropped while the rest of the bundle loads, and
//! every drop is counted and logged.

use super::*;

/// A field `DataHub` cannot carry as a usable identifier is dropped; the rest of the dataset loads
/// (`github.com/telekom/sutura#2138` part a, owner's finest-grain requirement).
#[test]
fn a_dataset_with_one_bad_field_keeps_its_good_fields() {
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

/// `offenders(limit)` truncates rather than naming every skip - the "bounded offender list"
/// `github.com/telekom/sutura#2138` part b asks for. With every skip sharing one reason, the
/// retention bound is [`crate::OFFENDERS_PER_REASON`] (per `github.com/telekom/sutura#2152`
/// part b, each reason gets its own slice rather than one shared, encounter-order queue).
#[test]
fn offenders_is_bounded_by_the_default_limit() {
    let bad_columns: Vec<String> = (0..25usize + 5).map(|i| format!("bad\"col {i}")).collect();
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
    assert_eq!(report.len(), 25usize + 5, "every bad column is counted");
    assert_eq!(
        report.offenders(25usize).len(),
        crate::OFFENDERS_PER_REASON,
        "one reason's retained examples are bounded by its own per-reason slice"
    );
}

/// `skips()` itself is bounded storage, not a full history `offenders` merely slices a view of -
/// `len()`/`counts()` stay exact totals while the retained `Skip` detail is capped, so a catalog
/// with many bad elements costs a bounded amount of memory for the life of the report
/// (`github.com/telekom/sutura#2138` part b, "bounded storage").
#[test]
fn skips_storage_itself_is_capped_not_just_the_offenders_view() {
    let bad_columns: Vec<String> = (0..25usize + 5).map(|i| format!("bad\"col {i}")).collect();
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
    assert_eq!(report.len(), 25usize + 5, "the exact total is still unbounded");
    assert_eq!(
        report.counts(),
        std::collections::BTreeMap::from([("invalid_column", 25usize + 5)]),
        "the per-reason tally stays exact too"
    );
    assert_eq!(
        report.skips().len(),
        crate::OFFENDERS_PER_REASON,
        "skips() exposes only the retained examples, bounded per reason - storage is bounded, not just the offenders() view of it"
    );
}

/// The first load's startup line names the exact skipped total, the per-reason counts, and lines
/// each retained offender (urn, platform, element path, reason) - and, because this dataset skips
/// more columns than [`crate::OFFENDERS_PER_REASON`], a trailing `"+N more"` marker saying the
/// list itself was truncated rather than silently stopping short.
#[test]
fn a_startup_log_lists_counts_offenders_and_a_more_marker_when_over_the_bound() {
    let bad_columns: Vec<String> = (0..25usize + 5).map(|i| format!("bad\"col {i}")).collect();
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
        25usize + 5,
        "the summary names the exact total, not the bounded retention: {parsed}"
    );

    // Bunyan renders each `?`-formatted field as a string holding `Debug`'s own `{"k": v}`
    // syntax, which happens to be valid JSON - parsed again rather than matched as a substring.
    let counts: serde_json::Value = serde_json::from_str(parsed["counts"].as_str().expect("a string field")).expect("valid JSON");
    assert_eq!(counts["invalid_column"], 25usize + 5, "{parsed}");

    let offenders: Vec<String> = serde_json::from_str(parsed["offenders"].as_str().expect("a string field")).expect("valid JSON");
    assert_eq!(
        offenders.len(),
        crate::OFFENDERS_PER_REASON + 1,
        "the per-reason-bounded offender lines, plus the trailing more-marker: {offenders:?}"
    );
    assert_eq!(
        offenders.last().map(String::as_str),
        Some("+25 more invalid_column"),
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
/// at [`crate::OFFENDERS_PER_REASON`] rather than one line per skip, so a catalog with many bad
/// columns still produces a bounded number of log lines (`github.com/telekom/sutura#2138` part b,
/// the startup log's own offender detail).
#[test]
fn a_startup_log_also_lines_one_entry_per_offender_bounded() {
    let bad_columns: Vec<String> = (0..25usize + 5).map(|i| format!("bad\"col {i}")).collect();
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
        crate::OFFENDERS_PER_REASON,
        "one line per retained offender, bounded by the per-reason retention limit, not the full total: {per_offender_lines:?}"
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
