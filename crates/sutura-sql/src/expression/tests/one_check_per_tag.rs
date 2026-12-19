//! Dialects that resolve to one authored fragment share its check, and each keeps its own text.

use super::super::compile;
use super::{authored, columns, table};
use crate::dialect::{ALL, Dialect};

#[test]
fn a_dialect_override_renders_its_own_fragment_and_the_rest_the_portable_one() {
    let compiled = compile(
        &authored(&[("portable", "SUM(mrr_eur)"), ("duckdb", "SUM(churned)")]),
        &table(),
        &columns(),
    )
    .expect("both fragments compile");
    for dialect in ALL.iter().copied() {
        let rendering = compiled.for_dialect(dialect).expect("every dialect resolved");
        let (authored_for, column) = if dialect == Dialect::DuckDb {
            ("duckdb", "churned")
        } else {
            ("portable", "mrr_eur")
        };
        assert_eq!(rendering.authored_for().as_str(), authored_for, "{dialect}");
        assert!(rendering.sql().contains(column), "{dialect}: {}", rendering.sql());
    }
}
