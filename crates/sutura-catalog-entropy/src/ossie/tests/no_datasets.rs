//! A document that declares no dataset names no model, so it is "not loaded", not a bad document.

use super::*;

#[test]
fn a_document_with_no_datasets_is_not_loaded() {
    let mut empty = model("contract-1", vec![]);
    empty["datasets"] = json!([]);
    let (catalog, server) = listed(vec![empty, model("contract-1", vec![good("kept")])]);
    assert_eq!(metric_names(&catalog), ["kept"]);
    let status = catalog.load_status();
    assert_eq!(status.counts().get("ossie_model_not_loaded"), Some(&1));
    assert_eq!(status.counts().get("ossie_document"), None);
    server.finish();
}
