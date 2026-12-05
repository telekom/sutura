use std::num::NonZeroU64;

use super::{Assembly, Row};
use crate::DictionaryBounds;

fn bounds(rows: u64, bytes: u64) -> DictionaryBounds {
    DictionaryBounds::new(
        NonZeroU64::new(rows).expect("a nonzero test bound"),
        NonZeroU64::new(bytes).expect("a nonzero test bound"),
    )
}

fn row(table: &str, column: &str, key: bool) -> Row {
    Row {
        environment: Some(String::from("prod")),
        schema_name: Some(String::from("sales")),
        table_name: Some(String::from(table)),
        column_name: Some(String::from(column)),
        is_primary_key: Some(key),
        ..Row::default()
    }
}

#[track_caller]
fn refusal(result: Result<(), crate::RdbmsError>) -> String {
    let error = result.expect_err("the row is refused");
    std::error::Error::source(&error).map_or_else(String::new, ToString::to_string)
}

#[test]
#[cfg(feature = "live-oracle")]
fn an_assembly_refuses_the_row_that_crosses_either_declared_cap() {
    let mut rows = Assembly::new("prod", bounds(1, 1_000));
    rows.admit(10).expect("the first row is within both caps");
    assert_eq!(
        refusal(rows.admit(10)),
        "the dictionary stream reached the declared maximum of 1 rows"
    );

    let mut bytes = Assembly::new("prod", bounds(10, 25));
    bytes.admit(20).expect("20 of 25 bytes is within the cap");
    assert_eq!(
        refusal(bytes.admit(6)),
        "the dictionary stream reached the declared maximum of 25 bytes"
    );
}

#[test]
fn an_assembly_refuses_a_row_that_breaks_the_views_contract() {
    let mut other = row("orders", "id", true);
    other.environment = Some(String::from("staging"));
    let mut unkeyed = row("orders", "id", true);
    unkeyed.is_primary_key = None;
    let mut renamed = row("orders", "total", false);
    renamed.model_name = Some(String::from("sales_orders"));
    let mut redescribed = row("orders", "total", false);
    redescribed.table_description = Some(String::from("another story"));
    let mut unplaced = row("orders", "total", false);
    unplaced.schema_name = None;
    let mut untabled = row("orders", "total", false);
    untabled.table_name = Some(String::new());
    for (bad, words) in [
        (other, "environment did not match"),
        (unkeyed, "no primary-key evidence"),
        (row("orders", "id", false), "repeated column id"),
        (renamed, "disagree about one table's model"),
        (redescribed, "disagree about one table's model or description"),
        (unplaced, "no schema and table identity"),
        (untabled, "no schema and table identity"),
    ] {
        let mut assembly = Assembly::new("prod", bounds(10, 1_000));
        assembly
            .push(row("orders", "id", true))
            .expect("the first row is well-formed");
        let refused = refusal(assembly.push(bad));
        assert!(refused.contains(words), "expected `{words}` in: {refused}");
    }
}

#[test]
fn an_assembly_gathers_rows_into_keyed_tables() {
    let mut assembly = Assembly::new("prod", bounds(10, 1_000));
    for (table, column, key) in [("orders", "id", true), ("orders", "total", false), ("customers", "id", true)] {
        assembly.push(row(table, column, key)).expect("a well-formed row");
    }
    let dictionary = assembly.finish();
    let orders = dictionary
        .tables()
        .iter()
        .find(|table| table.model() == "orders")
        .expect("orders is read");
    assert_eq!(orders.columns(), ["id", "total"]);
    assert_eq!(orders.primary_key(), ["id"]);
    assert_eq!(dictionary.tables().len(), 2);
    assert_eq!(dictionary.relationships().len(), 0, "no foreign keys are read");
}

#[test]
#[cfg(feature = "live-oracle")]
fn a_rows_decoded_length_counts_its_text_and_is_never_zero() {
    assert_eq!(Row::default().decoded_len(), 1);
    assert_eq!(
        row("orders", "id", true).decoded_len(),
        18,
        "prod + sales + orders + id, plus one"
    );
}

use crate::postgres_reader::{InvalidReaderConfig, RowPredicate};

#[test]
fn a_predicate_naming_a_typo_of_a_real_documentation_column_is_refused() {
    let predicate = RowPredicate::IsNull(String::from("column_nmae"));
    assert_eq!(
        super::checked_bounds("documentation", &predicate, None, None),
        Err(InvalidReaderConfig::UnknownPredicateColumn {
            column: String::from("column_nmae")
        }),
        "a syntactically valid but absent column is a config-load refusal, not a failed first query"
    );
}

#[test]
fn a_predicate_naming_a_real_documentation_column_is_accepted() {
    let predicate = RowPredicate::IsNull(String::from("column_name"));
    super::checked_bounds("documentation", &predicate, None, None).unwrap();
}

#[test]
fn a_predicate_column_that_looks_like_an_expression_is_refused_on_syntax_before_membership() {
    let predicate = RowPredicate::IsNull(String::from("deleted_at IS NULL OR 1=1"));
    assert_eq!(
        super::checked_bounds("documentation", &predicate, None, None),
        Err(InvalidReaderConfig::PredicateColumn),
        "spaces and operators are never a bare identifier, refused before any membership check"
    );
}
