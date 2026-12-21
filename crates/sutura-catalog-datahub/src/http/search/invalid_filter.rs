use crate::{
    DataHubSearchProvider,
    http::{Endpoint, HttpAspectReader, ReadBounds},
};
use std::collections::BTreeMap;
use sutura_domain::catalog::{CatalogSearch as _, CatalogSearchFilter, CatalogSearchRequest};
use sutura_domain::model::ModelName;

#[test]
fn unknown_visible_platform_is_an_invalid_filter_refusal() {
    let reader = HttpAspectReader::new(
        Endpoint::parse("http://127.0.0.1:8080").unwrap(),
        "metric-property".into(),
        sutura_domain::identity::Secret::new("token"),
        ReadBounds::parse(5, 0x0001_0000).unwrap(),
        None,
    );
    let provider = DataHubSearchProvider::from_loaded(reader, std::sync::Arc::new(BTreeMap::new()));
    let request = CatalogSearchRequest::new(
        None,
        CatalogSearchFilter::new(None, Some("oracle".into()), None, None),
        10,
        None,
        vec![ModelName::parse("orders").unwrap()],
    )
    .unwrap();
    assert_eq!(
        provider.refusal(&request),
        Some(sutura_domain::catalog::CatalogSearchRefusal::InvalidFilter {
            field: "platform",
            allowed_values: Vec::new(),
        })
    );
}
