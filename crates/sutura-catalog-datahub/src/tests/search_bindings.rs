use super::{BTreeMap, DataHubCatalog, SemanticCatalog as _, Snapshot, Stub, dataset, name, version};
use crate::document::DatasetUrn;

#[test]
fn search_freezes_only_the_accepted_native_urn_for_a_discovery_model() {
    let prod = "urn:li:dataset:(urn:li:dataPlatform:bigquery,orders,PROD)";
    let dev = "urn:li:dataset:(urn:li:dataPlatform:bigquery,orders,DEV)";
    let snapshot = Snapshot::new(
        vec![
            dataset("orders", &["id"], "Visible orders").with_urn(DatasetUrn::parse(prod).expect("valid PROD URN")),
            dataset("orders", &["id"], "Excluded orders").with_urn(DatasetUrn::parse(dev).expect("valid DEV URN")),
        ],
        Vec::new(),
        Vec::new(),
    );
    let catalog = DataHubCatalog::new(name(), version(), BTreeMap::new(), Stub(snapshot))
        .with_metadata_only(true)
        .with_scope_filters(vec![String::from("PROD")], Vec::new(), Vec::new(), Vec::new())
        .expect("valid environment scope");
    let pinned = catalog.load().expect("only the in-scope model loads");
    let loaded = catalog
        .loaded_search
        .read()
        .clone()
        .expect("a successful load freezes search identities");
    assert_eq!(loaded.keys().map(String::as_str).collect::<Vec<_>>(), [prod]);
    let hit = loaded.get(prod).expect("the loaded model retains its exact URN");
    let model = pinned
        .definitions()
        .model(&hit.name)
        .expect("the frozen name refers to the same catalog");
    assert!(model.table().as_metadata_only_name().is_some());
    assert_eq!(hit.summary, "Visible orders");
}
