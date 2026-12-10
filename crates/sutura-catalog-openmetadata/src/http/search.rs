//! `OpenMetadata` native search transport, cursor handling and loaded identity filtering.

use std::time::Instant;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sutura_domain::catalog::{
    CatalogSearch, CatalogSearchFacet, CatalogSearchFacetCounts, CatalogSearchFacetCoverage, CatalogSearchFilter,
    CatalogSearchHit, CatalogSearchPage, CatalogSearchRequest, CatalogSearchScore, CatalogSearchSubtype,
};
use sutura_domain::warehouse::deadline::Deadline;

use super::{HttpReaderError, HttpSearchProvider, HttpSnapshotReader, LoadedSearchMap};

const MAX_SCANNED: usize = 100_000;

#[derive(Debug, Serialize, Deserialize)]
struct SearchCursor {
    sort: String,
    seen: u64,
}

#[derive(Debug)]
struct ParsedPage {
    hits: Vec<CatalogSearchHit>,
    not_loaded: u32,
    next: Option<SearchCursor>,
    scanned: usize,
}

pub(super) fn search_page(
    reader: &HttpSnapshotReader,
    request: &CatalogSearchRequest,
    deadline: Deadline,
    loaded: &LoadedSearchMap,
) -> Result<CatalogSearchPage, HttpReaderError> {
    if request.visible_models().is_empty() {
        return Ok(
            CatalogSearchPage::new(Vec::new(), CatalogSearchFacetCounts::default(), None, true, 0)
                .with_facet_coverage(CatalogSearchFacetCoverage::Unavailable),
        );
    }
    let filter = search_filter(request.filters())?;
    let mut cursor = request.after().map(decode_cursor).transpose()?;
    let mut not_loaded = 0u32;
    let mut scanned = 0usize;
    loop {
        let value = fetch_page(reader, request, deadline, filter.as_deref(), cursor.as_ref())?;
        let page = parse_search_page(&value, request, loaded, cursor.as_ref())?;
        scanned = scanned
            .checked_add(page.scanned)
            .ok_or(HttpReaderError::SearchShape { field: "hits.hits" })?;
        if scanned > MAX_SCANNED {
            return Err(HttpReaderError::SearchCannotProveComplete);
        }
        not_loaded = not_loaded.saturating_add(page.not_loaded);
        let complete = page.next.is_none();
        if !page.hits.is_empty() || complete {
            let after = page.next.as_ref().map(encode_cursor).transpose()?;
            deadline.remaining_at(Instant::now()).ok_or(HttpReaderError::SearchDeadline)?;
            return Ok(
                CatalogSearchPage::new(page.hits, CatalogSearchFacetCounts::default(), after, complete, not_loaded)
                    .with_facet_coverage(CatalogSearchFacetCoverage::Unavailable),
            );
        }
        cursor = page.next;
    }
}

fn fetch_page(
    reader: &HttpSnapshotReader,
    request: &CatalogSearchRequest,
    deadline: Deadline,
    filter: Option<&str>,
    cursor: Option<&SearchCursor>,
) -> Result<Value, HttpReaderError> {
    let remaining = deadline.remaining_at(Instant::now()).ok_or(HttpReaderError::SearchDeadline)?;
    let url = format!("{}/api/v1/search/query", reader.endpoint.as_str());
    let mut outbound = reader
        .agent
        .current()
        .get(&url)
        .query("q", escape_query(request.query()))
        .query("size", request.limit().to_string())
        // `id.keyword` is a keyword field and unique entity identity in the pinned table index.
        // Scores still describe native relevance, but result order is this stable identity order.
        .query("sort_field", "id.keyword")
        .query("sort_order", "asc")
        .query("include_source_fields", "fullyQualifiedName")
        .query("include_aggregations", "false")
        .query("track_total_hits", "true");
    if let Some(cursor) = cursor {
        outbound = outbound.query("search_after", &cursor.sort);
    }
    if let Some(filter) = filter {
        outbound = outbound.query("query_filter", filter);
    }

    let mut response = outbound
        .config()
        .timeout_global(Some(remaining))
        .build()
        .header("authorization", reader.bearer())
        .call()
        .map_err(|cause| HttpReaderError::Unreachable {
            entity: "search",
            cause: Box::new(cause),
        })?;
    let status = response.status();
    let cap = reader.bounds.max_response_bytes();
    let hard_ceiling = cap.saturating_add(cap.max(1024));
    let text = response
        .body_mut()
        .with_config()
        .limit(hard_ceiling)
        .read_to_string()
        .map_err(|cause| HttpReaderError::Unreadable {
            entity: "search",
            cause: Box::new(cause),
        })?;
    if text.len() as u64 > cap {
        return Err(HttpReaderError::TooLarge { entity: "search", cap });
    }
    if !status.is_success() {
        return Err(HttpReaderError::SearchRefused {
            status: status.as_u16(),
            detail: super::EndpointMessage::bounded(&text),
        });
    }
    let value: Value = serde_json::from_str(&text).map_err(|cause| HttpReaderError::NotADocument { entity: "search", cause })?;
    Ok(value)
}

fn decode_cursor(raw: &str) -> Result<SearchCursor, HttpReaderError> {
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(raw)
        .map_err(|_bad_base64| HttpReaderError::SearchShape { field: "search cursor" })?;
    let cursor: SearchCursor =
        serde_json::from_slice(&bytes).map_err(|_bad_cursor| HttpReaderError::SearchShape { field: "search cursor" })?;
    if cursor.sort.is_empty() {
        return Err(HttpReaderError::SearchShape {
            field: "search cursor sort",
        });
    }
    Ok(cursor)
}

fn escape_query(query: Option<&str>) -> String {
    let Some(query) = query else {
        return String::from("*");
    };
    let mut escaped = String::new();
    let mut word = String::new();
    let flush_word = |word: &mut String, escaped: &mut String| {
        if matches!(word.as_str(), "AND" | "OR" | "NOT") {
            escaped.push('\\');
        }
        escaped.push_str(word);
        word.clear();
    };
    for ch in query.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            word.push(ch);
        } else {
            flush_word(&mut word, &mut escaped);
            if "\\+-=&|><!(){}[]^\"~*?:/".contains(ch) {
                escaped.push('\\');
            }
            escaped.push(ch);
        }
    }
    flush_word(&mut word, &mut escaped);
    format!("*{escaped}*")
}

fn search_filter(filters: &CatalogSearchFilter) -> Result<Option<String>, HttpReaderError> {
    let mut clauses = Vec::new();
    if let Some(subtype) = filters.subtype() {
        match subtype {
            CatalogSearchSubtype::Table => clauses.push(serde_json::json!({"term":{"tableType":"regular"}})),
            CatalogSearchSubtype::View => clauses.push(serde_json::json!({"term":{"tableType":"view"}})),
            CatalogSearchSubtype::Topic => {
                return Err(HttpReaderError::SearchShape {
                    field: "unsupported topic entity index",
                });
            }
            CatalogSearchSubtype::Container | CatalogSearchSubtype::File | CatalogSearchSubtype::Other => {
                return Err(HttpReaderError::SearchShape {
                    field: "unsupported subtype mapping",
                });
            }
        }
    }
    if let Some(platform) = filters.platform() {
        clauses.push(serde_json::json!({"term":{"serviceType":platform}}));
    }
    if let Some(domain) = filters.domain() {
        clauses.push(serde_json::json!({"term":{"domains.name.keyword":domain}}));
    }
    if let Some(has) = filters.has() {
        let field = match has {
            CatalogSearchFacet::DataContract => {
                return Err(HttpReaderError::SearchShape {
                    field: "unsupported data-contract facet",
                });
            }
            CatalogSearchFacet::ViewDefinition => {
                return Err(HttpReaderError::SearchShape {
                    field: "unsupported view-definition facet",
                });
            }
            CatalogSearchFacet::Lineage => "upstreamLineage",
            CatalogSearchFacet::ColumnLineage => {
                return Err(HttpReaderError::SearchShape {
                    field: "unsupported column-lineage facet",
                });
            }
            CatalogSearchFacet::Domain => "domains",
            CatalogSearchFacet::Incident => {
                return Err(HttpReaderError::SearchShape {
                    field: "unsupported incident facet",
                });
            }
            CatalogSearchFacet::Owner => "owners",
            CatalogSearchFacet::Tag => "tags",
            CatalogSearchFacet::GlossaryTerm => "glossaryTags",
        };
        clauses.push(serde_json::json!({"exists":{"field":field}}));
    }
    Ok((!clauses.is_empty()).then(|| serde_json::json!({"bool":{"filter":clauses}}).to_string()))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the wire score is checked finite and within f32 range before conversion"
)]
fn score_from_wire(value: f64) -> Option<CatalogSearchScore> {
    (value.is_finite() && value.abs() <= f64::from(f32::MAX))
        .then(|| CatalogSearchScore::new(value as f32).ok())
        .flatten()
}

fn parse_search_page(
    value: &Value,
    request: &CatalogSearchRequest,
    loaded: &LoadedSearchMap,
    cursor: Option<&SearchCursor>,
) -> Result<ParsedPage, HttpReaderError> {
    let hits_value = value
        .pointer("/hits/hits")
        .and_then(Value::as_array)
        .ok_or(HttpReaderError::SearchShape { field: "hits.hits" })?;
    if hits_value.len() > usize::from(request.limit()) {
        return Err(HttpReaderError::SearchShape {
            field: "hits.hits exceeds requested size",
        });
    }
    let visible: std::collections::BTreeSet<_> = request.visible_models().iter().collect();
    let mut hits = Vec::new();
    let mut not_loaded = 0u32;
    for raw in hits_value {
        let source = raw.get("_source").ok_or(HttpReaderError::SearchShape {
            field: "hits.hits[]._source",
        })?;
        let fqn = source
            .get("fullyQualifiedName")
            .and_then(Value::as_str)
            .ok_or(HttpReaderError::SearchShape {
                field: "fullyQualifiedName",
            })?;
        let Some(model) = loaded.get(fqn) else {
            not_loaded = not_loaded.saturating_add(1);
            continue;
        };
        if !visible.contains(&model.name) {
            continue;
        }
        let mut hit = CatalogSearchHit::new(model.name.clone(), model.summary.clone());
        if let Some(score) = raw.get("_score").and_then(Value::as_f64).and_then(score_from_wire) {
            hit = hit.with_score(score);
        }
        hits.push(hit);
    }

    // Backend totals drive pagination. Caller-visible counts use only unmapped scanned rows.
    let total = exact_total(value);
    let seen = cursor
        .map_or(0, |previous| previous.seen)
        .checked_add(
            u64::try_from(hits_value.len()).map_err(|_too_many_hits| HttpReaderError::SearchShape { field: "hits.hits" })?,
        )
        .ok_or(HttpReaderError::SearchShape { field: "hits.total" })?;
    if total.is_some_and(|total| total < seen) {
        return Err(HttpReaderError::SearchShape { field: "hits.total" });
    }
    let exhausted = total.is_some_and(|total| total == seen);
    let previous_id = cursor.map(|cursor| cursor.sort.as_str());
    let mut last_id = previous_id;
    for hit in hits_value {
        let values = hit
            .get("sort")
            .and_then(Value::as_array)
            .filter(|values| values.len() == 1)
            .ok_or(HttpReaderError::SearchShape {
                field: "hits.hits[].sort",
            })?;
        let id = values
            .first()
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or(HttpReaderError::SearchShape {
                field: "hits.hits[].sort[0]",
            })?;
        if last_id.is_some_and(|previous| id <= previous) {
            return Err(HttpReaderError::SearchShape {
                field: "hits.hits[].sort is not advancing",
            });
        }
        last_id = Some(id);
    }
    let next = if exhausted {
        None
    } else {
        let sort = last_id
            .filter(|id| Some(*id) != previous_id)
            .ok_or(HttpReaderError::SearchCannotProveComplete)?;
        Some(SearchCursor {
            sort: sort.to_owned(),
            seen,
        })
    };
    Ok(ParsedPage {
        hits,
        not_loaded,
        next,
        scanned: hits_value.len(),
    })
}

fn encode_cursor(cursor: &SearchCursor) -> Result<String, HttpReaderError> {
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(serde_json::to_vec(cursor).map_err(|_not_serializable| HttpReaderError::SearchShape { field: "search cursor" })?);
    if encoded.len() > 4096 {
        return Err(HttpReaderError::SearchShape {
            field: "search cursor size",
        });
    }
    Ok(encoded)
}

fn exact_total(value: &Value) -> Option<u64> {
    let total = value.pointer("/hits/total")?;
    if total.get("relation")?.as_str()? == "eq" {
        total.get("value")?.as_u64()
    } else {
        None
    }
}

impl CatalogSearch for HttpSearchProvider {
    type Error = HttpReaderError;

    fn search(&self, request: &CatalogSearchRequest, deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
        self.reader.search_page(request, deadline, &self.loaded)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use sutura_domain::catalog::{CatalogSearchFilter, CatalogSearchRequest};
    use sutura_domain::model::ModelName;

    use super::{LoadedSearchMap, SearchCursor, escape_query, parse_search_page};
    use crate::http::LoadedSearchModel;

    #[test]
    fn only_absent_query_means_match_all_and_reserved_query_syntax_is_escaped() {
        assert_eq!(escape_query(None), "*");
        assert_eq!(escape_query(Some("*")), "*\\**");
        assert_eq!(escape_query(Some("sales AND *")), "*sales \\AND \\**");
    }

    #[test]
    fn search_page_rejects_oversized_and_nonadvancing_provider_pages() {
        let name = ModelName::parse("orders").expect("valid model");
        let loaded: LoadedSearchMap = BTreeMap::from([(
            "warehouse.default.sales.orders".to_owned(),
            LoadedSearchModel {
                name: name.clone(),
                summary: String::new(),
            },
        )]);
        let request =
            CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 1, None, vec![name]).expect("valid request");
        let hit = serde_json::json!({
            "_source":{"fullyQualifiedName":"warehouse.default.sales.orders"},
            "sort":["same-id"]
        });
        let oversized = serde_json::json!({"hits":{"total":{"value":2,"relation":"eq"},"hits":[hit.clone(),hit]}});
        let error = parse_search_page(&oversized, &request, &loaded, None).unwrap_err();
        assert!(matches!(error, crate::http::HttpReaderError::SearchShape { .. }));

        let page = serde_json::json!({"hits":{"total":{"value":3,"relation":"eq"},"hits":[hit]}});
        let cursor = SearchCursor {
            sort: String::from("same-id"),
            seen: 1,
        };
        let error = parse_search_page(&page, &request, &loaded, Some(&cursor)).unwrap_err();
        assert!(matches!(error, crate::http::HttpReaderError::SearchShape { .. }));
    }
}
