//! A document sutura cannot read is reported as a bad document, not as a model that is not loaded.

use super::*;

#[test]
fn a_dataset_extension_that_is_not_json_is_reported_as_a_bad_document() {
    let mut malformed = model("contract-1", vec![]);
    malformed["datasets"][0]["custom_extensions"][0]["data"] = json!("{not json");
    let (catalog, server) = listed(vec![malformed, model("contract-1", vec![good("kept")])]);
    assert_eq!(metric_names(&catalog), ["kept"]);
    let status = catalog.load_status();
    assert_eq!(status.counts().get("ossie_document"), Some(&1));
    assert_eq!(status.counts().get("ossie_model_not_loaded"), None);
    server.finish();
}

#[test]
fn a_document_that_is_not_an_object_is_reported_as_a_bad_document() {
    let (catalog, server) = listed(vec![json!("not a document"), model("contract-1", vec![good("kept")])]);
    assert_eq!(metric_names(&catalog), ["kept"]);
    let status = catalog.load_status();
    assert_eq!(status.counts().get("ossie_document"), Some(&1));
    assert_eq!(status.counts().get("ossie_model_not_loaded"), None);
    server.finish();
}
