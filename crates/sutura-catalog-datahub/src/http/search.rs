use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use serde_json::{Value, json};
use sutura_domain::catalog::{
    CatalogSearchFacet, CatalogSearchFacetCounts, CatalogSearchFacetCoverage, CatalogSearchHit, CatalogSearchPage,
    CatalogSearchRequest, CatalogSearchSubtype,
};
use sutura_domain::warehouse::deadline::Deadline;

use super::{HttpAspectReader, HttpReaderError};
use crate::LoadedSearchModel;

const MAX_HITS: usize = 100;
const MAX_SCANNED: usize = 100_000;
const DOCUMENT: &str = "query Scroll($input: ScrollAcrossEntitiesInput!) { scrollAcrossEntities(input: $input) { nextScrollId searchResults { entity { urn } } } }";

#[expect(
    clippy::multiple_inherent_impl,
    reason = "search HTTP methods stay beside their request shaping"
)]
impl HttpAspectReader {
    /// Selects the deployment-defined unversioned string property used by `has: data_contract`.
    #[must_use]
    pub fn with_data_contract_property(mut self, property: sutura_domain::catalog::StructuredPropertyName) -> Self {
        self.data_contract_property = Some(property);
        self
    }

    pub(crate) const fn has_data_contract_property(&self) -> bool {
        self.data_contract_property.is_some()
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct LoadedFacets {
    subtype: Option<CatalogSearchSubtype>,
    platform: Option<String>,
    domains: Vec<String>,
    presence: Vec<CatalogSearchFacet>,
}

impl LoadedFacets {
    pub(crate) fn platform(&self) -> Option<&str> {
        self.platform.as_deref()
    }

    pub(crate) fn from_model(model: &sutura_domain::catalog::Model, dataset: &crate::document::DatasetAspect) -> Self {
        use CatalogSearchFacet as Facet;
        let subtype = model
            .view_facets()
            .subtypes()
            .first()
            .map_or(CatalogSearchSubtype::Table, |name| match name.to_ascii_lowercase().as_str() {
                "table" | "dataset" => CatalogSearchSubtype::Table,
                "view" => CatalogSearchSubtype::View,
                "topic" | "kafkatopic" => CatalogSearchSubtype::Topic,
                "container" => CatalogSearchSubtype::Container,
                "file" | "datalakefile" => CatalogSearchSubtype::File,
                _ => CatalogSearchSubtype::Other,
            });
        let presence = [
            (Facet::DataContract, dataset.data_contract()),
            (Facet::ViewDefinition, model.view_facets().view().is_some()),
            (Facet::Lineage, !model.lineage().is_empty()),
            (Facet::ColumnLineage, !model.lineage().columns().is_empty()),
            (Facet::Domain, !model.facets().domains().is_empty()),
            (Facet::Incident, !model.facets().active_incidents().is_empty()),
            (Facet::Owner, !model.owners().is_empty()),
            (Facet::Tag, model.tags().next().is_some()),
            (Facet::GlossaryTerm, !model.terms().is_empty()),
        ]
        .into_iter()
        .filter_map(|(facet, present)| present.then_some(facet))
        .collect();
        Self {
            subtype: Some(subtype),
            platform: Some(dataset.platform().to_owned()),
            domains: model.facets().domains().to_vec(),
            presence,
        }
    }
}

fn scoped_hits_and_counts(models: Vec<&LoadedSearchModel>) -> (Vec<CatalogSearchHit>, CatalogSearchFacetCounts) {
    let mut subtypes = BTreeMap::new();
    let mut platforms = BTreeMap::new();
    let mut domains = BTreeMap::new();
    let mut presence = BTreeMap::new();
    let hits = models
        .into_iter()
        .map(|model| {
            let facets = &model.facets;
            if let Some(subtype) = facets.subtype {
                *subtypes.entry(subtype).or_insert(0) += 1;
            }
            if let Some(platform) = &facets.platform {
                *platforms.entry(platform.clone()).or_insert(0) += 1;
            }
            for domain in &facets.domains {
                *domains.entry(domain.clone()).or_insert(0) += 1;
            }
            for facet in &facets.presence {
                *presence.entry(*facet).or_insert(0) += 1;
            }
            CatalogSearchHit::new(model.name.clone(), model.summary.clone()).with_facets(
                facets.subtype,
                facets.platform.clone(),
                facets.domains.first().cloned(),
                facets.presence.clone(),
            )
        })
        .collect();
    (hits, CatalogSearchFacetCounts::new(subtypes, platforms, domains, presence))
}

pub(crate) fn search(
    reader: &HttpAspectReader,
    request: &CatalogSearchRequest,
    deadline: Deadline,
    loaded: &BTreeMap<String, LoadedSearchModel>,
) -> Result<CatalogSearchPage, HttpReaderError> {
    let visible: BTreeSet<_> = request.visible_models().iter().collect();
    if visible.is_empty() {
        return Ok(empty_page());
    }
    let mut hits = Vec::new();
    let mut cursor = request.after().map(str::to_owned);
    let mut scanned = 0usize;
    let mut not_loaded = 0u32;
    let mut previous_cursor = None;
    let mut empty_pages = 0usize;
    loop {
        let remaining = deadline.remaining_at(Instant::now()).ok_or(HttpReaderError::DeadlineSpent {
            entity: "search",
            budget_seconds: deadline.budget().seconds(),
        })?;
        let input = json!({"types": ["DATASET"], "query": native_query(request.query()), "scrollId": cursor,
            "count": request.limit(), "keepAlive": "1m", "orFilters": filters(reader, request)?,
            "searchFlags": {"skipAggregates": true, "skipHighlighting": true}});
        let body = json!({"query": DOCUMENT, "variables": {"input": input}});
        let value = post_search(reader, &body, remaining)?;
        if value.get("errors").and_then(Value::as_array).is_some_and(|e| !e.is_empty()) {
            return Err(HttpReaderError::SearchResponse);
        }
        let result = value
            .pointer("/data/scrollAcrossEntities")
            .ok_or(HttpReaderError::SearchResponse)?;
        let rows = result
            .get("searchResults")
            .and_then(Value::as_array)
            .ok_or(HttpReaderError::SearchResponse)?;
        if rows.len() > MAX_HITS || rows.len() > usize::from(request.limit()) || scanned.saturating_add(rows.len()) > MAX_SCANNED
        {
            return Err(HttpReaderError::SearchResponse);
        }
        if rows.is_empty() {
            empty_pages = empty_pages.saturating_add(1);
            if empty_pages > super::MAX_CONSECUTIVE_EMPTY {
                return Err(HttpReaderError::SearchResponse);
            }
        } else {
            empty_pages = 0;
        }
        scanned += rows.len();
        let hits_before_page = hits.len();
        for row in rows {
            let urn = row
                .pointer("/entity/urn")
                .and_then(Value::as_str)
                .ok_or(HttpReaderError::SearchResponse)?;
            match loaded.get(urn) {
                Some(model)
                    if visible.contains(&model.name)
                        && request
                            .filters()
                            .subtype()
                            .is_none_or(|subtype| model.facets.subtype == Some(subtype))
                        && request.filters().has().is_none_or(|facet| {
                            !matches!(
                                facet,
                                CatalogSearchFacet::DataContract | CatalogSearchFacet::Tag | CatalogSearchFacet::GlossaryTerm
                            ) || model.facets.presence.contains(&facet)
                        }) =>
                {
                    hits.push(model);
                }
                Some(_) => {}
                None => not_loaded = not_loaded.saturating_add(1),
            }
        }
        let next = match result.get("nextScrollId").ok_or(HttpReaderError::SearchResponse)? {
            Value::Null => None,
            Value::String(value) if !value.is_empty() => Some(value.clone()),
            _ => return Err(HttpReaderError::SearchResponse),
        };
        if next
            .as_deref()
            .is_some_and(|next| cursor.as_deref() == Some(next) || previous_cursor.as_deref() == Some(next))
        {
            return Err(HttpReaderError::SearchResponse);
        }
        if hits.len() > hits_before_page || next.is_none() {
            let complete = next.is_none();
            let (hits, facets) = scoped_hits_and_counts(hits);
            if deadline.remaining_at(Instant::now()).is_none() {
                return Err(HttpReaderError::DeadlineSpent {
                    entity: "search",
                    budget_seconds: deadline.budget().seconds(),
                });
            }
            let coverage = if complete && request.after().is_none() {
                CatalogSearchFacetCoverage::Complete
            } else {
                CatalogSearchFacetCoverage::Page
            };
            return Ok(CatalogSearchPage::new(hits, facets, next, complete, not_loaded).with_facet_coverage(coverage));
        }
        previous_cursor = cursor;
        cursor = next;
    }
}

fn empty_page() -> CatalogSearchPage {
    CatalogSearchPage::new(Vec::new(), CatalogSearchFacetCounts::default(), None, true, 0)
        .with_facet_coverage(CatalogSearchFacetCoverage::Complete)
}

fn filters(reader: &HttpAspectReader, request: &CatalogSearchRequest) -> Result<Vec<Value>, HttpReaderError> {
    let mut and = Vec::new();
    let filter = request.filters();
    if let Some(platform) = filter.platform() {
        let urn = if platform.starts_with("urn:li:dataPlatform:") {
            platform.to_owned()
        } else {
            format!("urn:li:dataPlatform:{platform}")
        };
        and.push(json!({"field": "platform", "values": [urn]}));
    }
    if let Some(domain) = filter.domain() {
        and.push(json!({"field": "domains", "values": [domain]}));
    }
    if let Some(facet) = filter.has() {
        if facet == CatalogSearchFacet::DataContract {
            let property = reader
                .data_contract_property
                .as_ref()
                .ok_or(HttpReaderError::UnsupportedSearchFacet { facet: "data contract" })?;
            let field = property.as_str().replace('.', "_");
            and.push(json!({"field": format!("structuredProperties.{field}.keyword"), "condition": "EXISTS"}));
        } else if facet == CatalogSearchFacet::ViewDefinition {
            // ViewProperties indexes its required materialized flag alongside the stored SQL.
            and.push(json!({"field": "materialized", "condition": "EXISTS"}));
        } else if let Some(field) = collection_facet_field(facet) {
            and.push(json!({"field": field, "condition": "EXISTS"}));
        } else if let Some(field) = boolean_facet_field(facet) {
            and.push(json!({"field": field, "condition": "EQUAL", "values": ["true"]}));
        }
    }
    Ok(if and.is_empty() {
        Vec::new()
    } else {
        vec![json!({"and": and})]
    })
}

const fn boolean_facet_field(value: CatalogSearchFacet) -> Option<&'static str> {
    match value {
        CatalogSearchFacet::DataContract
        | CatalogSearchFacet::ViewDefinition
        | CatalogSearchFacet::Tag
        | CatalogSearchFacet::GlossaryTerm => None,
        CatalogSearchFacet::Lineage => Some("hasUpstreams"),
        CatalogSearchFacet::ColumnLineage => Some("hasFineGrainedUpstreams"),
        CatalogSearchFacet::Domain => Some("hasDomain"),
        CatalogSearchFacet::Incident => Some("hasActiveIncidents"),
        CatalogSearchFacet::Owner => Some("hasOwners"),
    }
}

const fn collection_facet_field(value: CatalogSearchFacet) -> Option<&'static str> {
    match value {
        CatalogSearchFacet::Tag => Some("tags"),
        CatalogSearchFacet::GlossaryTerm => Some("glossaryTerms"),
        _ => None,
    }
}

fn native_query(query: Option<&str>) -> String {
    query.map_or_else(
        || "*".to_owned(),
        |text| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")),
    )
}

fn post_search(reader: &HttpAspectReader, body: &Value, remaining: std::time::Duration) -> Result<Value, HttpReaderError> {
    let entity = "search";
    let url = format!("{}/api/graphql", reader.endpoint.as_str());
    let mut response = reader
        .agent
        .current()
        .post(&url)
        .header("authorization", &reader.bearer())
        .header("content-type", "application/json")
        .config()
        .timeout_global(Some(remaining))
        .build()
        .send(serde_json::to_vec(body).map_err(|cause| HttpReaderError::NotTheCanonicalShape { entity, cause })?)
        .map_err(|cause| HttpReaderError::Unreachable {
            entity,
            cause: Box::new(cause),
        })?;
    let status = response.status();
    let cap = reader.bounds.max_response_bytes();
    let text = response
        .body_mut()
        .with_config()
        .limit(cap.saturating_add(cap.max(1024)))
        .read_to_string()
        .map_err(|cause| HttpReaderError::Unreadable {
            entity,
            cause: Box::new(cause),
        })?;
    if text.len() as u64 > cap {
        return Err(HttpReaderError::TooLarge {
            entity,
            max_response_bytes: cap,
            page_size: 1,
            deadline_seconds: remaining.as_secs(),
        });
    }
    if !status.is_success() {
        return Err(HttpReaderError::Refused {
            entity,
            status: status.as_u16(),
            detail: sutura_http_client::EndpointMessage::bounded(&text),
        });
    }
    serde_json::from_str(&text).map_err(|cause| HttpReaderError::NotADocument { entity, cause })
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        time::{Duration, Instant},
    };

    use serde_json::{Value, json};
    use sutura_domain::{
        catalog::{CatalogSearchFacet, CatalogSearchFilter, CatalogSearchRequest},
        model::ModelName,
        warehouse::deadline::{Budget, Deadline},
    };
    use sutura_http_client::test_support::{FakeServer, Scripted};

    use crate::{
        DataHubSearchProvider, LoadedSearchModel,
        http::{Endpoint, HttpAspectReader, ReadBounds},
    };

    #[test]
    fn presence_facets_use_the_pinned_index_presence_fields() {
        let reader = HttpAspectReader::new(
            Endpoint::parse("http://127.0.0.1:8080").unwrap(),
            "metric-property".into(),
            sutura_domain::identity::Secret::new("token"),
            ReadBounds::parse(5, 0x0001_0000).unwrap(),
            None,
        );
        for (facet, field) in [
            (CatalogSearchFacet::Lineage, "hasUpstreams"),
            (CatalogSearchFacet::ColumnLineage, "hasFineGrainedUpstreams"),
            (CatalogSearchFacet::Domain, "hasDomain"),
            (CatalogSearchFacet::Incident, "hasActiveIncidents"),
            (CatalogSearchFacet::Owner, "hasOwners"),
        ] {
            let request = CatalogSearchRequest::new(
                None,
                CatalogSearchFilter::new(None, None, None, Some(facet)),
                10,
                None,
                vec![ModelName::parse("orders").unwrap()],
            )
            .unwrap();
            assert_eq!(
                super::filters(&reader, &request).unwrap(),
                vec![json!({"and": [{"field": field, "condition": "EQUAL", "values": ["true"]}]})],
                "the {facet:?} presence filter uses its indexed boolean field"
            );
        }
        for (facet, field) in [
            (CatalogSearchFacet::Tag, "tags"),
            (CatalogSearchFacet::GlossaryTerm, "glossaryTerms"),
        ] {
            let request = CatalogSearchRequest::new(
                None,
                CatalogSearchFilter::new(None, None, None, Some(facet)),
                10,
                None,
                vec![ModelName::parse("orders").unwrap()],
            )
            .unwrap();
            assert_eq!(
                super::filters(&reader, &request).unwrap(),
                vec![json!({"and": [{"field": field, "condition": "EXISTS"}]})],
                "the {facet:?} presence filter uses the indexed collection"
            );
        }
    }

    #[test]
    fn data_contract_facet_without_its_mapping_is_a_configuration_refusal() {
        use sutura_domain::catalog::CatalogSearch as _;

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
            CatalogSearchFilter::new(None, None, None, Some(CatalogSearchFacet::DataContract)),
            10,
            None,
            vec![ModelName::parse("orders").unwrap()],
        )
        .unwrap();
        assert_eq!(
            provider.refusal(&request),
            Some(sutura_domain::catalog::CatalogSearchRefusal::FacetNotConfigured {
                facet: CatalogSearchFacet::DataContract,
                setting: "data_contract_property",
            })
        );
    }

    #[test]
    fn platform_names_are_sent_as_urns_and_subtypes_are_scoped_after_loading() {
        use sutura_domain::catalog::CatalogSearchSubtype;
        let reader = HttpAspectReader::new(
            Endpoint::parse("http://127.0.0.1:8080").unwrap(),
            "metric-property".into(),
            sutura_domain::identity::Secret::new("token"),
            ReadBounds::parse(5, 0x0001_0000).unwrap(),
            None,
        );
        for platform in ["oracle", "urn:li:dataPlatform:oracle"] {
            let request = CatalogSearchRequest::new(
                None,
                CatalogSearchFilter::new(Some(CatalogSearchSubtype::Table), Some(platform.into()), None, None),
                10,
                None,
                vec![ModelName::parse("orders").unwrap()],
            )
            .unwrap();
            assert_eq!(
                super::filters(&reader, &request).unwrap(),
                vec![json!({"and": [{"field": "platform", "values": ["urn:li:dataPlatform:oracle"]}]})]
            );
        }
    }

    #[test]
    fn subtype_filter_uses_loaded_models_even_when_native_type_is_absent() {
        use sutura_domain::catalog::CatalogSearchSubtype;
        let response = json!({"data":{"scrollAcrossEntities":{"nextScrollId":null,"searchResults":[
            {"entity":{"urn":"urn:table"}}, {"entity":{"urn":"urn:other"}}
        ]}}});
        let server = FakeServer::start(vec![Scripted::ok(&response)]);
        let reader = HttpAspectReader::new(
            Endpoint::parse(&server.endpoint()).unwrap(),
            "metric-property".into(),
            sutura_domain::identity::Secret::new("token"),
            ReadBounds::parse(5, 0x0001_0000).unwrap(),
            None,
        );
        let loaded = BTreeMap::from([
            (
                String::from("urn:table"),
                LoadedSearchModel {
                    name: ModelName::parse("table").unwrap(),
                    summary: String::new(),
                    facets: super::LoadedFacets {
                        subtype: Some(CatalogSearchSubtype::Table),
                        ..Default::default()
                    },
                },
            ),
            (
                String::from("urn:other"),
                LoadedSearchModel {
                    name: ModelName::parse("other").unwrap(),
                    summary: String::new(),
                    facets: super::LoadedFacets {
                        subtype: Some(CatalogSearchSubtype::Other),
                        ..Default::default()
                    },
                },
            ),
        ]);
        let request = CatalogSearchRequest::new(
            None,
            CatalogSearchFilter::new(Some(CatalogSearchSubtype::Other), None, None, None),
            10,
            None,
            vec![ModelName::parse("table").unwrap(), ModelName::parse("other").unwrap()],
        )
        .unwrap();
        let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).unwrap());
        let page = super::search(&reader, &request, deadline, &loaded).unwrap();
        assert_eq!(page.hits().len(), 1);
        assert_eq!(page.hits()[0].name().as_str(), "other");
        assert_eq!(page.facets().subtypes().get(&CatalogSearchSubtype::Other), Some(&1));
        drop(server.finish());
    }

    #[test]
    fn sends_bounded_scroll_and_matches_exact_loaded_urn() {
        let response1 = json!({"data":{"scrollAcrossEntities":{"nextScrollId":"opaque-scroll","searchResults":[
            {"entity":{"urn":"urn:li:dataset:(urn:li:dataPlatform:hive,other.orders,PROD)"}},
            {"entity":{"urn":"urn:li:dataset:(urn:li:dataPlatform:hive,db.hidden,PROD)"}},
            {"entity":{"urn":"urn:li:dataset:(urn:li:dataPlatform:hive,db.denied,PROD)"}}
        ]}}});
        let response2 = json!({"data":{"scrollAcrossEntities":{"nextScrollId":null,"searchResults":[
            {"entity":{"urn":"urn:li:dataset:(urn:li:dataPlatform:hive,db.orders,PROD)"}}
        ]}}});
        let server = FakeServer::start(vec![Scripted::ok(&response1), Scripted::ok(&response2)]);
        let bounds = ReadBounds::parse(5, 0x0001_0000).unwrap();
        let reader = HttpAspectReader::new(
            Endpoint::parse(&server.endpoint()).unwrap(),
            "metric-property".into(),
            sutura_domain::identity::Secret::new("token"),
            bounds,
            None,
        )
        .with_data_contract_property(sutura_domain::catalog::StructuredPropertyName::parse("example.dataset_contract").unwrap());
        let urn = "urn:li:dataset:(urn:li:dataPlatform:hive,db.orders,PROD)";
        let loaded = BTreeMap::from([
            (
                urn.to_owned(),
                LoadedSearchModel {
                    name: ModelName::parse("orders").unwrap(),
                    summary: "Order rows".into(),
                    facets: super::LoadedFacets {
                        platform: Some(String::from("hive")),
                        presence: vec![CatalogSearchFacet::DataContract],
                        ..Default::default()
                    },
                },
            ),
            (
                "urn:li:dataset:(urn:li:dataPlatform:hive,db.hidden,PROD)".into(),
                LoadedSearchModel {
                    name: ModelName::parse("hidden").unwrap(),
                    summary: "Hidden rows".into(),
                    facets: super::LoadedFacets {
                        platform: Some(String::from("hidden platform")),
                        presence: vec![CatalogSearchFacet::DataContract],
                        ..Default::default()
                    },
                },
            ),
            (
                "urn:li:dataset:(urn:li:dataPlatform:hive,db.denied,PROD)".into(),
                LoadedSearchModel {
                    name: ModelName::parse("denied").unwrap(),
                    summary: "Policy-denied contract".into(),
                    facets: super::LoadedFacets {
                        platform: Some(String::from("hive")),
                        ..Default::default()
                    },
                },
            ),
        ]);
        let provider = DataHubSearchProvider::from_loaded(reader, std::sync::Arc::new(loaded));
        let visible = [ModelName::parse("orders").unwrap()];
        for platform in ["hive", "urn:li:dataPlatform:hive"] {
            assert_eq!(
                sutura_domain::catalog::CatalogSearch::loaded_platform_count(&provider, platform, &visible),
                Some(1)
            );
        }
        let request = CatalogSearchRequest::new(
            Some("orders OR *".into()),
            CatalogSearchFilter::new(None, None, None, Some(CatalogSearchFacet::DataContract)),
            5,
            None,
            vec![ModelName::parse("orders").unwrap(), ModelName::parse("denied").unwrap()],
        )
        .unwrap();
        let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).unwrap());
        let page = sutura_domain::catalog::CatalogSearch::search(&provider, &request, deadline).unwrap();
        assert_eq!(page.hits().len(), 1);
        assert_eq!(page.hits()[0].summary(), "Order rows");
        assert_eq!(page.not_loaded(), 1);
        assert_eq!(page.facets().platforms(), &BTreeMap::from([(String::from("hive"), 1)]));
        assert_eq!(
            page.facet_coverage(),
            sutura_domain::catalog::CatalogSearchFacetCoverage::Complete
        );
        let requests = server.finish();
        assert_eq!(requests.len(), 2);
        let body: Value = serde_json::from_str(requests[0].body()).unwrap();
        let input = &body["variables"]["input"];
        assert_eq!(input["types"], json!(["DATASET"]));
        assert_eq!(input["query"], "\"orders OR *\"");
        assert_eq!(
            input["orFilters"][0]["and"][0],
            json!({"field": "structuredProperties.example_dataset_contract.keyword", "condition": "EXISTS"})
        );
        assert_eq!(
            input["searchFlags"],
            json!({"skipAggregates": true, "skipHighlighting": true})
        );
        let body: Value = serde_json::from_str(requests[1].body()).unwrap();
        assert_eq!(body["variables"]["input"]["scrollId"], "opaque-scroll");
    }

    #[test]
    fn stale_tag_index_hit_is_filtered_before_the_next_native_page() {
        let stale_urn = "urn:li:dataset:(urn:li:dataPlatform:hive,db.stale,PROD)";
        let marked_urn = "urn:li:dataset:(urn:li:dataPlatform:hive,db.marked,PROD)";
        let tag_first = json!({"data":{"scrollAcrossEntities":{"nextScrollId":"tag-next","searchResults":[
            {"entity":{"urn": stale_urn}}
        ]}}});
        let tag_second = json!({"data":{"scrollAcrossEntities":{"nextScrollId":null,"searchResults":[
            {"entity":{"urn": marked_urn}}
        ]}}});
        let term_first = json!({"data":{"scrollAcrossEntities":{"nextScrollId":"term-next","searchResults":[
            {"entity":{"urn": stale_urn}}
        ]}}});
        let term_second = json!({"data":{"scrollAcrossEntities":{"nextScrollId":null,"searchResults":[
            {"entity":{"urn": marked_urn}}
        ]}}});
        let server = FakeServer::start(vec![
            Scripted::ok(&tag_first),
            Scripted::ok(&tag_second),
            Scripted::ok(&term_first),
            Scripted::ok(&term_second),
        ]);
        let reader = HttpAspectReader::new(
            Endpoint::parse(&server.endpoint()).unwrap(),
            "metric-property".into(),
            sutura_domain::identity::Secret::new("token"),
            ReadBounds::parse(5, 0x0001_0000).unwrap(),
            None,
        );
        let loaded = BTreeMap::from([
            (
                stale_urn.into(),
                LoadedSearchModel {
                    name: ModelName::parse("stale").unwrap(),
                    summary: "Stale tag index row".into(),
                    facets: super::LoadedFacets::default(),
                },
            ),
            (
                marked_urn.into(),
                LoadedSearchModel {
                    name: ModelName::parse("marked").unwrap(),
                    summary: "Loaded tag row".into(),
                    facets: super::LoadedFacets {
                        presence: vec![CatalogSearchFacet::Tag, CatalogSearchFacet::GlossaryTerm],
                        ..Default::default()
                    },
                },
            ),
        ]);
        let provider = DataHubSearchProvider::from_loaded(reader, std::sync::Arc::new(loaded));
        for facet in [CatalogSearchFacet::Tag, CatalogSearchFacet::GlossaryTerm] {
            let request = CatalogSearchRequest::new(
                None,
                CatalogSearchFilter::new(None, None, None, Some(facet)),
                1,
                None,
                vec![ModelName::parse("stale").unwrap(), ModelName::parse("marked").unwrap()],
            )
            .unwrap();
            let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).unwrap());
            let page = sutura_domain::catalog::CatalogSearch::search(&provider, &request, deadline).unwrap();
            assert_eq!(page.hits().len(), 1);
            assert_eq!(page.hits()[0].name().as_str(), "marked");
            assert_eq!(page.facets().has().get(&facet), Some(&1));
        }
        let requests = server.finish();
        assert_eq!(requests.len(), 4);
        let tag_second: Value = serde_json::from_str(requests[1].body()).unwrap();
        assert_eq!(tag_second["variables"]["input"]["scrollId"], "tag-next");
        let term_second: Value = serde_json::from_str(requests[3].body()).unwrap();
        assert_eq!(term_second["variables"]["input"]["scrollId"], "term-next");
    }
}

#[cfg(test)]
mod invalid_filter;
