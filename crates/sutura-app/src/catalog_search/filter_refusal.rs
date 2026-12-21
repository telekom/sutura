use super::ProviderResult;
use super::preflight::visible_for;
use super::{InvalidFilterRefusal, SearchError, SearchProvider};
use sutura_domain::catalog::{CatalogSearchPage, CatalogSearchRefusal, CatalogSearchRequest};

type ProviderRequest<'a> = (&'a SearchProvider, CatalogSearchRequest);

pub(super) fn active_provider_requests<'a>(
    providers: &[&'a SearchProvider],
    visibility: &crate::catalog_search_cursor::ProviderVisibility,
    scoped_request: &CatalogSearchRequest,
    active: &std::collections::BTreeMap<String, Option<String>>,
) -> Result<Vec<ProviderRequest<'a>>, SearchError> {
    providers
        .iter()
        .filter_map(|provider| {
            active.get(provider.name()).map(|after| {
                CatalogSearchRequest::new(
                    scoped_request.query().map(String::from),
                    scoped_request.filters().clone(),
                    scoped_request.limit(),
                    after.clone(),
                    visible_for(visibility, provider.name()).to_vec(),
                )
                .map(|request| (*provider, request))
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(SearchError::from)
}

pub(super) fn append_inactive_filter_refusals(
    providers: &[&SearchProvider],
    visibility: &crate::catalog_search_cursor::ProviderVisibility,
    request: &CatalogSearchRequest,
    results: &mut Vec<(String, ProviderResult)>,
) -> Result<(), SearchError> {
    for provider in providers {
        if results.iter().any(|(name, _)| name == provider.name()) {
            continue;
        }
        let visible = visible_for(visibility, provider.name()).to_vec();
        if visible.is_empty() {
            continue;
        }
        let request = CatalogSearchRequest::new(
            request.query().map(String::from),
            request.filters().clone(),
            request.limit(),
            None,
            visible,
        )?;
        if let Some(refusal @ CatalogSearchRefusal::InvalidFilter { .. }) = provider.search.refusal(&request) {
            results.push((String::from(provider.name()), ProviderResult::Refused(refusal)));
        }
    }
    Ok(())
}

#[cfg(test)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "keeps the existing helper signature available to base-compatible regression cells"
)]
pub(super) fn retain_valid_filter_refusals(
    refusals: Vec<InvalidFilterRefusal>,
    known_values: std::collections::BTreeSet<String>,
    authoritative: bool,
    request: &CatalogSearchRequest,
    active: &mut std::collections::BTreeMap<String, Option<String>>,
    pages: &mut Vec<(String, CatalogSearchPage)>,
) -> Result<(), SearchError> {
    drop(retain_valid_filter_refusals_with_failures(
        refusals,
        &known_values,
        authoritative,
        request,
        active,
        pages,
    )?);
    Ok(())
}

pub(super) fn retain_valid_filter_refusals_with_failures(
    refusals: Vec<InvalidFilterRefusal>,
    known_values: &std::collections::BTreeSet<String>,
    authoritative: bool,
    request: &CatalogSearchRequest,
    active: &mut std::collections::BTreeMap<String, Option<String>>,
    pages: &mut Vec<(String, CatalogSearchPage)>,
) -> Result<Vec<InvalidFilterRefusal>, SearchError> {
    if refusals.is_empty() {
        return Ok(Vec::new());
    }
    let mut unresolved = Vec::new();
    let mut platforms = Vec::new();
    for (name, field, values) in refusals {
        active.remove(&name);
        if field == "platform" {
            platforms.push((name, values));
        } else {
            unresolved.push((name, field, values));
        }
    }
    if platforms.is_empty() {
        return Ok(unresolved);
    }
    let mut allowed = known_values.clone();
    allowed.extend(platforms.iter().flat_map(|(_, values)| {
        values
            .iter()
            .map(|value| canonical_filter_value("platform", value).to_owned())
    }));
    let requested = request.filters().platform();
    if authoritative && requested.is_none_or(|value| !allowed.contains(canonical_filter_value("platform", value))) {
        return Err(SearchError::InvalidFilter {
            field: "platform",
            allowed_values: allowed.into_iter().take(32).collect(),
        });
    }
    for (name, values) in platforms {
        if !authoritative && requested.is_none_or(|value| !allowed.contains(canonical_filter_value("platform", value))) {
            unresolved.push((name, "platform", values));
        } else {
            pages.push((
                name,
                CatalogSearchPage::new(
                    Vec::new(),
                    sutura_domain::catalog::CatalogSearchFacetCounts::default(),
                    None,
                    true,
                    0,
                ),
            ));
        }
    }
    Ok(unresolved)
}

pub(crate) fn canonical_filter_value<'a>(field: &str, value: &'a str) -> &'a str {
    match field {
        "platform" => value.strip_prefix("urn:li:dataPlatform:").unwrap_or(value),
        _ => value,
    }
}
