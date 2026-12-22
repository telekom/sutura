//! The graceful finest-grain skip-and-report tests (`github.com/telekom/sutura#2138` part a/b):
//! a bad field, description or relationship is dropped while the rest of the bundle loads, and
//! every drop is counted and logged.

use super::*;

#[cfg(test)]
mod absorb_decisions;
#[cfg(test)]
mod assembly_collisions;
#[cfg(test)]
mod dimension_labels;
#[cfg(test)]
mod hidden_name_tests;
#[cfg(test)]
mod line_endings;
#[cfg(test)]
mod metric_local_defects;
#[cfg(test)]
mod metric_named_for_time_bucket;
#[cfg(test)]
mod never_refuse;

/// A field `DataHub` cannot carry as a usable identifier is dropped; the rest of the dataset loads
/// (`github.com/telekom/sutura#2138` part a, owner's finest-grain requirement).
#[test]
fn a_dataset_with_one_bad_field_keeps_its_good_fields() {
    // `bad"col`, not `bad\"col` - `ColumnName` admits a space, so a space-named field does not
    // belong in this fixture; a quote is still refused, because it would let the quoted identifier
    // the generator wraps it in stop being one.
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
        "the quoted-identifier-breaking field is dropped, the usable one is kept"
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

/// `offenders(limit)` truncates rather than naming every skip - the "bounded offender list"
/// `github.com/telekom/sutura#2138` part b asks for. With every skip sharing one reason, the
/// retention bound is [`crate::OFFENDERS_PER_REASON`] (per `github.com/telekom/sutura#2152`
/// part b, each reason gets its own slice rather than one shared, encounter-order queue).
#[test]
fn offenders_is_bounded_by_the_default_limit() {
    let bad_columns: Vec<String> = (0..crate::OFFENDERS_PER_REASON + 25)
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
    assert_eq!(report.len(), crate::OFFENDERS_PER_REASON + 25, "every bad column is counted");
    assert_eq!(
        report.offenders(crate::OFFENDERS_PER_REASON + 25).len(),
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
    let bad_columns: Vec<String> = (0..crate::OFFENDERS_PER_REASON + 25)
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
        crate::OFFENDERS_PER_REASON + 25,
        "the exact total is still unbounded"
    );
    assert_eq!(
        report.counts(),
        std::collections::BTreeMap::from([("invalid_column", crate::OFFENDERS_PER_REASON + 25)]),
        "the per-reason tally stays exact too"
    );
    assert_eq!(
        report.skips().len(),
        crate::OFFENDERS_PER_REASON,
        "skips() exposes only the retained examples, bounded per reason - storage is bounded, not just the offenders() view of it"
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
        Some(&instance_source),
        "the model binds to the instance's own source"
    );
    assert_eq!(
        model.table().to_string(),
        "acme.sales.orders",
        "only the instance segment is removed, not the table qualification"
    );
    assert_eq!(
        model.name(),
        &ModelName::parse("bigquery__warehouse1__acme__sales__orders").expect("a test model name is a name"),
        "the instance token is kept in the model name, not just stripped from the table path (#2146)"
    );
}

#[test]
fn opted_in_bigquery_databases_bind_exact_ids_and_leave_others_discovery_only() {
    let rows = [
        "project_a.shared.orders",
        "project_b.shared.orders",
        "prod.project_c.shared.orders",
        "test.project_c.shared.orders",
    ]
    .into_iter()
    .map(|table| dataset(table, &["amount"], "orders"))
    .collect();
    let bound = SourceName::parse("bound").expect("source name parses");
    let pinned = over(Snapshot::new(rows, Vec::new(), Vec::new()))
        .with_metadata_only(true)
        .with_database_sources(&BTreeMap::from([
            (
                sutura_domain::catalog::BigQueryDatabaseId::parse("project_a.shared").expect("database id parses"),
                bound.clone(),
            ),
            (
                sutura_domain::catalog::BigQueryDatabaseId::parse("prod.project_c.shared").expect("database id parses"),
                bound.clone(),
            ),
        ]))
        .load()
        .expect("the mixed discovery catalog loads");
    let models = pinned.definitions().models();
    let table = |path| sutura_domain::model::QualifiedTable::parse(path).expect("table path parses");
    assert_eq!(
        models
            .values()
            .find(|model| model.table().as_qualified() == Some(&table("project_a.shared.orders")))
            .expect("mapped model is present")
            .source(),
        Some(&bound)
    );
    for raw in ["project_b.shared.orders", "test.project_c.shared.orders"] {
        let discovery = models
            .values()
            .find(|model| model.table().to_string() == raw)
            .expect("an unmapped database keeps the complete dataset name");
        assert!(
            discovery.source().is_none(),
            "unmapped datasets never use the platform default"
        );
        assert!(discovery.table().as_qualified().is_none(), "discovery paths cannot enter SQL");
    }
    assert!(
        models.values().any(|model| {
            model.table().as_qualified() == Some(&table("project_c.shared.orders")) && model.source() == Some(&bound)
        }),
        "an explicitly mapped instance-qualified database resolves to its source"
    );
    assert_eq!(
        models.values().filter(|model| model.source().is_some()).count(),
        2,
        "the catalog-wide BigQuery source is not opened for the unmapped database"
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

#[test]
fn discovery_only_metrics_keep_their_declared_fields_without_a_sql_table() {
    let catalog = over(corpus()).with_metadata_only(true);
    let pinned = catalog
        .load()
        .expect("the discovery metric and its relationship are retained");
    assert_eq!(pinned.definitions().metrics().len(), 1);
    assert_eq!(pinned.definitions().relationships().len(), 1);
    assert_eq!(pinned.definitions().models().len(), 2);
    for model in pinned.definitions().models().values() {
        assert!(model.source().is_none());
        assert!(model.table().as_qualified().is_none());
    }
}

#[test]
fn metadata_only_reports_fields_beyond_its_own_display_limit() {
    let long = "x".repeat(75);
    let oversize = "x".repeat(301);
    let snapshot = Snapshot::new(
        vec![dataset("fct_order", &["id", &long, &oversize], "Discovery orders.")],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot.clone()).with_metadata_only(true);
    catalog.load().expect("the valid fields keep the discovered model");
    let report = catalog.last_report().expect("an oversize field is reported");
    assert_eq!(report.counts().get("invalid_column"), Some(&1));
    assert!(
        over(snapshot).with_metadata_only(true).with_strict(true).load().is_err(),
        "strict discovery refuses a field beyond the display bound"
    );
}

#[test]
fn metadata_only_reports_an_invalid_column_description() {
    let opaque = format!("{}-nested/field", "a".repeat(80));
    let snapshot = Snapshot::new(
        vec![dataset("fct_order", &[&opaque], "Discovery orders.").with_column_metadata([(
            opaque.clone(),
            crate::document::ColumnMetadata::new(None, Some(format!("Kunden{}nummer", '\u{0085}'))),
        )])],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot).with_metadata_only(true);
    let pinned = catalog.load().expect("the model and column remain available for discovery");
    let model = pinned.definitions().models().values().next().expect("the dataset is a model");
    let column = model.metadata_columns().first().expect("the discovery column remains");
    assert_eq!(column.name().as_str(), opaque);
    assert!(column.description().is_none());

    let report = catalog.last_report().expect("the refused description is reported");
    assert_eq!(report.counts().get("invalid_column_description"), Some(&1));
    let skip = &report.skips()[0];
    assert_eq!(skip.reason().code(), "invalid_column_description");
    assert_eq!(skip.element().map(crate::ElementPath::as_str), Some(opaque.as_str()));
    assert!(!format!("{skip}").contains('\u{0085}'));
}
