//! Search metadata from the loaded snapshot.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use sutura_domain::catalog::{
    CatalogSearchError, CatalogSearchFacet, CatalogSearchFacetCounts, CatalogSearchHit, CatalogSearchPage, CatalogSearchRequest,
    CatalogSearchScore, CatalogSearchSubtype, Model,
};
use sutura_domain::warehouse::deadline::Deadline;

const BM25_K1: f64 = 1.2;
const BM25_B: f64 = 0.75;

struct SearchDocument<'a> {
    model: &'a Model,
    terms: BTreeMap<String, usize>,
    length: usize,
}

/// Search one catalog's loaded models and count facets over the visible matches.
pub fn search_loaded<'a>(
    models: impl IntoIterator<Item = &'a Model>,
    request: &CatalogSearchRequest,
    deadline: Deadline,
) -> Result<CatalogSearchPage, CatalogSearchError> {
    let visible: BTreeSet<_> = request.visible_models().iter().collect();
    let query_terms: BTreeSet<_> = request
        .query()
        .map_or_else(BTreeSet::new, |query| normalized_terms(query).into_iter().collect());
    let query_set: BTreeSet<_> = query_terms.iter().map(String::as_str).collect();
    let filters = request.filters();
    let start = request
        .after()
        .map_or(Ok(0usize), str::parse)
        .map_err(|_invalid_offset| CatalogSearchError::BadRequest)?;
    let end = start.saturating_add(usize::from(request.limit()));
    let mut documents = Vec::new();
    for model in models {
        if deadline.remaining_at(Instant::now()).is_none() {
            return Err(CatalogSearchError::DeadlineExceeded);
        }
        if !visible.contains(model.name()) {
            continue;
        }
        let mut terms = BTreeMap::new();
        let mut length = 0usize;
        if !query_set.is_empty() {
            visit_search_text(model, |text| add_terms(text, &query_set, &mut terms, &mut length));
        }
        documents.push(SearchDocument { model, terms, length });
    }

    let mut document_frequency = BTreeMap::new();
    let mut total_length = 0usize;
    for document in &documents {
        if deadline.remaining_at(Instant::now()).is_none() {
            return Err(CatalogSearchError::DeadlineExceeded);
        }
        total_length = total_length.saturating_add(document.length);
        for term in document.terms.keys() {
            *document_frequency.entry(term.as_str()).or_insert(0usize) += 1;
        }
    }
    #[expect(
        clippy::cast_precision_loss,
        clippy::float_arithmetic,
        reason = "BM25 corpus averages use bounded loaded metadata counts"
    )]
    let average_length = if documents.is_empty() {
        0.0
    } else {
        total_length as f64 / documents.len() as f64
    };
    let mut matched = Vec::new();
    for document in &documents {
        if deadline.remaining_at(Instant::now()).is_none() {
            return Err(CatalogSearchError::DeadlineExceeded);
        }
        let score = if request.query().is_some() {
            if query_terms.is_empty() {
                continue;
            }
            let score = bm25_score(document, &query_terms, &document_frequency, documents.len(), average_length);
            if score <= 0.0 {
                continue;
            }
            #[expect(
                clippy::cast_possible_truncation,
                reason = "BM25 scores are bounded to the public f32 score range"
            )]
            Some(CatalogSearchScore::new(score.min(f64::from(f32::MAX)) as f32)?)
        } else {
            None
        };
        if deadline.remaining_at(Instant::now()).is_none() {
            return Err(CatalogSearchError::DeadlineExceeded);
        }
        let model = document.model;
        let subtype = search_subtype(model);
        let source = model.source().map(sutura_domain::model::SourceName::as_str);
        let domains = model.facets().domains();
        let facets = present_facets(model);
        if filters.subtype().is_none_or(|wanted| wanted == subtype)
            && filters.platform().is_none_or(|wanted| Some(wanted) == source)
            && filters
                .domain()
                .is_none_or(|wanted| domains.iter().any(|value| value == wanted))
            && filters.has().is_none_or(|wanted| facets.contains(&wanted))
        {
            matched.push((model, subtype, source, facets, score));
        }
    }
    matched.sort_unstable_by(|left, right| match (left.4, right.4) {
        (Some(left_score), Some(right_score)) => right_score
            .get()
            .total_cmp(&left_score.get())
            .then_with(|| left.0.name().cmp(right.0.name())),
        _ => left.0.name().cmp(right.0.name()),
    });
    if start > matched.len() {
        return Err(CatalogSearchError::BadRequest);
    }
    let complete = end >= matched.len();
    let mut subtypes = BTreeMap::new();
    let mut platforms = BTreeMap::new();
    let mut domains = BTreeMap::new();
    let mut presence = BTreeMap::new();
    let mut hits = Vec::new();
    for (index, (model, subtype, source, facets, score)) in matched.into_iter().enumerate() {
        if deadline.remaining_at(Instant::now()).is_none() {
            return Err(CatalogSearchError::DeadlineExceeded);
        }
        *subtypes.entry(subtype).or_insert(0) += 1;
        if let Some(source) = source {
            *platforms.entry(source.to_owned()).or_insert(0) += 1;
        }
        for domain in model.facets().domains() {
            *domains.entry(domain.clone()).or_insert(0) += 1;
        }
        for facet in &facets {
            *presence.entry(*facet).or_insert(0) += 1;
        }
        if (start..end).contains(&index) {
            let mut hit = CatalogSearchHit::new(model.name().clone(), excerpt(model.description())).with_facets(
                Some(subtype),
                source.map(str::to_owned),
                model.facets().domains().first().cloned(),
                facets,
            );
            if let Some(score) = score {
                hit = hit.with_score(score);
            }
            hits.push(hit);
        }
    }
    if deadline.remaining_at(Instant::now()).is_none() {
        return Err(CatalogSearchError::DeadlineExceeded);
    }
    Ok(CatalogSearchPage::new(
        hits,
        CatalogSearchFacetCounts::new(subtypes, platforms, domains, presence),
        (!complete).then(|| end.to_string()),
        complete,
        0,
    ))
}

fn present_facets(model: &Model) -> Vec<CatalogSearchFacet> {
    use CatalogSearchFacet as Facet;
    [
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
    .collect()
}

fn search_subtype(model: &Model) -> CatalogSearchSubtype {
    model
        .view_facets()
        .subtypes()
        .iter()
        .find_map(|value| match value.to_ascii_lowercase().as_str() {
            "table" | "dataset" => Some(CatalogSearchSubtype::Table),
            "view" => Some(CatalogSearchSubtype::View),
            "topic" => Some(CatalogSearchSubtype::Topic),
            "container" => Some(CatalogSearchSubtype::Container),
            "file" => Some(CatalogSearchSubtype::File),
            _ => None,
        })
        .unwrap_or_else(|| {
            if model.table().as_metadata_only_name().is_some() {
                CatalogSearchSubtype::Other
            } else {
                CatalogSearchSubtype::Table
            }
        })
}

fn normalized_terms(text: &str) -> Vec<String> {
    text.split(|character: char| !character.is_alphanumeric() && character != '_')
        .filter(|term| term.chars().any(char::is_alphanumeric))
        .map(str::to_lowercase)
        .collect()
}

fn visit_search_text(model: &Model, mut visit: impl FnMut(&str)) {
    visit(model.name().as_str());
    visit(model.description());
    for column in model.columns() {
        visit(column.name().as_str());
        visit(column.description());
    }
    for column in model.metadata_columns() {
        visit(column.name().as_str());
        if let Some(description) = column.description() {
            visit(description);
        }
        for tag in column.tags() {
            visit(tag);
        }
        for term in column.terms() {
            visit(term);
        }
    }
    for tag in model.tags() {
        visit(tag);
    }
    for term in model.terms() {
        visit(term);
    }
    for owner in model.owners() {
        visit(owner);
    }
}

fn add_terms(text: &str, query: &BTreeSet<&str>, terms: &mut BTreeMap<String, usize>, length: &mut usize) {
    for term in text.split(|character: char| !character.is_alphanumeric() && character != '_') {
        if !term.chars().any(char::is_alphanumeric) {
            continue;
        }
        *length = length.saturating_add(1);
        let normalized = term.to_lowercase();
        if query.contains(normalized.as_str()) {
            *terms.entry(normalized).or_default() += 1;
        }
    }
}

#[expect(
    clippy::cast_precision_loss,
    clippy::float_arithmetic,
    clippy::imprecise_flops,
    clippy::suboptimal_flops,
    reason = "BM25 is defined over floating point term frequencies and corpus statistics"
)]
fn bm25_score(
    document: &SearchDocument<'_>,
    query: &BTreeSet<String>,
    document_frequency: &BTreeMap<&str, usize>,
    document_count: usize,
    average_length: f64,
) -> f64 {
    query
        .iter()
        .filter_map(|term| {
            let frequency = *document.terms.get(term)? as f64;
            let df = *document_frequency.get(term.as_str()).unwrap_or(&0) as f64;
            let n = document_count as f64;
            let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
            let normalization = 1.0 - BM25_B + BM25_B * document.length as f64 / average_length.max(1.0);
            Some(idf * frequency * (BM25_K1 + 1.0) / (frequency + BM25_K1 * normalization))
        })
        .sum()
}

fn excerpt(text: &str) -> String {
    text.chars().take(240).collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sutura_domain::catalog::{CatalogSearchFilter, Description};
    use sutura_domain::model::{ModelName, SourceName, TableName};
    use sutura_domain::warehouse::deadline::Budget;

    use super::*;

    #[test]
    fn loaded_search_pages_only_visible_matches_and_counts_the_same_facets() {
        let model = |name| {
            Model::new(
                ModelName::parse(name).expect("a model name"),
                SourceName::parse("local").expect("a source name"),
                TableName::parse(name).expect("a table name"),
                Vec::<sutura_domain::catalog::Column>::new(),
                Description::parse("Order history").expect("a description"),
            )
        };
        let models = [model("orders_eu"), model("orders_secret"), model("orders_apac")];
        let visible = vec![models[0].name().clone(), models[2].name().clone()];
        let request = |after| {
            CatalogSearchRequest::new(
                Some("history".into()),
                CatalogSearchFilter::default(),
                1,
                after,
                visible.clone(),
            )
            .expect("valid search")
        };
        let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("a budget"));
        let first = search_loaded(&models, &request(None), deadline).expect("first page");
        assert_eq!(first.hits()[0].name().as_str(), "orders_apac");
        assert_eq!(first.facets().subtypes().get(&CatalogSearchSubtype::Table), Some(&2));
        let next = first.after().expect("a second page exists");
        let second = search_loaded(&models, &request(Some(next.to_owned())), deadline).expect("second page");
        assert_eq!(second.hits()[0].name().as_str(), "orders_eu");
        assert_eq!(second.facets(), first.facets());
        assert_eq!(second.not_loaded(), 0);
        assert!(second.complete());
    }

    #[test]
    fn loaded_search_uses_visible_whole_token_bm25_and_stable_pages() {
        let model = |name: &str, description: &str| {
            Model::new(
                ModelName::parse(name).expect("a model name"),
                SourceName::parse("local").expect("a source name"),
                TableName::parse(name).expect("a table name"),
                Vec::<sutura_domain::catalog::Column>::new(),
                Description::parse(description).expect("a description"),
            )
        };
        let models = [
            model("a_partial", "marker"),
            model("b_best", "needle marker"),
            model("z_secret", "needle needle needle marker"),
            model("catalog", "unrelated"),
            model("search_fixture", "unrelated"),
        ];
        let visible = vec![
            models[0].name().clone(),
            models[1].name().clone(),
            models[3].name().clone(),
            models[4].name().clone(),
        ];
        let request = |query: Option<&str>, after: Option<String>| {
            CatalogSearchRequest::new(
                query.map(str::to_owned),
                CatalogSearchFilter::default(),
                1,
                after,
                visible.clone(),
            )
            .expect("valid search")
        };
        let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("a budget"));
        let all = search_loaded(&models, &request(Some("needle marker"), None), deadline).expect("first page");
        assert_eq!(all.hits().len(), 1);
        assert_eq!(all.hits()[0].name().as_str(), "b_best");
        assert!(
            all.hits()[0]
                .score()
                .is_some_and(|score| score.get().is_finite() && score.get() > 0.0)
        );
        assert_eq!(all.facets().subtypes().get(&CatalogSearchSubtype::Table), Some(&2));
        let next = all.after().expect("second visible match");
        let second =
            search_loaded(&models, &request(Some("needle marker"), Some(next.to_owned())), deadline).expect("second page");
        assert_eq!(second.hits()[0].name().as_str(), "a_partial");
        assert!(second.complete());
        assert_eq!(
            search_loaded(&models, &request(Some("needle needle marker"), None), deadline)
                .expect("deduplicated query")
                .hits()[0]
                .score(),
            all.hits()[0].score()
        );

        for (query, expected) in [("cat", None), ("search_fixture", Some("search_fixture")), ("!!!", None)] {
            let result = search_loaded(&models, &request(Some(query), None), deadline).expect("token search");
            assert_eq!(result.hits().first().map(|hit| hit.name().as_str()), expected);
        }
        let without_hidden = search_loaded(
            [&models[0], &models[1], &models[3], &models[4]],
            &request(Some("needle marker"), None),
            deadline,
        )
        .expect("visible corpus");
        assert_eq!(without_hidden.hits()[0].score(), all.hits()[0].score());
    }
}
