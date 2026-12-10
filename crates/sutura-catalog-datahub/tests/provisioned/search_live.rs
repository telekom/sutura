#![cfg(test)]

use std::time::{Duration, Instant};

use sutura_catalog_datahub::DataHubCatalog;
use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, ReadBounds};
use sutura_domain::catalog::{
    CatalogSearch as _, CatalogSearchFacet, CatalogSearchFilter, CatalogSearchRequest, StructuredPropertyName,
};
use sutura_domain::identity::Secret;
use sutura_domain::model::SourceName;
use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};
use sutura_domain::warehouse::deadline::{Budget, Deadline};

use super::tests::{agent, endpoint, pat, send};

const METRIC_PROPERTY: &str = "deployment_metric_document";
const CONTRACT_PROPERTY: &str = "example.dataset_contract";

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
            "displayName": CONTRACT_PROPERTY,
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

    let source = SourceName::parse("local").expect("source name");
    let reader = HttpAspectReader::new(
        Endpoint::parse(&format!("http://{endpoint}")).expect("provisioned endpoint"),
        METRIC_PROPERTY.into(),
        Secret::new(pat()),
        ReadBounds::parse(30, 1 << 20).expect("bounded reader"),
        None,
    )
    .with_data_contract_property(StructuredPropertyName::parse(CONTRACT_PROPERTY).expect("valid property name"));
    let catalog = DataHubCatalog::new(
        source.clone(),
        DefinitionVersion::parse("search-test").expect("version"),
        [(String::from("bigquery"), source)].into(),
        reader,
    );
    let mut names = None;
    for _ in 0..30 {
        let bundle = catalog.load().expect("the provisioned catalog loads");
        let target = bundle
            .definitions()
            .models()
            .values()
            .find(|model| model.table_name().as_str() == "catalog_search_property_hit");
        let excluded = bundle
            .definitions()
            .models()
            .values()
            .find(|model| model.table_name().as_str() == "catalog_search_property_miss");
        if let (Some(target), Some(excluded)) = (target, excluded) {
            names = Some((target.name().clone(), excluded.name().clone()));
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let Some((target, excluded)) = names else {
        panic!("the two seeded datasets must appear in bounded catalog reads");
    };
    assert_ne!(target_urn, excluded_urn);
    let visible = vec![target.clone(), excluded.clone()];
    let request = CatalogSearchRequest::new(
        None,
        CatalogSearchFilter::new(None, None, None, Some(CatalogSearchFacet::DataContract)),
        10,
        None,
        visible,
    )
    .expect("bounded search request");
    let provider = catalog.search_provider().expect("successful load enables frozen search");
    let mut matched = false;
    for _ in 0..30 {
        let deadline = Deadline::opened_at(
            Instant::now(),
            Budget::parse(Duration::from_secs(5)).expect("positive budget"),
        );
        let page = provider
            .search(&request, deadline)
            .expect("native structured-property filter succeeds");
        assert!(
            !page.hits().iter().any(|hit| hit.name() == &excluded),
            "the unmarked control is excluded"
        );
        if page.hits().iter().any(|hit| hit.name() == &target) {
            matched = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(matched, "the marked dataset becomes searchable within the bounded wait");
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
            "platformSchema": {"otherSchema": {"rawSchema": "{}"}},
            "fields": [{"fieldPath": "search_marker", "nullable": false,
                "type": {"type": {"stringType": {}}}, "nativeDataType": "STRING", "recursive": false}],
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
