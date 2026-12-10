//! Search metadata from the loaded snapshot.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use sutura_domain::catalog::{
    CatalogSearchError, CatalogSearchFacet, CatalogSearchFacetCounts, CatalogSearchHit, CatalogSearchPage, CatalogSearchRequest,
    CatalogSearchSubtype, Model,
};
use sutura_domain::warehouse::deadline::Deadline;

/// Search one catalog's loaded models and count facets over the visible matches.
pub fn search_loaded<'a>(
    models: impl IntoIterator<Item = &'a Model>,
    request: &CatalogSearchRequest,
    deadline: Deadline,
) -> Result<CatalogSearchPage, CatalogSearchError> {
    let visible: BTreeSet<_> = request.visible_models().iter().collect();
    let needle = request.query().map(str::to_lowercase);
    let filters = request.filters();
    let start = request
        .after()
        .map_or(Ok(0usize), str::parse)
        .map_err(|_invalid_offset| CatalogSearchError::BadRequest)?;
    let end = start.saturating_add(usize::from(request.limit()));
    let mut matched = Vec::new();
    for model in models {
        if deadline.remaining_at(Instant::now()).is_none() {
            return Err(CatalogSearchError::DeadlineExceeded);
        }
        if !visible.contains(model.name()) || needle.as_deref().is_some_and(|needle| !model_matches_text(model, needle)) {
            continue;
        }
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
            matched.push((model, subtype, source, facets));
        }
    }
    matched.sort_unstable_by(|left, right| left.0.name().cmp(right.0.name()));
    if start > matched.len() {
        return Err(CatalogSearchError::BadRequest);
    }
    let complete = end >= matched.len();
    let mut subtypes = BTreeMap::new();
    let mut platforms = BTreeMap::new();
    let mut domains = BTreeMap::new();
    let mut presence = BTreeMap::new();
    let mut hits = Vec::new();
    for (index, (model, subtype, source, facets)) in matched.into_iter().enumerate() {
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
            hits.push(
                CatalogSearchHit::new(model.name().clone(), excerpt(model.description())).with_facets(
                    Some(subtype),
                    source.map(str::to_owned),
                    model.facets().domains().first().cloned(),
                    facets,
                ),
            );
        }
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

fn model_matches_text(model: &Model, needle: &str) -> bool {
    let contains = |text: &str| text.to_lowercase().contains(needle);
    contains(model.name().as_str())
        || contains(model.description())
        || model
            .columns()
            .any(|column| contains(column.name().as_str()) || contains(column.description()))
        || model.metadata_columns().iter().any(|column| {
            contains(column.name().as_str())
                || column.description().is_some_and(contains)
                || column.tags().any(contains)
                || column.terms().any(contains)
        })
        || model.tags().any(contains)
        || model.terms().iter().any(|term| contains(term))
        || model.owners().iter().any(|owner| contains(owner))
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
}
