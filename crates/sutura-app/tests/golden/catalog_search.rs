//! Search over each registered catalog's loaded metadata. Native HTTP request and live response
//! behavior is covered in the provider crates.

use std::time::{Duration, Instant};

use sutura_catalog_local::search_loaded;
use sutura_domain::catalog::{
    CatalogSearchFacet, CatalogSearchFilter, CatalogSearchRequest, CatalogSearchSubtype, Column, ColumnLineage, Description,
    IncidentCount, IncidentKind, Lineage, LineageField, Model, ModelFacets, UpstreamModel,
};
use sutura_domain::model::{
    ColumnName, MetadataColumn, MetadataColumnName, MetadataName, ModelName, ModelTable, SourceName, TableName,
};
use sutura_domain::warehouse::deadline::{Budget, Deadline};

use crate::adapters::{CatalogUnderTest, load, registered};
use crate::shared::settings;

fn discovery_fixture() -> Vec<Model> {
    let search_column = MetadataColumnName::parse("search_column_name").expect("valid metadata column");
    let view = Model::discovery_only(
        ModelName::parse("search_fixture").expect("valid model name"),
        ModelTable::MetadataOnly {
            name: TableName::parse("search_fixture").expect("valid table name"),
            dataset_name: MetadataName::parse("fixture.search_fixture").expect("valid metadata name"),
            metadata_columns: vec![
                MetadataColumn::new(
                    search_column.clone(),
                    Some(String::from("search_column_description")),
                    vec![String::from("search_column_tag")],
                )
                .with_terms(vec![String::from("search_column_glossary")]),
            ],
        },
        Vec::<sutura_domain::catalog::Column>::new(),
        sutura_domain::catalog::Description::parse("search_model_description").expect("valid description"),
    )
    .with_tags([String::from("search_model_tag")])
    .with_discovery_annotations([String::from("search_model_glossary")], [String::from("search_model_owner")])
    .with_facets(
        ModelFacets::default()
            .with_domains(vec![String::from("search_model_domain")])
            .with_active_incidents(vec![IncidentCount::new(IncidentKind::Freshness, 1)]),
    )
    .with_lineage(
        Lineage::new(
            vec![UpstreamModel::new(
                ModelName::parse("plain_table").expect("valid upstream name"),
                sutura_domain::catalog::LineageKind::View,
            )],
            vec![ColumnLineage::new(
                vec![search_column],
                vec![LineageField::new(
                    ModelName::parse("plain_table").expect("valid upstream name"),
                    MetadataColumnName::parse("id").expect("valid upstream column"),
                )],
                None,
            )],
        ),
        sutura_domain::catalog::Siblings::default(),
    )
    .with_view_facets(
        sutura_domain::catalog::ViewFacets::default()
            .with_subtypes([String::from("View")])
            .with_view(sutura_domain::catalog::ViewFacet::new(
                Some(String::from("search_view_definition")),
                false,
                None,
            )),
    );
    let table = Model::new(
        ModelName::parse("plain_table").expect("valid model name"),
        SourceName::parse("local").expect("valid source name"),
        TableName::parse("plain_table").expect("valid table name"),
        vec![Column::new(
            ColumnName::parse("id").expect("valid column name"),
            None,
            Description::default(),
            None,
        )],
        Description::default(),
    );
    vec![view, table]
}

fn query_names(models: &[Model], query: Option<&str>, filter: CatalogSearchFilter) -> Vec<ModelName> {
    let visible = models.iter().map(|model| model.name().clone()).collect();
    let request =
        CatalogSearchRequest::new(query.map(str::to_owned), filter, 10, None, visible).expect("bounded fixture search request");
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("a budget"));
    let page = search_loaded(models, &request, deadline).expect("fixture search answers");
    assert!(page.complete());
    page.hits().iter().map(|hit| hit.name().clone()).collect()
}

#[test]
fn loaded_search_matches_text_sources_and_filters_supported_metadata() {
    let models = discovery_fixture();
    let view_name = ModelName::parse("search_fixture").expect("valid view name");
    let table_name = ModelName::parse("plain_table").expect("valid table name");
    for query in [
        "search_fixture",
        "search_model_description",
        "search_column_name",
        "search_column_description",
        "search_column_tag",
        "search_column_glossary",
        "search_model_tag",
        "search_model_glossary",
        "search_model_owner",
    ] {
        assert_eq!(
            query_names(&models, Some(query), CatalogSearchFilter::default()).as_slice(),
            std::slice::from_ref(&view_name),
            "positive text search for {query}"
        );
    }

    for (facet, expected) in [
        (CatalogSearchFacet::ViewDefinition, vec![view_name.clone()]),
        (CatalogSearchFacet::Lineage, vec![view_name.clone()]),
        (CatalogSearchFacet::ColumnLineage, vec![view_name.clone()]),
        (CatalogSearchFacet::Domain, vec![view_name.clone()]),
        (CatalogSearchFacet::Incident, vec![view_name.clone()]),
        (CatalogSearchFacet::Owner, vec![view_name.clone()]),
        (CatalogSearchFacet::Tag, vec![view_name.clone()]),
        (CatalogSearchFacet::GlossaryTerm, vec![view_name.clone()]),
        (CatalogSearchFacet::DataContract, Vec::new()),
    ] {
        let filter = CatalogSearchFilter::new(None, None, None, Some(facet));
        assert_eq!(query_names(&models, None, filter), expected, "presence facet {facet:?}");
    }

    for (subtype, expected) in [
        (CatalogSearchSubtype::View, vec![view_name]),
        (CatalogSearchSubtype::Table, vec![table_name]),
        (CatalogSearchSubtype::Other, Vec::new()),
        (CatalogSearchSubtype::Topic, Vec::new()),
        (CatalogSearchSubtype::Container, Vec::new()),
        (CatalogSearchSubtype::File, Vec::new()),
    ] {
        let filter = CatalogSearchFilter::new(Some(subtype), None, None, None);
        assert_eq!(query_names(&models, None, filter), expected, "subtype {subtype:?}");
    }
}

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
        "foundry-catalog" => &["Aircraft", "Airport", "Employee", "Flight"],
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
        Some("unmatched_keyword_7q2f".to_owned()),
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

#[test]
fn foundry() {
    assert_catalog_search!(foundry);
}
