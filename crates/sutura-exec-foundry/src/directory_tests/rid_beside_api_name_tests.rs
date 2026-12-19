//! A table written as a RID and one named by API name that share a local name are refused.

use sutura_domain::identity::Secret;
use sutura_domain::model::QualifiedTable;

use super::{AIRCRAFT, Answer, deadline, ids, rid, source, table};
use crate::Whose;
use crate::resolve::references;

#[test]
fn a_table_written_as_a_rid_beside_an_api_named_one_of_its_local_name_is_refused() {
    let (warehouse, _, listing) = source(vec![ids(&[("Aircraft", AIRCRAFT)])]);
    let written = QualifiedTable::resource(rid(AIRCRAFT));
    let named = table(written.name().as_str());
    let refused = references::<Answer>(
        warehouse.directory.as_ref(),
        &warehouse.exclusions,
        Whose::Question,
        &[&written, &named],
        &Secret::new("caller-a"),
        deadline(),
    );
    assert!(
        matches!(&refused, Err(error) if format!("{error:?}").starts_with("SharedLocalName")),
        "{refused:?}"
    );
    assert!(listing.tokens.lock().is_empty(), "the plan was refused after a list read");
}
