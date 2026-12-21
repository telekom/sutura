//! The identity notice in the published API description says what startup says about the same
//! limit, and names no mechanism the configuration no longer has.

use sutura_config::InboundIdentity;

use crate::openapi::document_json;

/// The sources startup lists as able to run a question as the caller at the source.
const AT_SOURCE: &str = "ClickHouse, Cube, Node, Foundry and Oracle";

/// The limit both texts carry beside that list.
const AT_SOURCE_LIMIT: &str = "no served run has yet shown any of them";

#[test]
fn the_notice_names_no_account_map_and_lists_the_sources_startup_lists() {
    let rendered = document_json(true).expect("the document serializes");
    assert!(!rendered.contains("account map"), "the description names a removed mechanism");
    assert!(
        rendered.contains("workload identity pool"),
        "the description lost the BigQuery path"
    );
    assert!(
        InboundIdentity::what_it_does_not_do().contains(AT_SOURCE),
        "startup no longer says it"
    );
    assert!(rendered.contains(AT_SOURCE), "the description does not say it");
    assert!(
        InboundIdentity::what_it_does_not_do().contains(AT_SOURCE_LIMIT),
        "startup lists the sources without the limit"
    );
    assert!(
        rendered.contains(AT_SOURCE_LIMIT),
        "the description lists the sources without the limit"
    );
}
