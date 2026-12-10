use super::Tool;

#[test]
fn search_catalog_describes_the_data_contract_mapping_requirement() {
    let summary = Tool::SearchCatalog.summary();
    assert!(summary.contains("DataHub DataContract searches require the data_contract_property catalog setting."));
}
