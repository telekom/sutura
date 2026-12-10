use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use serde_json::{Value, json};
use sutura_domain::catalog::{
    CatalogSearchFacet, CatalogSearchFacetCounts, CatalogSearchFacetCoverage, CatalogSearchHit, CatalogSearchPage,
    CatalogSearchRequest, CatalogSearchSubtype, StructuredPropertyName,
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
}

#[derive(Debug, Clone, Default)]
pub(crate) struct LoadedFacets {
    subtype: Option<CatalogSearchSubtype>,
    platform: Option<String>,
    domains: Vec<String>,
    presence: Vec<CatalogSearchFacet>,
    properties: Vec<StructuredPropertyName>,
}

impl LoadedFacets {
    pub(crate) fn from_model(model: &sutura_domain::catalog::Model, platform: &str) -> Self {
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
            platform: Some(platform.to_owned()),
            domains: model.facets().domains().to_vec(),
            presence,
            properties: model
                .structured_properties()
                .iter()
                .map(|property| property.name().clone())
                .collect(),
        }
    }
}

fn scoped_hits_and_counts(
    models: Vec<&LoadedSearchModel>,
    contract: Option<&StructuredPropertyName>,
    matched_contract_filter: bool,
) -> (Vec<CatalogSearchHit>, CatalogSearchFacetCounts) {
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
            let mut has = facets.presence.clone();
            if matched_contract_filter || contract.is_some_and(|name| facets.properties.contains(name)) {
                has.push(CatalogSearchFacet::DataContract);
            }
            for facet in &has {
                *presence.entry(*facet).or_insert(0) += 1;
            }
            CatalogSearchHit::new(model.name.clone(), model.summary.clone()).with_facets(
                facets.subtype,
                facets.platform.clone(),
                facets.domains.first().cloned(),
                has,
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
                Some(model) if visible.contains(&model.name) => {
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
            if deadline.remaining_at(Instant::now()).is_none() {
                return Err(HttpReaderError::DeadlineSpent {
                    entity: "search",
                    budget_seconds: deadline.budget().seconds(),
                });
            }
            let complete = next.is_none();
            let (hits, facets) = scoped_hits_and_counts(
                hits,
                reader.data_contract_property.as_ref(),
                request.filters().has() == Some(CatalogSearchFacet::DataContract),
            );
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
        and.push(json!({"field": "platform", "values": [platform]}));
    }
    if let Some(domain) = filter.domain() {
        and.push(json!({"field": "domains", "values": [domain]}));
    }
    if let Some(subtype) = filter.subtype() {
        and.push(json!({"field": "typeNames", "values": [subtype_name(subtype)]}));
    }
    if let Some(facet) = filter.has() {
        if facet == CatalogSearchFacet::DataContract {
            let property = reader
                .data_contract_property
                .as_ref()
                .ok_or(HttpReaderError::UnsupportedSearchFacet { facet: "data contract" })?;
            let field = property.as_str().replace('.', "_");
            and.push(json!({"field": format!("structuredProperties.{field}.keyword"), "condition": "EXISTS"}));
        } else {
            and.push(json!({"field": facet_field(facet).ok_or(HttpReaderError::UnsupportedSearchFacet { facet: "data contract" })?, "condition": "EXISTS"}));
        }
    }
    Ok(if and.is_empty() {
        Vec::new()
    } else {
        vec![json!({"and": and})]
    })
}

const fn subtype_name(value: CatalogSearchSubtype) -> &'static str {
    match value {
        CatalogSearchSubtype::Table => "Dataset",
        CatalogSearchSubtype::View => "View",
        CatalogSearchSubtype::Topic => "KafkaTopic",
        CatalogSearchSubtype::Container => "Container",
        CatalogSearchSubtype::File => "DataLakeFile",
        CatalogSearchSubtype::Other => "Other",
    }
}
const fn facet_field(value: CatalogSearchFacet) -> Option<&'static str> {
    match value {
        CatalogSearchFacet::DataContract => None,
        CatalogSearchFacet::ViewDefinition => Some("viewProperties"),
        CatalogSearchFacet::Lineage => Some("hasUpstreams"),
        CatalogSearchFacet::ColumnLineage => Some("hasFineGrainedUpstreams"),
        CatalogSearchFacet::Domain => Some("hasDomain"),
        CatalogSearchFacet::Incident => Some("hasActiveIncidents"),
        CatalogSearchFacet::Owner => Some("hasOwners"),
        CatalogSearchFacet::Tag => Some("hasTags"),
        CatalogSearchFacet::GlossaryTerm => Some("hasGlossaryTerms"),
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
            (CatalogSearchFacet::Tag, "hasTags"),
            (CatalogSearchFacet::GlossaryTerm, "hasGlossaryTerms"),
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
                "the {facet:?} presence filter uses its indexed boolean field"
            );
        }
    }

    #[test]
    fn sends_bounded_scroll_and_matches_exact_loaded_urn() {
        let response1 = json!({"data":{"scrollAcrossEntities":{"nextScrollId":"opaque-scroll","searchResults":[
            {"entity":{"urn":"urn:li:dataset:(urn:li:dataPlatform:hive,other.orders,PROD)"}},
            {"entity":{"urn":"urn:li:dataset:(urn:li:dataPlatform:hive,db.hidden,PROD)"}}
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
                        ..Default::default()
                    },
                },
            ),
        ]);
        let provider = DataHubSearchProvider::from_loaded(reader, std::sync::Arc::new(loaded));
        let request = CatalogSearchRequest::new(
            Some("orders OR *".into()),
            CatalogSearchFilter::new(None, None, None, Some(CatalogSearchFacet::DataContract)),
            5,
            None,
            vec![ModelName::parse("orders").unwrap()],
        )
        .unwrap();
        let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).unwrap());
        let page = super::super::search::search(&provider.reader, &request, deadline, &provider.loaded).unwrap();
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
}
