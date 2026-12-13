//! Parallel search over catalog providers. Providers receive the same absolute deadline.

use std::sync::Arc;
use std::time::Instant;

use crate::catalog_search_cursor::RetryableFailure;

mod provider_failure;
pub use provider_failure::ProviderFailureReason;

use sutura_domain::catalog::{
    CatalogSearch, CatalogSearchFacetCoverage, CatalogSearchPage, CatalogSearchRefusal, CatalogSearchRequest,
};
use sutura_domain::warehouse::deadline::Deadline;

/// A validated search request with its transport-independent pagination options.
#[derive(Debug)]
pub struct SearchInput {
    request: CatalogSearchRequest,
    catalogs: Option<Vec<String>>,
    order: crate::catalog_search_merge::MergeOrder,
    after: Option<String>,
}

impl SearchInput {
    pub fn new(
        query: Option<String>,
        filters: sutura_domain::catalog::CatalogSearchFilter,
        limit: Option<u16>,
        catalogs: Option<Vec<String>>,
        order: Option<crate::catalog_search_merge::MergeOrder>,
        after: Option<String>,
    ) -> Result<Self, sutura_domain::catalog::CatalogSearchError> {
        Ok(Self {
            request: CatalogSearchRequest::new(query, filters, limit.unwrap_or(50), None, Vec::new())?,
            catalogs,
            order: order.unwrap_or(crate::catalog_search_merge::MergeOrder::Grouped),
            after,
        })
    }

    #[must_use]
    pub const fn request(&self) -> &CatalogSearchRequest {
        &self.request
    }

    #[must_use]
    pub fn catalogs(&self) -> Option<&[String]> {
        self.catalogs.as_deref()
    }

    #[must_use]
    pub fn after(&self) -> Option<&str> {
        self.after.as_deref()
    }

    #[must_use]
    pub const fn order(&self) -> crate::catalog_search_merge::MergeOrder {
        self.order
    }
}

/// One configured provider. Inputs are supplied in descending precedence order.
#[derive(Clone)]
pub struct SearchProvider {
    name: String,
    search: Arc<dyn ErasedSearch>,
}

type ProviderError = Box<dyn core::error::Error + Send + Sync>;
type InvalidFilterRefusal = (String, &'static str, Vec<String>);

trait ErasedSearch: Send + Sync {
    fn search(&self, request: &CatalogSearchRequest, deadline: Deadline) -> Result<CatalogSearchPage, ProviderError>;
    fn refusal(&self, request: &CatalogSearchRequest) -> Option<CatalogSearchRefusal>;
    fn known_filter_values(&self, request: &CatalogSearchRequest, field: &'static str) -> Option<Vec<String>>;
    fn loaded_platform_count(&self, platform: &str, visible: &[sutura_domain::model::ModelName]) -> Option<u32>;
}

impl<P: CatalogSearch> ErasedSearch for P {
    fn search(&self, request: &CatalogSearchRequest, deadline: Deadline) -> Result<CatalogSearchPage, ProviderError> {
        CatalogSearch::search(self, request, deadline).map_err(|cause| Box::new(cause) as ProviderError)
    }

    fn refusal(&self, request: &CatalogSearchRequest) -> Option<CatalogSearchRefusal> {
        CatalogSearch::refusal(self, request)
    }

    fn known_filter_values(&self, request: &CatalogSearchRequest, field: &'static str) -> Option<Vec<String>> {
        CatalogSearch::known_filter_values(self, request, field)
    }

    fn loaded_platform_count(&self, platform: &str, visible: &[sutura_domain::model::ModelName]) -> Option<u32> {
        CatalogSearch::loaded_platform_count(self, platform, visible)
    }
}

impl SearchProvider {
    #[must_use]
    pub fn new<P>(name: String, search: Arc<P>) -> Self
    where
        P: CatalogSearch + 'static,
    {
        Self { name, search }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// A provider's result, kept separate so a failed provider cannot appear as an empty result.
pub enum ProviderResult {
    Page(CatalogSearchPage),
    Refused(CatalogSearchRefusal),
    Unavailable,
    DeadlineExceeded,
}

/// Search all selected providers concurrently and retain their precedence order.
///
/// A provider must honor the deadline; the synchronous port cannot interrupt a provider that does
/// not return. No provider error text is returned to the caller.
#[must_use]
#[expect(clippy::needless_collect, reason = "all workers must start before any join")]
pub fn fan_out(requests: &[(&SearchProvider, CatalogSearchRequest)], deadline: Deadline) -> Vec<(String, ProviderResult)> {
    std::thread::scope(|scope| {
        let workers: Vec<_> = requests
            .iter()
            .map(|(provider, request)| {
                let worker = scope.spawn(move || {
                    if deadline.remaining_at(Instant::now()).is_none() {
                        return ProviderResult::DeadlineExceeded;
                    }
                    if request.visible_models().is_empty() {
                        return ProviderResult::Page(CatalogSearchPage::new(
                            Vec::new(),
                            sutura_domain::catalog::CatalogSearchFacetCounts::default(),
                            None,
                            true,
                            0,
                        ));
                    }
                    if let Some(refusal) = provider.search.refusal(request) {
                        return ProviderResult::Refused(refusal);
                    }
                    let result = provider.search.search(request, deadline);
                    if deadline.remaining_at(Instant::now()).is_none() {
                        return ProviderResult::DeadlineExceeded;
                    }
                    match result {
                        Ok(page) if page.fits_request(request) => ProviderResult::Page(page),
                        _ => ProviderResult::Unavailable,
                    }
                });
                (provider.name.clone(), worker)
            })
            .collect();
        workers
            .into_iter()
            .map(|(name, worker)| (name, worker.join().unwrap_or(ProviderResult::Unavailable)))
            .collect()
    })
}

/// Checked sum of catalog-local facet counts. Per-catalog counts remain available on each page.
#[derive(Debug, thiserror::Error)]
#[error("catalog search facet counts exceed their bound")]
pub struct FacetOverflow;

pub fn sum_facets<'a>(
    pages: impl IntoIterator<Item = &'a CatalogSearchPage>,
) -> Result<sutura_domain::catalog::CatalogSearchFacetCounts, FacetOverflow> {
    use std::collections::BTreeMap;
    use sutura_domain::catalog::CatalogSearchFacetCounts;

    fn add<K>(target: &mut BTreeMap<K, u32>, source: &BTreeMap<K, u32>) -> Result<(), FacetOverflow>
    where
        K: Ord + Clone,
    {
        for (key, value) in source {
            let count = target.entry(key.clone()).or_default();
            *count = count.checked_add(*value).ok_or(FacetOverflow)?;
        }
        Ok(())
    }

    let mut subtypes = BTreeMap::new();
    let mut platforms = BTreeMap::new();
    let mut domains = BTreeMap::new();
    let mut has = BTreeMap::new();
    for page in pages {
        let facets = page.facets();
        add(&mut subtypes, facets.subtypes())?;
        add(&mut platforms, facets.platforms())?;
        add(&mut domains, facets.domains())?;
        add(&mut has, facets.has())?;
    }
    Ok(CatalogSearchFacetCounts::new(subtypes, platforms, domains, has))
}

/// One failed provider and a reason safe to return to a caller.
#[derive(serde::Serialize)]
pub struct ProviderFailure {
    catalog: String,
    #[serde(flatten)]
    failure: ProviderFailureReason,
}

/// Facet coverage and counts from one provider.
#[derive(serde::Serialize)]
pub struct CatalogFacets {
    catalog: String,
    counts: sutura_domain::catalog::CatalogSearchFacetCounts,
    coverage: sutura_domain::catalog::CatalogSearchFacetCoverage,
    /// Caller-visible loaded models on the requested platform, independent of search matches.
    loaded_platform_count: Option<u32>,
}

/// One federated page. `complete` is false if any selected provider failed.
#[derive(serde::Serialize)]
pub struct FederatedPage {
    hits: Vec<crate::catalog_search_merge::MergedHit>,
    facets: sutura_domain::catalog::CatalogSearchFacetCounts,
    facet_coverage: sutura_domain::catalog::CatalogSearchFacetCoverage,
    per_catalog: Vec<CatalogFacets>,
    failed: Vec<ProviderFailure>,
    complete: bool,
    /// Unmapped native rows scanned for this page; excludes loaded rows hidden by audience.
    not_loaded: u32,
    after: Option<String>,
}

impl FederatedPage {
    pub(crate) fn set_queryable(&mut self, names: &std::collections::BTreeSet<sutura_domain::model::ModelName>) {
        for hit in &mut self.hits {
            hit.set_queryable(names);
        }
    }

    /// Remove provider prose when the deployment withholds catalog prose.
    pub fn omit_prose(&mut self) {
        for hit in &mut self.hits {
            hit.omit_prose();
        }
    }
}

/// A malformed request, untrusted cursor, or a result that exceeds its bound.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    #[error("catalog search is unavailable for this snapshot")]
    Unavailable,
    #[error("catalog search request is invalid")]
    InvalidRequest,
    #[error("catalog search {field} filter is invalid; caller-visible values: {allowed_values:?}")]
    InvalidFilter {
        field: &'static str,
        allowed_values: Vec<String>,
    },
    #[error(transparent)]
    BadRequest(#[from] sutura_domain::catalog::CatalogSearchError),
    #[error(transparent)]
    Cursor(#[from] crate::catalog_search_cursor::CursorError),
    #[error(transparent)]
    CursorInput(crate::catalog_search_cursor::CursorError),
    #[error(transparent)]
    Facets(#[from] FacetOverflow),
}

/// How a transport should report a search error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchErrorClass {
    /// A malformed request belongs on the protocol's request-error channel.
    InvalidRequest,
    /// Search is unavailable for this snapshot.
    Unavailable,
    /// The deployment could not construct or process a result.
    Internal,
}

#[derive(Default)]
struct CollectedSearchResults {
    pages: Vec<(String, CatalogSearchPage)>,
    failed: Vec<(String, RetryableFailure)>,
}

struct KnownFilterValues {
    values: std::collections::BTreeSet<String>,
    authoritative: bool,
}

fn collect_known_filter_values(
    providers: &[&SearchProvider],
    request: &CatalogSearchRequest,
    identities: &crate::catalog_search_identity::ScopedSearchIdentities,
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
        let visible = identities.visible_for(provider.name());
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

fn collect_configuration_refusals(
    providers: &[&SearchProvider],
    request: &CatalogSearchRequest,
    identities: &crate::catalog_search_identity::ScopedSearchIdentities,
) -> Result<Vec<ProviderFailure>, SearchError> {
    let mut failures = Vec::new();
    for provider in providers {
        let visible = identities.visible_for(provider.name());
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

fn collect_provider_results(
    results: Vec<(String, ProviderResult)>,
    known_values: KnownFilterValues,
    request: &CatalogSearchRequest,
    active: &mut std::collections::BTreeMap<String, Option<String>>,
) -> Result<CollectedSearchResults, SearchError> {
    let mut collected = CollectedSearchResults::default();
    let mut invalid_filters = Vec::new();
    for (name, result) in results {
        match result {
            ProviderResult::Page(page) => {
                if page.complete() {
                    active.remove(&name);
                } else {
                    active.insert(name.clone(), page.after().map(String::from));
                }
                collected.pages.push((name, page));
            }
            ProviderResult::Unavailable => collected.failed.push((name, RetryableFailure::Unavailable)),
            ProviderResult::DeadlineExceeded => collected.failed.push((name, RetryableFailure::DeadlineExceeded)),
            ProviderResult::Refused(refusal) => match refusal {
                CatalogSearchRefusal::FacetNotConfigured { .. } => {
                    active.remove(&name);
                }
                CatalogSearchRefusal::InvalidFilter { field, allowed_values } => {
                    invalid_filters.push((name, field, allowed_values));
                }
            },
        }
    }
    retain_valid_filter_refusals(
        invalid_filters,
        known_values.values,
        known_values.authoritative,
        request,
        active,
        &mut collected.pages,
    )?;
    Ok(collected)
}

impl SearchError {
    /// Classify each error without exposing its internal cause.
    #[must_use]
    pub const fn class(&self) -> SearchErrorClass {
        match self {
            Self::InvalidRequest
            | Self::InvalidFilter { .. }
            | Self::BadRequest(_)
            | Self::CursorInput(
                crate::catalog_search_cursor::CursorError::Invalid | crate::catalog_search_cursor::CursorError::TooLarge,
            ) => SearchErrorClass::InvalidRequest,
            Self::Unavailable => SearchErrorClass::Unavailable,
            Self::Cursor(
                crate::catalog_search_cursor::CursorError::Invalid
                | crate::catalog_search_cursor::CursorError::TooLarge
                | crate::catalog_search_cursor::CursorError::Entropy(_),
            )
            | Self::CursorInput(crate::catalog_search_cursor::CursorError::Entropy(_))
            | Self::Facets(_) => SearchErrorClass::Internal,
        }
    }

    /// Whether the caller can correct this request or cursor.
    #[must_use]
    pub const fn is_invalid_request(&self) -> bool {
        matches!(self.class(), SearchErrorClass::InvalidRequest)
    }
}

/// Search one caller-scoped snapshot. `providers` is the selected set in precedence order.
pub fn search(
    providers: &[SearchProvider],
    can_run_sql: bool,
    ownership: &crate::catalog_search_identity::SearchOwnership,
    view: &sutura_domain::pinned::view::ScopedView<'_>,
    request: &CatalogSearchRequest,
    order: crate::catalog_search_merge::MergeOrder,
    codec: &crate::catalog_search_cursor::CursorCodec,
    after: Option<&str>,
    deadline: Deadline,
) -> Result<FederatedPage, SearchError> {
    let precedence = providers.iter().map(|provider| provider.name.clone()).collect::<Vec<_>>();
    let providers: Vec<_> = providers.iter().collect();
    search_with_precedence(
        ProviderSelection {
            providers: &providers,
            precedence: &precedence,
            require_visible: false,
        },
        can_run_sql,
        ownership,
        view,
        request,
        order,
        codec,
        after,
        deadline,
    )
}

#[derive(Clone, Copy)]
struct ProviderSelection<'a> {
    providers: &'a [&'a SearchProvider],
    precedence: &'a [String],
    require_visible: bool,
}

fn search_with_precedence(
    selection: ProviderSelection<'_>,
    can_run_sql: bool,
    ownership: &crate::catalog_search_identity::SearchOwnership,
    view: &sutura_domain::pinned::view::ScopedView<'_>,
    request: &CatalogSearchRequest,
    order: crate::catalog_search_merge::MergeOrder,
    codec: &crate::catalog_search_cursor::CursorCodec,
    after: Option<&str>,
    deadline: Deadline,
) -> Result<FederatedPage, SearchError> {
    use crate::catalog_search_cursor::{SearchCursor, request_binding};
    use crate::catalog_search_merge::merge_pages;
    use std::collections::BTreeSet;

    let ProviderSelection {
        providers,
        precedence,
        require_visible,
    } = selection;
    let allowed = ownership.allowed(view, precedence);
    let visible_provider = |provider: &SearchProvider| view.is_everything() || allowed.has_visible(provider.name());
    if require_visible && providers.iter().any(|provider| !visible_provider(provider)) {
        return Err(SearchError::InvalidRequest);
    }
    let providers: Vec<_> = providers
        .iter()
        .copied()
        .filter(|provider| visible_provider(provider))
        .collect();
    let names: Vec<_> = providers.iter().map(|provider| provider.name.clone()).collect();
    if names.iter().collect::<BTreeSet<_>>().len() != names.len() {
        return Err(SearchError::InvalidRequest);
    }
    let visible: Vec<_> = view.models().map(|model| model.name().clone()).collect();
    let scoped_request = CatalogSearchRequest::new(
        request.query().map(String::from),
        request.filters().clone(),
        request.limit(),
        None,
        visible,
    )?;
    let identities = allowed.resolve(view, &names);
    let provider_visibility: Vec<_> = names
        .iter()
        .map(|name| (name.clone(), identities.visible_for(name)))
        .collect();
    let binding = request_binding(
        view.pinned().digest().as_str(),
        &ownership.generation(),
        can_run_sql,
        &names,
        &provider_visibility,
        &scoped_request,
        order,
    )?;
    let mut cursor = if let Some(after) = after {
        codec.parse(after, &binding).map_err(SearchError::CursorInput)?
    } else {
        let mut cursor = SearchCursor::default();
        cursor.set_catalogs(names.iter().cloned().map(|name| (name, None)).collect())?;
        cursor
    };
    let mut active = cursor.catalogs().clone();
    if active.keys().any(|name| !names.contains(name)) {
        return Err(SearchError::InvalidRequest);
    }
    let mut requests = Vec::new();
    for provider in &providers {
        if let Some(after) = active.get(provider.name()) {
            let request = CatalogSearchRequest::new(
                scoped_request.query().map(String::from),
                scoped_request.filters().clone(),
                scoped_request.limit(),
                after.clone(),
                identities.visible_for(provider.name()),
            )?;
            requests.push((*provider, request));
        }
    }
    let known_values = collect_known_filter_values(&providers, &scoped_request, &identities)?;
    let configuration_refusals = collect_configuration_refusals(&providers, &scoped_request, &identities)?;
    let collected = collect_provider_results(fan_out(&requests, deadline), known_values, request, &mut active)?;
    for (name, _) in &collected.pages {
        cursor.clear_failures(name);
    }
    let mut failed: Vec<_> = cursor
        .retired()
        .map(|(name, cause)| ProviderFailure {
            catalog: String::from(name),
            failure: cause.into(),
        })
        .collect();
    for (name, cause) in collected.failed {
        if active.contains_key(&name) && cursor.record_failure(&name, cause) {
            active.remove(&name);
        }
        failed.push(ProviderFailure {
            catalog: name,
            failure: cause.into(),
        });
    }
    let pages = collected.pages;
    failed.extend(configuration_refusals);
    let facets = sum_facets(pages.iter().map(|(_, page)| page))?;
    let not_loaded = pages
        .iter()
        .try_fold(0_u32, |sum, (_, page)| sum.checked_add(page.not_loaded()))
        .ok_or(FacetOverflow)?;
    let mut facet_coverage = CatalogSearchFacetCoverage::Complete;
    let per_catalog = names
        .iter()
        .map(|name| {
            let entry = pages.iter().find(|(catalog, _)| catalog == name);
            let (counts, coverage) = if let Some((_, page)) = entry {
                (page.facets().clone(), page.facet_coverage())
            } else {
                (
                    sutura_domain::catalog::CatalogSearchFacetCounts::default(),
                    CatalogSearchFacetCoverage::Unavailable,
                )
            };
            facet_coverage = match (facet_coverage, coverage) {
                (CatalogSearchFacetCoverage::Unavailable, _) | (_, CatalogSearchFacetCoverage::Unavailable) => {
                    CatalogSearchFacetCoverage::Unavailable
                }
                (CatalogSearchFacetCoverage::Page, _) | (_, CatalogSearchFacetCoverage::Page) => CatalogSearchFacetCoverage::Page,
                _ => CatalogSearchFacetCoverage::Complete,
            };
            CatalogFacets {
                catalog: name.clone(),
                counts,
                coverage,
                loaded_platform_count: request.filters().platform().and_then(|platform| {
                    providers
                        .iter()
                        .find(|provider| provider.name() == name)
                        .and_then(|provider| provider.search.loaded_platform_count(platform, &identities.visible_for(name)))
                }),
            }
        })
        .collect();
    let hits = merge_pages(
        pages.into_iter().map(|(name, page)| (name, page.into_hits())).collect(),
        &names,
        order,
        &mut cursor,
        |catalog, name| identities.resolve(catalog, name),
    )?;
    cursor.set_catalogs(active)?;
    let after = if cursor.catalogs().is_empty() {
        None
    } else {
        Some(codec.encode(&cursor, &binding)?)
    };
    let complete = failed.is_empty();
    Ok(FederatedPage {
        hits,
        facets,
        facet_coverage,
        per_catalog,
        failed,
        complete,
        not_loaded,
        after,
    })
}

fn retain_valid_filter_refusals(
    refusals: Vec<InvalidFilterRefusal>,
    known_values: std::collections::BTreeSet<String>,
    authoritative: bool,
    request: &CatalogSearchRequest,
    active: &mut std::collections::BTreeMap<String, Option<String>>,
    pages: &mut Vec<(String, CatalogSearchPage)>,
) -> Result<(), SearchError> {
    if refusals.is_empty() {
        return Ok(());
    }
    let field = refusals
        .first()
        .map(|(_, field, _)| *field)
        .ok_or(SearchError::InvalidRequest)?;
    let mut allowed: std::collections::BTreeSet<_> = known_values;
    allowed.extend(
        refusals
            .iter()
            .flat_map(|(_, _, values)| values.iter().map(|value| canonical_filter_value(field, value).to_owned())),
    );
    let requested = match field {
        "platform" => request.filters().platform(),
        _ => None,
    };
    if authoritative && requested.is_none_or(|value| !allowed.contains(canonical_filter_value(field, value))) {
        return Err(SearchError::InvalidFilter {
            field,
            allowed_values: allowed.into_iter().take(32).collect(),
        });
    }
    for (name, _, _) in refusals {
        active.remove(&name);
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
    Ok(())
}

fn canonical_filter_value<'a>(field: &str, value: &'a str) -> &'a str {
    match field {
        "platform" => value.strip_prefix("urn:li:dataPlatform:").unwrap_or(value),
        _ => value,
    }
}

/// Providers and ownership captured with one pinned snapshot.
pub struct SearchRegistry {
    providers: Vec<SearchProvider>,
    ownership: crate::catalog_search_identity::SearchOwnership,
    snapshot: String,
    codec: Arc<crate::catalog_search_cursor::CursorCodec>,
}

impl SearchRegistry {
    #[must_use]
    pub fn new(
        providers: Vec<SearchProvider>,
        ownership: crate::catalog_search_identity::SearchOwnership,
        snapshot: String,
        codec: crate::catalog_search_cursor::CursorCodec,
    ) -> Self {
        Self {
            providers,
            ownership,
            snapshot,
            codec: Arc::new(codec),
        }
    }

    pub(crate) fn keep_key_from(&mut self, prior: &Self) {
        self.codec = Arc::clone(&prior.codec);
    }

    pub fn search(
        &self,
        view: &sutura_domain::pinned::view::ScopedView<'_>,
        request: &CatalogSearchRequest,
        order: crate::catalog_search_merge::MergeOrder,
        can_run_sql: bool,
        catalogs: Option<&[String]>,
        after: Option<&str>,
        deadline: Deadline,
    ) -> Result<FederatedPage, SearchError> {
        if self.snapshot != view.pinned().digest().as_str() {
            return Err(SearchError::Unavailable);
        }
        let names: Vec<_> = self.providers.iter().map(|provider| provider.name.clone()).collect();
        let providers: Vec<_> = if let Some(selected) = catalogs {
            if selected
                .iter()
                .any(|name| !self.providers.iter().any(|provider| provider.name() == name))
            {
                return Err(SearchError::InvalidRequest);
            }
            self.providers
                .iter()
                .filter(|provider| selected.contains(&provider.name))
                .collect()
        } else {
            self.providers.iter().collect()
        };
        search_with_precedence(
            ProviderSelection {
                providers: &providers,
                precedence: &names,
                require_visible: catalogs.is_some(),
            },
            can_run_sql,
            &self.ownership,
            view,
            request,
            order,
            &self.codec,
            after,
            deadline,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::{ProviderResult, SearchProvider, fan_out};
    use sutura_domain::catalog::{CatalogSearch, CatalogSearchFilter, CatalogSearchPage, CatalogSearchRequest};
    use sutura_domain::warehouse::deadline::{Budget, Deadline};

    struct Fake(bool);

    impl CatalogSearch for Fake {
        type Error = std::io::Error;

        fn search(&self, _request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
            if self.0 {
                Ok(CatalogSearchPage::new(
                    Vec::new(),
                    sutura_domain::catalog::CatalogSearchFacetCounts::default(),
                    None,
                    true,
                    0,
                ))
            } else {
                Err(std::io::Error::other("provider unavailable"))
            }
        }
    }

    #[test]
    fn failed_provider_does_not_hide_the_other_page() {
        let first = SearchProvider::new(String::from("first"), Arc::new(Fake(false)));
        let second = SearchProvider::new(String::from("second"), Arc::new(Fake(true)));
        let request = CatalogSearchRequest::new(
            None,
            CatalogSearchFilter::default(),
            10,
            None,
            vec![sutura_domain::model::ModelName::parse("visible").expect("name")],
        )
        .expect("valid request");
        let deadline = Deadline::opened_at(
            Instant::now(),
            Budget::parse(Duration::from_secs(5)).expect("positive budget"),
        );
        let pages = fan_out(&[(&first, request.clone()), (&second, request)], deadline);
        assert_eq!(pages.len(), 2);
        assert!(matches!(pages[0].1, ProviderResult::Unavailable));
        assert!(matches!(pages[1].1, ProviderResult::Page(_)));
    }

    struct Paged(bool);

    impl CatalogSearch for Paged {
        type Error = std::io::Error;

        fn search(&self, request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
            use sutura_domain::catalog::CatalogSearchHit;
            use sutura_domain::model::ModelName;
            let (names, after, complete) = match (self.0, request.after()) {
                (true, None) => (vec!["a"], Some(String::from("next")), false),
                (true, Some(_)) => (vec!["b"], None, true),
                (false, _) => (vec!["a", "c"], None, true),
            };
            let hits = names
                .into_iter()
                .map(|name| CatalogSearchHit::new(ModelName::parse(name).expect("fixture name"), String::new()))
                .collect();
            Ok(CatalogSearchPage::new(
                hits,
                sutura_domain::catalog::CatalogSearchFacetCounts::default(),
                after,
                complete,
                0,
            ))
        }
    }

    #[test]
    fn one_cursor_walks_all_catalogs_without_repeating_a_duplicate() {
        use crate::catalog_search_cursor::CursorCodec;
        use crate::catalog_search_identity::SearchOwnership;
        use crate::catalog_search_merge::MergeOrder;
        use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
        use sutura_domain::catalog::{Definitions, Description, Model};
        use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
        use sutura_domain::model::{ModelName, QualifiedTable, SourceName};
        use sutura_domain::pinned::view::ScopedView;
        use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};
        let source = SourceName::parse("metadata").expect("source");
        let models: Vec<_> = ["a", "b", "c"]
            .into_iter()
            .map(|name| {
                Model::new(
                    ModelName::parse(name).expect("name"),
                    source.clone(),
                    QualifiedTable::parse(name).expect("table"),
                    Vec::<sutura_domain::catalog::Column>::new(),
                    Description::parse("").expect("description"),
                )
            })
            .collect();
        let mut ownership = SearchOwnership::default();
        ownership.record("first", [&models[0], &models[1]]).expect("serializes");
        ownership.record("second", [&models[0], &models[2]]).expect("serializes");
        let definitions = Definitions::assemble(models, Vec::new(), Vec::new()).expect("models assemble");
        let capabilities = MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure]),
            KnowledgeCapabilities::none(),
        );
        let pinned = PinnedDefinitions::pin(
            DefinitionVersion::parse("v1").expect("version"),
            definitions,
            Knowledge::none(),
            ContributionManifest::single(source, Contribution::of(capabilities)),
        )
        .expect("pinned");
        let view = ScopedView::everything(&pinned);
        let providers = vec![
            SearchProvider::new(String::from("first"), Arc::new(Paged(true))),
            SearchProvider::new(String::from("second"), Arc::new(Paged(false))),
        ];
        let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
        let codec = CursorCodec::new([7; 32]);
        let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget"));
        let first = super::search(
            &providers,
            false,
            &ownership,
            &view,
            &request,
            MergeOrder::Grouped,
            &codec,
            None,
            deadline,
        )
        .expect("first page");
        let second = super::search(
            &providers,
            false,
            &ownership,
            &view,
            &request,
            MergeOrder::Grouped,
            &codec,
            first.after.as_deref(),
            deadline,
        )
        .expect("second page");
        let names: Vec<_> = first
            .hits
            .iter()
            .chain(&second.hits)
            .map(|hit| hit.hit().name().as_str())
            .collect();
        assert_eq!(names, ["a", "c", "b"]);
        assert!(second.after.is_none());
        let registry = super::SearchRegistry::new(providers, ownership, pinned.digest().as_str().to_owned(), codec);
        let lower = registry
            .search(
                &view,
                &request,
                MergeOrder::Grouped,
                false,
                Some(&[String::from("second")]),
                None,
                deadline,
            )
            .expect("lower-only page");
        let names: Vec<_> = lower.hits.iter().map(|hit| hit.hit().name().as_str()).collect();
        assert_eq!(names, ["a", "c"]);
    }

    #[test]
    fn selected_provider_cannot_claim_an_unbound_losing_name() {
        use crate::catalog_search_cursor::CursorCodec;
        use crate::catalog_search_identity::SearchOwnership;
        use crate::catalog_search_merge::MergeOrder;
        use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
        use sutura_domain::catalog::{Definitions, Description, Model};
        use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
        use sutura_domain::model::{ModelName, SourceName, TableName};
        use sutura_domain::pinned::view::ScopedView;
        use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

        let models: Vec<_> = ["a", "c"]
            .into_iter()
            .map(|name| {
                Model::discovery_only(
                    ModelName::parse(name).expect("name"),
                    TableName::parse(name).expect("table"),
                    Vec::<sutura_domain::catalog::Column>::new(),
                    Description::default(),
                )
            })
            .collect();
        let mut ownership = SearchOwnership::default();
        ownership.record("first", [&models[0]]).expect("ownership");
        ownership.record("second", &models).expect("ownership");
        let definitions = Definitions::assemble(models, Vec::new(), Vec::new()).expect("models");
        let capabilities = MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure]),
            KnowledgeCapabilities::none(),
        );
        let pinned = PinnedDefinitions::pin(
            DefinitionVersion::parse("v1").expect("version"),
            definitions,
            Knowledge::none(),
            ContributionManifest::single(SourceName::parse("metadata").expect("source"), Contribution::of(capabilities)),
        )
        .expect("pinned");
        let registry = super::SearchRegistry::new(
            vec![
                SearchProvider::new(String::from("first"), Arc::new(Paged(true))),
                SearchProvider::new(String::from("second"), Arc::new(Paged(false))),
            ],
            ownership,
            pinned.digest().as_str().to_owned(),
            CursorCodec::new([7; 32]),
        );
        let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 10, None, Vec::new()).expect("request");
        let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget"));
        let page = registry
            .search(
                &ScopedView::everything(&pinned),
                &request,
                MergeOrder::Grouped,
                false,
                Some(&[String::from("second")]),
                None,
                deadline,
            )
            .expect("page");
        let names: Vec<_> = page.hits.iter().map(|hit| hit.hit().name().as_str()).collect();
        assert_eq!(names, ["c"]);
    }
    #[path = "added.rs"]
    mod added;
}
