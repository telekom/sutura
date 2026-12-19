//! A `Numbered` statement binds `plan.params()` as it stands; a positional one lists a guard's
//! value once per place it renders, over a guard of three predicates joined in declaration order.

use sutura_domain::warehouse::ParamValue;

use super::guarded_plan::plan;
use crate::dialect::{Dialect, PlaceholderStyle};
use crate::generate::generate;

#[test]
fn only_a_positional_dialect_lists_a_guard_value_once_per_embedding() {
    let plan = plan();
    let by_index = plan.params().to_vec();
    let text = |raw: &str| ParamValue::Text(raw.into());
    let by_occurrence = vec![
        text("emea"),
        text("open"),
        text("gold"),
        text("emea"),
        text("open"),
        text("gold"),
        text("apac"),
        by_index[4].clone(),
        by_index[5].clone(),
    ];
    for dialect in [Dialect::DuckDb, Dialect::BigQuery, Dialect::Postgres, Dialect::Oracle] {
        let query = generate(&plan, dialect).unwrap_or_else(|cause| panic!("{dialect} renders: {cause}"));
        let expected = match dialect.placeholder_style() {
            PlaceholderStyle::Numbered => &by_index,
            PlaceholderStyle::Question | PlaceholderStyle::Colon => &by_occurrence,
        };
        assert_eq!(query.params(), expected.as_slice(), "{dialect}: {}", query.sql());
        if dialect == Dialect::DuckDb {
            assert!(
                query
                    .sql()
                    .contains(r#""region" = ? AND "orders"."status" = ? AND "orders"."tier" = ?"#),
                "{}",
                query.sql()
            );
        }
    }
}
