//! Two object types that share one local table name are refused, as a statement renders one RID per name.

use sutura_domain::identity::Secret;
use sutura_domain::warehouse::Warehouse as _;

use super::{AIRCRAFT, AIRPORT, Answer, deadline, ids, source, table};
use crate::Whose;
use crate::resolve::references;

#[test]
fn two_object_types_that_share_one_local_table_name_are_refused() {
    let (warehouse, _, listing) = source(vec![ids(&[("a.b_c", AIRCRAFT), ("a_b.c", AIRPORT)])]);
    let (first, second) = (table("a.b_c"), table("a_b.c"));
    let refused = references::<Answer>(
        warehouse.directory.as_ref(),
        &warehouse.exclusions,
        Whose::Question,
        &[&first, &second],
        &Secret::new("caller-a"),
        deadline(),
    );
    assert!(
        matches!(&refused, Err(error) if format!("{error:?}").starts_with("SharedLocalName")),
        "{refused:?}"
    );
    let error = refused.expect_err("two object types under one local name are refused");
    assert!(format!("{error:?}").contains("a_b_c"), "{error:?}");
    assert!(
        !warehouse.source_refused(&error),
        "a plan that names two object types under one name is not the refusal a hidden type gets"
    );
    assert!(listing.tokens.lock().is_empty(), "the plan was refused after a list read");
}
