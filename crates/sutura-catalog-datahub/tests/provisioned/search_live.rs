#![cfg(test)]

use std::time::{Duration, Instant};

use sutura_catalog_datahub::DataHubCatalog;
use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, ReadBounds};
use sutura_domain::catalog::{
    CatalogSearch as _, CatalogSearchFacet, CatalogSearchFilter, CatalogSearchRequest, StructuredPropertyName,
    StructuredPropertyPolicy,
};
use sutura_domain::identity::Secret;
use sutura_domain::model::SourceName;
use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};
use sutura_domain::warehouse::deadline::{Budget, Deadline};

use super::tests::{agent, endpoint, pat, send};

const METRIC_PROPERTY: &str = "search_fixture_metric_document";
const CONTRACT_PROPERTY: &str = "example.dataset_contract";
const CONTRACT_DISPLAY: &str = "Dataset contract marker";

#[test]
#[ignore = "needs `just datahub-acceptance`"]
fn native_search_filters_on_the_configured_structured_property() {
    let Some(endpoint) = endpoint() else { return };
    let client = agent(false);
    let property_urn = format!("urn:li:structuredProperty:{CONTRACT_PROPERTY}");
    let definition = serde_json::json!([{
        "urn": property_urn,
        "propertyDefinition": { "value": {
            "qualifiedName": CONTRACT_PROPERTY,
            "displayName": CONTRACT_DISPLAY,
            "valueType": "urn:li:dataType:datahub.string",
            "cardinality": "SINGLE",
            "entityTypes": ["urn:li:entityType:datahub.metric", "urn:li:entityType:datahub.dataset"],
            "description": "A deployment-defined marker used by the search acceptance cell.",
        } },
    }]);
    let (status, body) = send(
        &client,
        &format!("http://{endpoint}/openapi/v3/entity/structuredproperty?async=false"),
        Some(&definition),
    );
    assert_eq!(status, 200, "the structured property definition is accepted: {body}");

    let target_urn = seed_dataset(&client, &endpoint, "catalog_search_property_hit", Some(&property_urn));
    let excluded_urn = seed_dataset(&client, &endpoint, "catalog_search_property_miss", None);
    mark_search_facets(&client, &endpoint, &target_urn);

    let source = SourceName::parse("local").expect("source name");
    let reader = HttpAspectReader::new(
        Endpoint::parse(&format!("http://{endpoint}")).expect("provisioned endpoint"),
        METRIC_PROPERTY.into(),
        Secret::new(pat()),
        ReadBounds::parse(30, 1 << 20).expect("bounded reader"),
        None,
    )
    .with_data_contract_property(StructuredPropertyName::parse(CONTRACT_PROPERTY).expect("valid property name"))
    .with_structured_properties(Some(StructuredPropertyPolicy::default()));
    let catalog = DataHubCatalog::new(
        source,
        DefinitionVersion::parse("search-test").expect("version"),
        std::collections::BTreeMap::new(),
        reader,
    )
    .with_metadata_only(true);
    let mut names = None;
    let mut readiness = (false, false, false, false, false, false);
    for _ in 0..30 {
        let bundle = catalog.load().expect("the provisioned catalog loads");
        let target = bundle.definitions().models().values().find(|model| {
            model
                .metadata_name()
                .is_some_and(|name| name.as_str() == "catalog_search_property_hit")
        });
        let excluded = bundle.definitions().models().values().find(|model| {
            model
                .metadata_name()
                .is_some_and(|name| name.as_str() == "catalog_search_property_miss")
        });
        if let (Some(target), Some(excluded)) = (target, excluded) {
            assert!(target.source().is_none() && excluded.source().is_none());
            let has_contract = |model: &sutura_domain::catalog::Model| {
                model
                    .structured_properties()
                    .iter()
                    .any(|property| matches!(property.name().as_str(), CONTRACT_DISPLAY | CONTRACT_PROPERTY))
            };
            readiness = (
                has_contract(target),
                !has_contract(excluded),
                target.tags().next().is_some(),
                !target.terms().is_empty(),
                excluded.tags().next().is_none(),
                excluded.terms().is_empty(),
            );
            if readiness == (true, true, true, true, true, true) {
                names = Some((target.name().clone(), excluded.name().clone()));
                break;
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let Some((target, excluded)) = names else {
        panic!("seeded datasets and their loaded contract/tag/term aspects did not become ready: {readiness:?}");
    };
    assert_ne!(target_urn, excluded_urn);
    let visible = vec![target.clone(), excluded.clone()];
    let provider = catalog.search_provider().expect("successful load enables frozen search");
    assert_presence_facets(&provider, &visible, &target, &excluded);
    let unfiltered = CatalogSearchRequest::new(
        Some("search_marker".into()),
        CatalogSearchFilter::default(),
        10,
        None,
        visible.clone(),
    )
    .expect("bounded search request");
    let mut both_searchable = false;
    for _ in 0..30 {
        let page = provider
            .search(
                &unfiltered,
                Deadline::opened_at(
                    Instant::now(),
                    Budget::parse(Duration::from_secs(5)).expect("positive budget"),
                ),
            )
            .expect("native marker search succeeds");
        if page.hits().iter().any(|hit| hit.name() == &target) && page.hits().iter().any(|hit| hit.name() == &excluded) {
            both_searchable = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(
        both_searchable,
        "both controls match the same indexed marker without the contract filter"
    );

    let filter = CatalogSearchFilter::new(None, None, None, Some(CatalogSearchFacet::DataContract));
    let mut matched_contract = false;
    for _ in 0..30 {
        let mut after = None;
        let mut names = Vec::new();
        let mut contract_count = 0;
        let mut complete = false;
        for _ in 0..10 {
            let request = CatalogSearchRequest::new(
                Some("search_marker".into()),
                filter.clone(),
                1,
                after.clone(),
                visible.clone(),
            )
            .expect("bounded search request");
            let page = provider
                .search(
                    &request,
                    Deadline::opened_at(
                        Instant::now(),
                        Budget::parse(Duration::from_secs(5)).expect("positive budget"),
                    ),
                )
                .expect("native structured-property filter succeeds");
            assert!(
                !page.hits().iter().any(|hit| hit.name() == &excluded),
                "the searchable unmarked control is excluded"
            );
            names.extend(page.hits().iter().map(|hit| hit.name().clone()));
            contract_count += page
                .facets()
                .has()
                .get(&CatalogSearchFacet::DataContract)
                .copied()
                .unwrap_or(0);
            if page.complete() {
                complete = true;
                break;
            }
            after = Some(page.after().expect("an incomplete page has a cursor").to_owned());
        }
        if complete && names == [target.clone()] && contract_count == 1 {
            matched_contract = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(
        matched_contract,
        "exhaustion returns only the marked dataset and its scoped data-contract count is one"
    );
}

fn mark_search_facets(client: &ureq::Agent, endpoint: &str, urn: &str) {
    const TAG: &str = "urn:li:tag:catalog_search_presence_marker";
    const TERM: &str = "urn:li:glossaryTerm:CatalogSearchPresenceMarker";
    let body = serde_json::json!([{
        "urn": urn,
        "globalTags": {"value": {"tags": [{"tag": TAG}]}},
        "glossaryTerms": {"value": {"terms": [{"urn": TERM}],
            "auditStamp": {"time": 0, "actor": "urn:li:corpuser:datahub"}}},
    }]);
    let (status, response) = send(
        client,
        &format!("http://{endpoint}/openapi/v3/entity/dataset?async=false"),
        Some(&body),
    );
    assert_eq!(status, 200, "the presence fixture aspects are accepted: {response}");
}

fn assert_presence_facets(
    provider: &sutura_catalog_datahub::DataHubSearchProvider<HttpAspectReader>,
    visible: &[sutura_domain::model::ModelName],
    target: &sutura_domain::model::ModelName,
    excluded: &sutura_domain::model::ModelName,
) {
    for facet in [CatalogSearchFacet::Tag, CatalogSearchFacet::GlossaryTerm] {
        let request = CatalogSearchRequest::new(
            None,
            CatalogSearchFilter::new(None, None, None, Some(facet)),
            10,
            None,
            visible.to_vec(),
        )
        .expect("bounded presence request");
        let mut matched = false;
        for _ in 0..30 {
            let deadline = Deadline::opened_at(
                Instant::now(),
                Budget::parse(Duration::from_secs(5)).expect("positive budget"),
            );
            let page = provider.search(&request, deadline).expect("native presence filter succeeds");
            if page.hits().iter().any(|hit| hit.name() == target) {
                assert!(!page.hits().iter().any(|hit| hit.name() == excluded));
                matched = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        assert!(matched, "native {facet:?} presence filter finds the seeded target");
    }
}

#[test]
#[ignore = "needs `just datahub-acceptance`"]
fn native_search_matches_a_column_and_pages_view_subtypes() {
    let Some(endpoint) = endpoint() else { return };
    let client = agent(false);
    for name in ["catalog_search_view_first", "catalog_search_view_second"] {
        seed_dataset(&client, &endpoint, name, None);
        mark_as_view(&client, &endpoint, name);
    }
    seed_dataset(&client, &endpoint, "catalog_search_table_control", None);

    let source = SourceName::parse("local").expect("source name");
    let reader = HttpAspectReader::new(
        Endpoint::parse(&format!("http://{endpoint}")).expect("provisioned endpoint"),
        METRIC_PROPERTY.into(),
        Secret::new(pat()),
        ReadBounds::parse(30, 1 << 20).expect("bounded reader"),
        None,
    );
    let catalog = DataHubCatalog::new(
        source.clone(),
        DefinitionVersion::parse("search-test").expect("version"),
        [(String::from("bigquery"), source)].into(),
        reader,
    );
    let mut names = None;
    for _ in 0..30 {
        let bundle = catalog.load().expect("the provisioned catalog loads");
        let first = bundle
            .definitions()
            .models()
            .values()
            .find(|model| model.table_name().as_str() == "catalog_search_view_first");
        let second = bundle
            .definitions()
            .models()
            .values()
            .find(|model| model.table_name().as_str() == "catalog_search_view_second");
        let control = bundle
            .definitions()
            .models()
            .values()
            .find(|model| model.table_name().as_str() == "catalog_search_table_control");
        if let (Some(first), Some(second), Some(control)) = (first, second, control) {
            names = Some((first.name().clone(), second.name().clone(), control.name().clone()));
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let Some((first, second, control)) = names else {
        panic!("the two views and the regular table must appear in bounded catalog reads");
    };
    let visible = vec![first.clone(), second.clone(), control.clone()];
    let filter = CatalogSearchFilter::new(Some(sutura_domain::catalog::CatalogSearchSubtype::View), None, None, None);
    let provider = catalog.search_provider().expect("successful load enables frozen search");
    let ready = CatalogSearchRequest::new(Some("search_marker".into()), filter.clone(), 10, None, visible.clone())
        .expect("bounded search request");
    let mut both_found = false;
    for _ in 0..30 {
        let deadline = Deadline::opened_at(
            Instant::now(),
            Budget::parse(Duration::from_secs(5)).expect("positive budget"),
        );
        let page = provider.search(&ready, deadline).expect("native column search succeeds");
        if page.hits().iter().any(|hit| hit.name() == &first) && page.hits().iter().any(|hit| hit.name() == &second) {
            assert!(
                !page.hits().iter().any(|hit| hit.name() == &control),
                "the view filter excludes the regular table with the same column"
            );
            both_found = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(both_found, "the seeded column text matches both view rows");

    assert_platform_table_filters(&provider, &visible, &control);

    let first_page_request = CatalogSearchRequest::new(Some("search_marker".into()), filter.clone(), 1, None, visible.clone())
        .expect("bounded search request");
    let first_page = provider
        .search(
            &first_page_request,
            Deadline::opened_at(
                Instant::now(),
                Budget::parse(Duration::from_secs(5)).expect("positive budget"),
            ),
        )
        .expect("first native page succeeds");
    assert_eq!(first_page.hits().len(), 1);
    assert!(!first_page.complete(), "the first native page has a continuation");
    let cursor = first_page.after().expect("the provider exposes its opaque cursor").to_owned();
    let next_page_request =
        CatalogSearchRequest::new(Some("search_marker".into()), filter.clone(), 1, Some(cursor), visible.clone())
            .expect("bounded continuation request");
    let next_page = provider
        .search(
            &next_page_request,
            Deadline::opened_at(
                Instant::now(),
                Budget::parse(Duration::from_secs(5)).expect("positive budget"),
            ),
        )
        .expect("terminal native page succeeds");
    assert_eq!(next_page.hits().len(), 1);
    assert_ne!(
        first_page.hits()[0].name(),
        next_page.hits()[0].name(),
        "the pages contain distinct datasets"
    );

    if let Some(after) = next_page.after() {
        let terminal = CatalogSearchRequest::new(
            Some("search_marker".into()),
            filter.clone(),
            1,
            Some(after.to_owned()),
            visible.clone(),
        )
        .expect("bounded terminal request");
        let page = provider
            .search(
                &terminal,
                Deadline::opened_at(
                    Instant::now(),
                    Budget::parse(Duration::from_secs(5)).expect("positive budget"),
                ),
            )
            .expect("native search reaches exhaustion");
        assert_eq!(page.hits(), []);
        assert!(page.complete());
        assert!(page.after().is_none());
    }

    let negative = CatalogSearchRequest::new(Some("no_such_search_column_7f31".into()), filter, 10, None, visible)
        .expect("bounded negative request");
    let negative_page = provider
        .search(
            &negative,
            Deadline::opened_at(
                Instant::now(),
                Budget::parse(Duration::from_secs(5)).expect("positive budget"),
            ),
        )
        .expect("native negative query succeeds");
    assert!(
        negative_page.hits().is_empty(),
        "the seeded nonmatching text returns no views"
    );
}

fn assert_platform_table_filters(
    provider: &sutura_catalog_datahub::DataHubSearchProvider<HttpAspectReader>,
    visible: &[sutura_domain::model::ModelName],
    control: &sutura_domain::model::ModelName,
) {
    let search_platform_table = |platform: &str| {
        let request = CatalogSearchRequest::new(
            Some("search_marker".into()),
            CatalogSearchFilter::new(
                Some(sutura_domain::catalog::CatalogSearchSubtype::Table),
                Some(platform.to_owned()),
                None,
                None,
            ),
            10,
            None,
            visible.to_vec(),
        )
        .expect("bounded platform and subtype search");
        let page = provider
            .search(
                &request,
                Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget")),
            )
            .expect("platform and subtype search succeeds");
        page.hits().iter().map(|hit| hit.name().clone()).collect::<Vec<_>>()
    };
    let bare = search_platform_table("bigquery");
    let urn = search_platform_table("urn:li:dataPlatform:bigquery");
    assert_eq!(
        bare,
        std::slice::from_ref(control),
        "an unlabeled loaded table remains searchable"
    );
    assert_eq!(urn, bare, "bare and URN platform filters select the same models");
}

#[test]
#[ignore = "needs `just datahub-acceptance`"]
fn native_search_filters_loaded_dataset_subtype_labels() {
    use sutura_domain::catalog::CatalogSearchSubtype;
    let Some(endpoint) = endpoint() else { return };
    let client = agent(false);
    let fixtures = [
        ("catalog_subtype_topic", "Topic", CatalogSearchSubtype::Topic),
        ("catalog_subtype_container", "Container", CatalogSearchSubtype::Container),
        ("catalog_subtype_file", "File", CatalogSearchSubtype::File),
        ("catalog_subtype_other", "CustomLabel", CatalogSearchSubtype::Other),
    ];
    for (name, label, _) in fixtures {
        seed_dataset(&client, &endpoint, name, None);
        mark_subtype(&client, &endpoint, name, label);
    }
    let source = SourceName::parse("local").expect("source");
    let reader = HttpAspectReader::new(
        Endpoint::parse(&format!("http://{endpoint}")).expect("endpoint"),
        METRIC_PROPERTY.into(),
        Secret::new(pat()),
        ReadBounds::parse(30, 1 << 20).expect("bounds"),
        None,
    );
    let catalog = DataHubCatalog::new(
        source.clone(),
        DefinitionVersion::parse("search-test").expect("version"),
        [(String::from("bigquery"), source)].into(),
        reader,
    );
    let mut captured = None;
    for _ in 0..30 {
        let bundle = catalog.load().expect("catalog loads");
        let models: Vec<_> = fixtures
            .iter()
            .filter_map(|(name, label, subtype)| {
                bundle
                    .definitions()
                    .models()
                    .values()
                    .find(|model| model.table_name().as_str() == *name)
                    .filter(|model| {
                        model
                            .view_facets()
                            .subtypes()
                            .first()
                            .is_some_and(|loaded| loaded.eq_ignore_ascii_case(label))
                    })
                    .map(|model| (model.name().clone(), *subtype))
            })
            .collect();
        if models.len() == fixtures.len() {
            captured = Some(models);
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let models = captured.expect("loaded datasets retain their seeded subtype labels");
    let provider = catalog.search_provider().expect("search provider");
    let visible: Vec<_> = models.iter().map(|(name, _)| name.clone()).collect();
    for (name, subtype) in &models {
        let request = CatalogSearchRequest::new(
            Some("search_marker".into()),
            CatalogSearchFilter::new(Some(*subtype), None, None, None),
            10,
            None,
            visible.clone(),
        )
        .expect("request");
        let mut found = false;
        for _ in 0..30 {
            let page = provider
                .search(
                    &request,
                    Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget")),
                )
                .expect("search");
            if page.hits().iter().any(|hit| hit.name() == name) {
                found = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        assert!(found, "seeded dataset subtype {subtype:?} must be searchable");
    }
}

fn mark_subtype(client: &ureq::Agent, endpoint: &str, name: &str, label: &str) {
    let urn = format!("urn:li:dataset:(urn:li:dataPlatform:bigquery,{name},PROD)");
    let body = serde_json::json!([{ "urn": urn, "subTypes": {"value": {"typeNames": [label]}} }]);
    let (status, response) = send(
        client,
        &format!("http://{endpoint}/openapi/v3/entity/dataset?async=false"),
        Some(&body),
    );
    assert_eq!(status, 200, "the subtype fixture is accepted: {response}");
}

fn mark_as_view(client: &ureq::Agent, endpoint: &str, name: &str) {
    let urn = format!("urn:li:dataset:(urn:li:dataPlatform:bigquery,{name},PROD)");
    let body = serde_json::json!([{
        "urn": urn,
        "subTypes": {"value": {"typeNames": ["View"]}},
        "viewProperties": {"value": {
            "materialized": false,
            "viewLogic": "SELECT search_marker",
            "viewLanguage": "SQL",
        }},
    }]);
    let (status, response) = send(
        client,
        &format!("http://{endpoint}/openapi/v3/entity/dataset?async=false"),
        Some(&body),
    );
    assert_eq!(status, 200, "the view subtype fixture is accepted: {response}");
}

fn seed_dataset(client: &ureq::Agent, endpoint: &str, name: &str, property: Option<&str>) -> String {
    let urn = format!("urn:li:dataset:(urn:li:dataPlatform:bigquery,{name},PROD)");
    let properties = property.map(|property_urn| {
        serde_json::json!({"value":{"properties":[{
            "propertyUrn": property_urn,
            "values": [{"string": "search-contract"}],
        }]}})
    });
    let mut entity = serde_json::json!({
        "urn": urn,
        "datasetProperties": {"value": {"name": name, "qualifiedName": name, "description": "Search contract fixture."}},
        "schemaMetadata": {"value": {
            "schemaName": name,
            "platform": "urn:li:dataPlatform:bigquery",
            "version": 0,
            "created": {"time": 0, "actor": "urn:li:corpuser:datahub"},
            "lastModified": {"time": 0, "actor": "urn:li:corpuser:datahub"},
            "hash": "",
            "platformSchema": {"com.linkedin.schema.OtherSchema": {"rawSchema": "{}"}},
            "fields": [{"fieldPath": "search_marker", "nullable": false,
                "type": {"type": {"com.linkedin.schema.StringType": {}}}, "nativeDataType": "STRING", "recursive": false}],
        }},
    });
    if let Some(properties) = properties {
        drop(
            entity
                .as_object_mut()
                .expect("entity is an object")
                .insert("structuredProperties".into(), properties),
        );
    }
    let (status, body) = send(
        client,
        &format!("http://{endpoint}/openapi/v3/entity/dataset?async=false"),
        Some(&serde_json::json!([entity])),
    );
    assert_eq!(status, 200, "the dataset fixture is accepted: {body}");
    urn
}
