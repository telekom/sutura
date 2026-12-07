#![cfg(test)]

use super::*;

#[test]
fn a_bound_bigquery_catalog_keeps_long_table_and_column_names() {
    let table = "fct_customer_lifetime_value_after_discounts_and_returns_by_reporting_month";
    let column = "customer_lifetime_value_after_discounts_and_returns_in_reporting_currency";
    let snapshot = Snapshot::new(
        vec![dataset(table, &[column], "Long but valid names.")],
        Vec::new(),
        Vec::new(),
    );
    let dialects = std::collections::BTreeMap::from([(name(), sutura_domain::model::IdentifierDialect::BigQuery)]);
    let catalog = over(snapshot).with_source_identifier_dialects(&dialects);
    let pinned = catalog.load().expect("BigQuery's documented identifier bounds are accepted");
    let model = pinned
        .definitions()
        .models()
        .values()
        .next()
        .expect("the long table is retained as a model");
    assert_eq!(
        model
            .table()
            .as_qualified()
            .expect("a bound model has a SQL table")
            .name()
            .as_str(),
        table
    );
    assert!(model.columns().any(|entry| entry.name().as_str() == column));
    assert!(catalog.last_report().is_none_or(|report| report.is_empty()));

    let postgres_dialects = std::collections::BTreeMap::from([(name(), sutura_domain::model::IdentifierDialect::Postgres)]);
    let postgres = over(Snapshot::new(
        vec![dataset(table, &[column], "Long but valid names.")],
        Vec::new(),
        Vec::new(),
    ))
    .with_source_identifier_dialects(&postgres_dialects);
    assert!(
        postgres
            .load()
            .expect("overlong rows degrade")
            .definitions()
            .models()
            .is_empty()
    );
    assert_eq!(
        postgres
            .last_report()
            .expect("the PostgreSQL limit records the rejected table")
            .counts()["invalid_table_path"],
        1
    );

    // The catalog's default stays conservative when no bound dialect reaches this adapter.
    let conservative = over(Snapshot::new(
        vec![dataset(table, &[column], "Long but valid names.")],
        Vec::new(),
        Vec::new(),
    ));
    assert!(
        conservative
            .load()
            .expect("invalid rows degrade")
            .definitions()
            .models()
            .is_empty()
    );
    assert_eq!(
        conservative
            .last_report()
            .expect("the conservative binding records the rejected names")
            .counts()["invalid_table_path"],
        1
    );
}
