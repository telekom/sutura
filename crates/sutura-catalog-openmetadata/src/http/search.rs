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

#[derive(Serialize, Deserialize)]
struct SearchCursor {
    sort: Vec<Value>,
    seen: u64,
}

pub(super) fn search_page(
    reader: &HttpSnapshotReader,
    request: &CatalogSearchRequest,
    deadline: Deadline,
    loaded: &LoadedSearchMap,
) -> Result<CatalogSearchPage, HttpReaderError> {
    let remaining = deadline.remaining_at(Instant::now()).ok_or(HttpReaderError::SearchDeadline)?;
    let cursor = request.after().map(decode_cursor).transpose()?;
    let filter = search_filter(request.filters())?;
    let url = format!("{}/api/v1/search/query", reader.endpoint.as_str());
    let mut outbound = reader
        .agent
        .current()
        .get(&url)
        .query("q", escape_query(request.query().unwrap_or("*")))
        .query("size", request.limit().to_string())
        // `id.keyword` is a keyword field and unique entity identity in the pinned table index.
        // Scores still describe native relevance, but result order is this stable identity order.
        .query("sort_field", "id.keyword")
        .query("sort_order", "asc")
        .query("include_aggregations", "false")
        .query("track_total_hits", "true");
    if let Some(cursor) = &cursor {
        for value in &cursor.sort {
            let raw = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
            outbound = outbound.query("search_after", raw);
        }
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
    parse_search_page(&value, request, loaded, cursor.as_ref())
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

fn escape_query(query: &str) -> String {
    if query == "*" {
        return String::from("*");
    }
    let escaped: String = query
        .chars()
        .flat_map(|ch| {
            if "\\+-=&|><!(){}[]^\"~*?:/".contains(ch) {
                vec!['\\', ch]
            } else {
                vec![ch]
            }
        })
        .collect();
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
) -> Result<CatalogSearchPage, HttpReaderError> {
    let hits_value = value
        .pointer("/hits/hits")
        .and_then(Value::as_array)
        .ok_or(HttpReaderError::SearchShape { field: "hits.hits" })?;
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
            not_loaded = not_loaded.saturating_add(1);
            continue;
        }
        let mut hit = CatalogSearchHit::new(model.name.clone(), model.summary.clone());
        if let Some(score) = raw.get("_score").and_then(Value::as_f64).and_then(score_from_wire) {
            hit = hit.with_score(score);
        }
        hits.push(hit);
    }

    // `not_loaded` counts only this provider page's backend hits excluded by exact loaded FQN or
    // caller visibility. OpenMetadata totals and aggregations are global, so they never become
    // caller-visible counts or facet data here.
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
    let sort = hits_value
        .last()
        .and_then(|hit| hit.get("sort"))
        .and_then(Value::as_array)
        .cloned()
        .filter(|sort| !sort.is_empty());
    let complete = exhausted;
    let after = if complete {
        None
    } else {
        let sort = sort.ok_or(HttpReaderError::SearchCannotProveComplete)?;
        let next = SearchCursor { sort, seen };
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&next).map_err(|_not_serializable| HttpReaderError::SearchShape { field: "search cursor" })?,
        );
        if encoded.len() > 4096 {
            return Err(HttpReaderError::SearchShape {
                field: "search cursor size",
            });
        }
        Some(encoded)
    };
    // OpenMetadata's response aggregations are global, not scoped to the loaded FQNs and caller
    // visibility. This provider returns empty facet counts rather than exposing those totals.
    Ok(
        CatalogSearchPage::new(hits, CatalogSearchFacetCounts::default(), after, complete, not_loaded)
            .with_facet_coverage(CatalogSearchFacetCoverage::Unavailable),
    )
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
