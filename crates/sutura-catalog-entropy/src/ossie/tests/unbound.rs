//! A dataset that names no model is "not loaded", not a bad document.

use super::*;

#[test]
fn a_dataset_with_no_vendor_extension_is_not_loaded() {
    let mut bare = model("contract-1", vec![]);
    bare["datasets"][0]["custom_extensions"] = json!([]);
    let (catalog, server) = listed(vec![bare, model("contract-1", vec![good("kept")])]);
    assert_eq!(metric_names(&catalog), ["kept"]);
    let status = catalog.load_status();
    assert_eq!(status.counts().get("ossie_model_not_loaded"), Some(&1));
    assert_eq!(status.counts().get("ossie_document"), None);
    server.finish();
}
