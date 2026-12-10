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
    loop {
        let remaining = deadline.remaining_at(Instant::now()).ok_or(HttpReaderError::DeadlineSpent {
            entity: "search",
            budget_seconds: deadline.budget().seconds(),
        })?;
        let input = json!({"types": ["DATASET"], "query": native_query(request.query()), "scrollId": cursor,
            "count": request.limit(), "keepAlive": "1m", "orFilters": filters(request)?});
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
        scanned += rows.len();
        let hits_before_page = hits.len();
        for row in rows {
            let urn = row
                .pointer("/entity/urn")
                .and_then(Value::as_str)
                .ok_or(HttpReaderError::SearchResponse)?;
            match loaded.get(urn) {
                Some(model) if visible.contains(&model.name) => {
                    hits.push(CatalogSearchHit::new(model.name.clone(), model.summary.clone()));
                }
                Some(_) => {}
                None => not_loaded = not_loaded.saturating_add(1),
            }
        }
        let next = result
            .get("nextScrollId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if hits.len() > hits_before_page || next.is_none() {
            let complete = next.is_none();
            return Ok(
                CatalogSearchPage::new(hits, CatalogSearchFacetCounts::default(), next, complete, not_loaded)
                    .with_facet_coverage(CatalogSearchFacetCoverage::Unavailable),
            );
        }
        cursor = next;
    }
}

fn empty_page() -> CatalogSearchPage {
    CatalogSearchPage::new(Vec::new(), CatalogSearchFacetCounts::default(), None, true, 0)
        .with_facet_coverage(CatalogSearchFacetCoverage::Complete)
}

fn filters(request: &CatalogSearchRequest) -> Result<Vec<Value>, HttpReaderError> {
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
            return Err(HttpReaderError::UnsupportedSearchFacet { facet: "data contract" });
        }
        and.push(json!({"field": facet_field(facet).ok_or(HttpReaderError::UnsupportedSearchFacet { facet: "data contract" })?, "condition": "EXISTS"}));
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
        CatalogSearchFacet::Lineage => Some("upstreamLineage"),
        CatalogSearchFacet::ColumnLineage => Some("fineGrainedLineages"),
        CatalogSearchFacet::Domain => Some("domains"),
        CatalogSearchFacet::Incident => Some("activeIncidents"),
        CatalogSearchFacet::Owner => Some("owners"),
        CatalogSearchFacet::Tag => Some("tags"),
        CatalogSearchFacet::GlossaryTerm => Some("glossaryTerms"),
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
        catalog::{CatalogSearchFilter, CatalogSearchRequest},
        model::ModelName,
        warehouse::deadline::{Budget, Deadline},
    };
    use sutura_http_client::test_support::{FakeServer, Scripted};

    use crate::{
        DataHubSearchProvider, LoadedSearchModel,
        http::{Endpoint, HttpAspectReader, ReadBounds},
    };

    #[test]
    fn sends_bounded_scroll_and_matches_exact_loaded_urn() {
        let response1 = json!({"data":{"scrollAcrossEntities":{"nextScrollId":"opaque-scroll","count":2,"total":3,"searchResults":[
            {"entity":{"urn":"urn:li:dataset:(urn:li:dataPlatform:hive,other.orders,PROD)"}},
            {"entity":{"urn":"urn:li:dataset:(urn:li:dataPlatform:hive,db.hidden,PROD)"}}
        ],"facets":[]}}});
        let response2 = json!({"data":{"scrollAcrossEntities":{"nextScrollId":null,"count":1,"total":3,"searchResults":[
            {"entity":{"urn":"urn:li:dataset:(urn:li:dataPlatform:hive,db.orders,PROD)"}}
        ],"facets":[]}}});
        let server = FakeServer::start(vec![Scripted::ok(&response1), Scripted::ok(&response2)]);
        let bounds = ReadBounds::parse(5, 0x0001_0000).unwrap();
        let reader = HttpAspectReader::new(
            Endpoint::parse(&server.endpoint()).unwrap(),
            "configured-property".into(),
            sutura_domain::identity::Secret::new("token"),
            bounds,
            None,
        );
        let urn = "urn:li:dataset:(urn:li:dataPlatform:hive,db.orders,PROD)";
        let loaded = BTreeMap::from([
            (
                urn.to_owned(),
                LoadedSearchModel {
                    name: ModelName::parse("orders").unwrap(),
                    summary: "Order rows".into(),
                },
            ),
            (
                "urn:li:dataset:(urn:li:dataPlatform:hive,db.hidden,PROD)".into(),
                LoadedSearchModel {
                    name: ModelName::parse("hidden").unwrap(),
                    summary: "Hidden rows".into(),
                },
            ),
        ]);
        let provider = DataHubSearchProvider::from_loaded(reader, std::sync::Arc::new(loaded));
        let request = CatalogSearchRequest::new(
            Some("orders OR *".into()),
            CatalogSearchFilter::default(),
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
        assert_eq!(
            page.facet_coverage(),
            sutura_domain::catalog::CatalogSearchFacetCoverage::Unavailable
        );
        let requests = server.finish();
        assert_eq!(requests.len(), 2);
        let body: Value = serde_json::from_str(requests[0].body()).unwrap();
        let input = &body["variables"]["input"];
        assert_eq!(input["types"], json!(["DATASET"]));
        assert_eq!(input["query"], "\"orders OR *\"");
        assert_eq!(input["orFilters"], json!([]));
        let body: Value = serde_json::from_str(requests[1].body()).unwrap();
        assert_eq!(body["variables"]["input"]["scrollId"], "opaque-scroll");
    }
}
