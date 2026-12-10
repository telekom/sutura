#![cfg(test)]

use std::time::{Duration, Instant};

use sutura_catalog_datahub::DataHubCatalog;
use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, ReadBounds};
use sutura_domain::catalog::{CatalogSearch as _, CatalogSearchFilter, CatalogSearchRequest};
use sutura_domain::identity::Secret;
use sutura_domain::model::SourceName;
use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};
use sutura_domain::warehouse::deadline::{Budget, Deadline};

use super::tests::{endpoint, pat};

#[test]
#[ignore = "needs `just datahub-acceptance`"]
fn native_search_returns_only_the_loaded_dataset_by_exact_urn() {
    let Some(endpoint) = endpoint() else { return };
    let source = SourceName::parse("local").expect("source name");
    let sources = [(String::from("bigquery"), source.clone())].into();
    let reader = HttpAspectReader::new(
        Endpoint::parse(&format!("http://{endpoint}")).expect("provisioned loopback endpoint"),
        String::from("sutura"),
        Secret::new(pat()),
        ReadBounds::parse(30, 1 << 20).expect("bounded reader"),
        None,
    );
    let catalog = DataHubCatalog::new(
        source,
        DefinitionVersion::parse("search-test").expect("version"),
        sources,
        reader,
    );
    let bundle = catalog.load().expect("the provisioned catalog loads");
    let name = bundle
        .definitions()
        .models()
        .keys()
        .next()
        .expect("the provisioned corpus has a model")
        .clone();
    let provider = catalog.search_provider().expect("successful load enables frozen search");
    let request = CatalogSearchRequest::new(
        Some(name.as_str().to_owned()),
        CatalogSearchFilter::default(),
        10,
        None,
        vec![name.clone()],
    )
    .expect("bounded search request");
    let deadline = Deadline::opened_at(
        Instant::now(),
        Budget::parse(Duration::from_secs(30)).expect("positive budget"),
    );
    let page = provider.search(&request, deadline).expect("native search succeeds");
    assert!(
        page.hits().iter().any(|hit| hit.name() == &name),
        "search returns the exact loaded model"
    );
}
