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
        Some((*first).to_owned()),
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
    names
}

macro_rules! search_cell {
    ($name:ident, $kind:ident, $adapter:ty) => {
        mod $name {
            #[test]
            fn pages_loaded_catalog_search() {
                let names = super::loaded_catalog_pages::<$adapter>();
                let kind = <$adapter as super::CatalogUnderTest>::NAME;
                assert_eq!(names, super::expected_models(kind));
                super::settings(kind).bind(|| insta::assert_snapshot!("catalog_search", names.join("\n")));
            }
        }
    };
}

registered!(catalogs: search_cell);
