//! Two object types that share one local table name are refused, as a statement renders one RID per name.

use sutura_domain::identity::Secret;

use super::{AIRCRAFT, AIRPORT, Answer, deadline, ids, source, table};
use crate::Whose;
use crate::resolve::references;

#[test]
fn two_object_types_that_share_one_local_table_name_are_refused() {
    let (warehouse, _, _) = source(vec![ids(&[("a.b_c", AIRCRAFT), ("a_b.c", AIRPORT)])]);
    let (first, second) = (table("a.b_c"), table("a_b.c"));
    let refused = references::<Answer>(
        warehouse.directory.as_ref(),
        &warehouse.exclusions,
        Whose::Question,
        &[&first, &second],
        &Secret::new("caller-a"),
        deadline(),
    );
    let shown = format!(
        "{:?}",
        refused.expect_err("two object types under one local name are refused")
    );
    assert!(shown.starts_with("SharedLocalName"), "{shown}");
    assert!(shown.contains("a_b_c"), "{shown}");
}
