//! One object type named by two tables of a plan, as two metrics on one model are, resolves.

use sutura_domain::identity::Secret;

use super::{AIRCRAFT, Answer, deadline, ids, source, table};
use crate::Whose;
use crate::resolve::references;

#[test]
fn one_object_type_named_twice_resolves_to_one_resource_id() {
    let (warehouse, _, _) = source(vec![ids(&[("a.b_c", AIRCRAFT)])]);
    let model = table("a.b_c");
    let (rids, names) = references::<Answer>(
        warehouse.directory.as_ref(),
        &warehouse.exclusions,
        Whose::Question,
        &[&model, &model],
        &Secret::new("caller-a"),
        deadline(),
    )
    .expect("the same object type under one local name resolves");
    assert_eq!(
        rids.get(model.name()).map(sutura_domain::model::ResourceId::as_str),
        Some(AIRCRAFT)
    );
    assert_eq!(names.len(), 2);
}
