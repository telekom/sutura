//! A table written as a RID is checked against the exclusions its asking caller's own read lists.

use sutura_domain::model::QualifiedTable;

use super::{AIRCRAFT, FoundryError, Reference, SYSTEM, caller, deadline, ids, probe, rid, source};

#[test]
fn a_lookup_by_resource_id_is_answered_under_the_asking_callers_token() {
    let mut narrower = ids(&[("Aircraft", AIRCRAFT)]);
    narrower.2.insert(rid(SYSTEM));
    let (warehouse, statements, listing) = source(vec![ids(&[("Aircraft", AIRCRAFT)]), narrower]);
    probe(&warehouse, "Aircraft", "caller-a").expect("a listed object type resolves");
    let by_rid = warehouse.parse_object(
        &QualifiedTable::resource(rid(SYSTEM)),
        Reference::Resolved,
        &caller("caller-b"),
        deadline(),
    );
    assert!(matches!(by_rid, Err(FoundryError::ExcludedObjectType { .. })), "{by_rid:?}");
    assert_eq!(
        *listing.tokens.lock(),
        ["caller-a", "caller-b"],
        "the held map answered a RID"
    );
    assert_eq!(statements.sent.lock().len(), 1, "an excluded type reached Foundry");
}
