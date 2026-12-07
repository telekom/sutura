#![cfg(test)]

use super::{IdentifierDialect, QualifiedTable};

#[test]
fn dialect_qualified_paths_enforce_source_specific_table_bounds() {
    let long_table = format!("fct_{}", "x".repeat(70));
    QualifiedTable::parse(&long_table).expect_err("ordinary parsing stays conservative");
    assert_eq!(
        QualifiedTable::parse_for_dialect(&long_table, IdentifierDialect::BigQuery)
            .expect("BigQuery admits the longer table part")
            .name()
            .as_str(),
        long_table
    );
    QualifiedTable::parse_for_dialect(&long_table, IdentifierDialect::Postgres)
        .expect_err("PostgreSQL retains its 63-byte limit");
    drop(QualifiedTable::parse_for_dialect("t".repeat(1024), IdentifierDialect::BigQuery).expect("1024 is in bound"));
    QualifiedTable::parse_for_dialect("t".repeat(1025), IdentifierDialect::BigQuery).expect_err("1025 exceeds bound");
    drop(QualifiedTable::parse_for_dialect("t".repeat(128), IdentifierDialect::Oracle).expect("128 is in bound"));
    QualifiedTable::parse_for_dialect("t".repeat(129), IdentifierDialect::Oracle).expect_err("129 exceeds bound");
}
