//! Search over each registered catalog's loaded metadata. Native HTTP request and live response
//! behavior is covered in the provider crates.

use std::time::{Duration, Instant};

use sutura_catalog_local::search_loaded;
use sutura_domain::catalog::{CatalogSearchFilter, CatalogSearchRequest};
use sutura_domain::model::ModelName;
use sutura_domain::warehouse::deadline::{Budget, Deadline};

use crate::adapters::{CatalogUnderTest, load, registered};
use crate::shared::settings;

fn expected_models(kind: &str) -> &'static [&'static str] {
    match kind {
        "markdown" => &["customers", "daily_usage", "products", "regions", "subscriptions"],
        "datahub" => &["bigquery__customers", "bigquery__orders"],
        "rdbms" | "okf" | "openmetadata" | "wren" => &["customers", "orders"],
        "datacontract" => &["customers", "orders", "products"],
        "cube" => &[
            "dim_customer",
            "dim_product",
            "dim_region",
            "fct_subscription_monthly",
            "fct_usage_daily",
        ],
        "openapi" => &["customer", "region", "subscription"],
        _ => panic!("write the search oracle for {kind}"),
    }
}

fn loaded_catalog_pages<C>() -> Vec<String>
where
    C: CatalogUnderTest,
{
    let bundle = load::<C>();
    let models = bundle.definitions().models();
    let expected = expected_models(C::NAME);
    let visible: Vec<_> = models.keys().cloned().collect();
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("a budget"));
    let mut after = None;
    let mut names = Vec::new();
    for index in 0..expected.len() {
        let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 1, after, visible.clone())
            .expect("valid page request");
        let page = search_loaded(models.values(), &request, deadline).expect("search page");
        assert_eq!(page.hits().len(), 1, "one hit on page {index}");
        assert_eq!(
            page.facets().subtypes().values().sum::<u32>(),
            u32::try_from(expected.len()).expect("fixture size fits")
        );
        assert_eq!(page.complete(), index + 1 == expected.len());
        names.push(page.hits()[0].name().as_str().to_owned());
        after = page.after().map(str::to_owned);
    }
    assert!(after.is_none());

    let first = expected.first().expect("the fixture has a model");
    let scoped = CatalogSearchRequest::new(
        None,
        CatalogSearchFilter::default(),
        1,
        None,
        vec![ModelName::parse(first).expect("valid fixture name")],
    )
    .expect("valid scoped request");
    let page = search_loaded(models.values(), &scoped, deadline).expect("scoped page");
    assert_eq!(page.hits().len(), 1);
    assert_eq!(page.hits()[0].name().as_str(), *first);
    assert_eq!(page.facets().subtypes().values().sum::<u32>(), 1);
    assert!(page.complete());

    let no_match = CatalogSearchRequest::new(
        Some("no fixture contains this exact phrase".to_owned()),
        CatalogSearchFilter::default(),
        1,
        None,
        visible,
    )
    .expect("valid keyword request");
    let page = search_loaded(models.values(), &no_match, deadline).expect("empty keyword page");
    assert_eq!(page.hits(), []);
    assert!(page.facets().subtypes().is_empty());
    assert!(page.complete());
    assert!(page.after().is_none());
    names
}

macro_rules! search_binding {
    ($name:ident, $kind:ident, $adapter:ty) => {
        mod $name {
            pub(super) type Adapter = $adapter;
        }

        const _: fn() = $name;
    };
}

registered!(catalogs: search_binding);

macro_rules! assert_catalog_search {
    ($name:ident) => {{
        let names = loaded_catalog_pages::<$name::Adapter>();
        let kind = <$name::Adapter as CatalogUnderTest>::NAME;
        assert_eq!(names, expected_models(kind));
        settings(kind).bind(|| insta::assert_snapshot!("catalog_search", names.join("\n")));
    }};
}

#[test]
fn markdown() {
    assert_catalog_search!(markdown);
}

#[test]
fn datahub() {
    assert_catalog_search!(datahub);
}

#[test]
fn rdbms() {
    assert_catalog_search!(rdbms);
}

#[test]
fn okf() {
    assert_catalog_search!(okf);
}

#[test]
fn datacontract() {
    assert_catalog_search!(datacontract);
}

#[test]
fn openmetadata() {
    assert_catalog_search!(openmetadata);
}

#[test]
fn cube() {
    assert_catalog_search!(cube);
}

#[test]
fn openapi() {
    assert_catalog_search!(openapi);
}

#[test]
fn wren() {
    assert_catalog_search!(wren);
}
