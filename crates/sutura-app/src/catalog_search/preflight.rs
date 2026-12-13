use super::{KnownFilterValues, ProviderFailure, ProviderFailureReason, SearchError, SearchProvider, canonical_filter_value};
use sutura_domain::catalog::{CatalogSearchRefusal, CatalogSearchRequest};

pub(super) fn collect_known_filter_values(
    providers: &[&SearchProvider],
    request: &CatalogSearchRequest,
    visibility: &crate::catalog_search_cursor::ProviderVisibility,
) -> Result<KnownFilterValues, SearchError> {
    let mut values = std::collections::BTreeSet::new();
    if request.filters().platform().is_none() {
        return Ok(KnownFilterValues {
            values,
            authoritative: true,
        });
    }
    let mut authoritative = true;
    for provider in providers {
        let visible = visible_for(visibility, provider.name()).to_vec();
        let inventory_request = CatalogSearchRequest::new(
            request.query().map(String::from),
            request.filters().clone(),
            request.limit(),
            None,
            visible,
        )?;
        match provider.search.known_filter_values(&inventory_request, "platform") {
            Some(known) => values.extend(known.iter().map(|value| canonical_filter_value("platform", value).to_owned())),
            None => authoritative = false,
        }
    }
    Ok(KnownFilterValues { values, authoritative })
}

pub(super) fn collect_configuration_refusals(
    providers: &[&SearchProvider],
    request: &CatalogSearchRequest,
    visibility: &crate::catalog_search_cursor::ProviderVisibility,
) -> Result<Vec<ProviderFailure>, SearchError> {
    let mut failures = Vec::new();
    for provider in providers {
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
        if let Some(CatalogSearchRefusal::FacetNotConfigured { setting, .. }) = provider.search.refusal(&request) {
            failures.push(ProviderFailure {
                catalog: provider.name().to_owned(),
                failure: ProviderFailureReason::FacetNotConfigured { setting },
            });
        }
    }
    Ok(failures)
}

pub(super) fn visible_for<'a>(
    visibility: &'a crate::catalog_search_cursor::ProviderVisibility,
    catalog: &str,
) -> &'a [sutura_domain::model::ModelName] {
    visibility
        .iter()
        .find(|(name, _)| name == catalog)
        .map_or(&[], |(_, names)| names.as_slice())
}
