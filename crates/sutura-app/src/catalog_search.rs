//! Parallel search over catalog providers. Providers receive the same absolute deadline.

use std::sync::Arc;
use std::time::Instant;

use sutura_domain::catalog::{
    CatalogSearch, CatalogSearchFacetCoverage, CatalogSearchPage, CatalogSearchRefusal, CatalogSearchRequest,
};
use sutura_domain::warehouse::deadline::Deadline;

/// Caller-supplied search parameters. Visibility is always supplied by the service.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchInput {
    query: Option<String>,
    #[serde(default)]
    filters: sutura_domain::catalog::CatalogSearchFilter,
    limit: Option<u16>,
    catalogs: Option<Vec<String>>,
    merge: Option<crate::catalog_search_merge::MergeOrder>,
    after: Option<String>,
}

impl SearchInput {
    pub fn request(&self) -> Result<CatalogSearchRequest, sutura_domain::catalog::CatalogSearchError> {
        CatalogSearchRequest::new(
            self.query.clone(),
            self.filters.clone(),
            self.limit.unwrap_or(50),
            None,
            Vec::new(),
        )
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
        match self.merge {
            Some(order) => order,
            None => crate::catalog_search_merge::MergeOrder::Grouped,
        }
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
    fn known_filter_values(&self, request: &CatalogSearchRequest, field: &'static str) -> Vec<String>;
}

impl<P: CatalogSearch> ErasedSearch for P {
    fn search(&self, request: &CatalogSearchRequest, deadline: Deadline) -> Result<CatalogSearchPage, ProviderError> {
        CatalogSearch::search(self, request, deadline).map_err(|cause| Box::new(cause) as ProviderError)
    }

    fn refusal(&self, request: &CatalogSearchRequest) -> Option<CatalogSearchRefusal> {
        CatalogSearch::refusal(self, request)
    }

    fn known_filter_values(&self, request: &CatalogSearchRequest, field: &'static str) -> Vec<String> {
        CatalogSearch::known_filter_values(self, request, field)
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
    reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    setting: Option<&'static str>,
}

/// Facet coverage and counts from one provider.
#[derive(serde::Serialize)]
pub struct CatalogFacets {
    catalog: String,
    counts: sutura_domain::catalog::CatalogSearchFacetCounts,
    coverage: sutura_domain::catalog::CatalogSearchFacetCoverage,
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
    Facets(#[from] FacetOverflow),
}

#[derive(Default)]
struct CollectedSearchResults {
    pages: Vec<(String, CatalogSearchPage)>,
    failed: Vec<ProviderFailure>,
}

fn collect_known_filter_values(
    providers: &[SearchProvider],
    request: &CatalogSearchRequest,
    identities: &crate::catalog_search_identity::ScopedSearchIdentities,
) -> Result<std::collections::BTreeSet<String>, SearchError> {
    let mut values = std::collections::BTreeSet::new();
    for provider in providers {
        let visible = identities.visible_for(provider.name());
        let inventory_request = CatalogSearchRequest::new(
            request.query().map(String::from),
            request.filters().clone(),
            request.limit(),
            None,
            visible,
        )?;
        values.extend(
            provider
                .search
                .known_filter_values(&inventory_request, "platform")
                .iter()
                .map(|value| canonical_filter_value("platform", value).to_owned()),
        );
    }
    Ok(values)
}

fn collect_provider_results(
    results: Vec<(String, ProviderResult)>,
    known_values: std::collections::BTreeSet<String>,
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
            ProviderResult::Unavailable => collected.failed.push(ProviderFailure {
                catalog: name,
                reason: "unavailable",
                setting: None,
            }),
            ProviderResult::DeadlineExceeded => collected.failed.push(ProviderFailure {
                catalog: name,
                reason: "deadline_exceeded",
                setting: None,
            }),
            ProviderResult::Refused(refusal) => match refusal {
                CatalogSearchRefusal::FacetNotConfigured { setting, .. } => {
                    active.remove(&name);
                    collected.failed.push(ProviderFailure {
                        catalog: name,
                        reason: refusal.reason(),
                        setting: Some(setting),
                    });
                }
                CatalogSearchRefusal::InvalidFilter { field, allowed_values } => {
                    invalid_filters.push((name, field, allowed_values));
                }
            },
        }
    }
    retain_valid_filter_refusals(invalid_filters, known_values, request, active, &mut collected.pages)?;
    Ok(collected)
}

impl SearchError {
    /// Whether the caller can correct this request or cursor.
    #[must_use]
    pub const fn is_invalid_request(&self) -> bool {
        matches!(
            self,
            Self::InvalidRequest
                | Self::InvalidFilter { .. }
                | Self::BadRequest(_)
                | Self::Cursor(
                    crate::catalog_search_cursor::CursorError::Invalid | crate::catalog_search_cursor::CursorError::TooLarge
                )
        )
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
    search_with_precedence(
        providers,
        can_run_sql,
        ownership,
        view,
        request,
        order,
        codec,
        after,
        deadline,
        &precedence,
    )
}

fn search_with_precedence(
    providers: &[SearchProvider],
    can_run_sql: bool,
    ownership: &crate::catalog_search_identity::SearchOwnership,
    view: &sutura_domain::pinned::view::ScopedView<'_>,
    request: &CatalogSearchRequest,
    order: crate::catalog_search_merge::MergeOrder,
    codec: &crate::catalog_search_cursor::CursorCodec,
    after: Option<&str>,
    deadline: Deadline,
    precedence: &[String],
) -> Result<FederatedPage, SearchError> {
    use crate::catalog_search_cursor::{SearchCursor, request_binding};
    use crate::catalog_search_merge::merge_pages;
    use std::collections::BTreeSet;

    let scoped = ownership.scoped(view, precedence);
    let providers: Vec<_> = providers
        .iter()
        .filter(|provider| view.is_everything() || !scoped.visible_for(&provider.name).is_empty())
        .cloned()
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
    let identities = ownership.scoped_selected(view, precedence, &names);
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
        codec.parse(after, &binding)?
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
            requests.push((provider, request));
        }
    }
    let known_values = collect_known_filter_values(&providers, &scoped_request, &identities)?;
    let collected = collect_provider_results(fan_out(&requests, deadline), known_values, request, &mut active)?;
    let pages = collected.pages;
    let failed = collected.failed;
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
            }
        })
        .collect();
    let hits = merge_pages(
        pages.into_iter().map(|(name, page)| (name, page.hits().to_vec())).collect(),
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
    if requested.is_none_or(|value| !allowed.contains(canonical_filter_value(field, value))) {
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
        let identities = self.ownership.scoped(view, &names);
        let providers = if let Some(selected) = catalogs {
            if selected.iter().any(|name| {
                !self.providers.iter().any(|provider| provider.name() == name)
                    || (!view.is_everything() && identities.visible_for(name).is_empty())
            }) {
                return Err(SearchError::InvalidRequest);
            }
            self.providers
                .iter()
                .filter(|provider| selected.contains(&provider.name))
                .cloned()
                .collect()
        } else {
            self.providers.clone()
        };
        search_with_precedence(
            &providers,
            can_run_sql,
            &self.ownership,
            view,
            request,
            order,
            &self.codec,
            after,
            deadline,
            &names,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::{ProviderResult, SearchProvider, fan_out};
    use sutura_domain::catalog::{
        CatalogSearch, CatalogSearchFacet, CatalogSearchFilter, CatalogSearchPage, CatalogSearchRefusal, CatalogSearchRequest,
    };
    use sutura_domain::warehouse::deadline::{Budget, Deadline};

    #[test]
    fn bare_and_urn_platform_values_compare_as_the_same_filter() {
        assert_eq!(super::canonical_filter_value("platform", "oracle"), "oracle");
        assert_eq!(
            super::canonical_filter_value("platform", "urn:li:dataPlatform:oracle"),
            "oracle"
        );
    }

    #[test]
    fn a_zero_hit_provider_does_not_cancel_a_platform_known_by_another_provider() {
        use std::collections::{BTreeMap, BTreeSet};
        use sutura_domain::catalog::CatalogSearchFacetCounts;
        use sutura_domain::model::ModelName;

        let request = CatalogSearchRequest::new(
            None,
            CatalogSearchFilter::new(None, Some("oracle".into()), None, None),
            10,
            None,
            vec![ModelName::parse("orders").unwrap()],
        )
        .unwrap();
        let mut active = BTreeMap::from([(String::from("unknown"), Some(String::from("next")))]);
        let mut pages = Vec::new();
        super::retain_valid_filter_refusals(
            vec![(String::from("unknown"), "platform", vec![String::from("hive")])],
            BTreeSet::from([String::from("oracle")]),
            &request,
            &mut active,
            &mut pages,
        )
        .unwrap();
        assert!(active.is_empty());
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].1.facets(), &CatalogSearchFacetCounts::default());
    }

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

    struct MissingFacetMapping;

    impl CatalogSearch for MissingFacetMapping {
        type Error = std::io::Error;

        fn refusal(&self, _request: &CatalogSearchRequest) -> Option<CatalogSearchRefusal> {
            Some(CatalogSearchRefusal::FacetNotConfigured {
                facet: CatalogSearchFacet::DataContract,
                setting: "data_contract_property",
            })
        }

        fn search(&self, _request: &CatalogSearchRequest, _deadline: Deadline) -> Result<CatalogSearchPage, Self::Error> {
            Err(std::io::Error::other("preflight should stop before I/O"))
        }
    }

    #[test]
    fn unconfigured_facet_has_a_named_failure_and_no_cursor() {
        use crate::catalog_search_cursor::CursorCodec;
        use crate::catalog_search_identity::SearchOwnership;
        use crate::catalog_search_merge::MergeOrder;
        use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
        use sutura_domain::catalog::{Definitions, Description, Model};
        use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
        use sutura_domain::model::{ModelName, SourceName, TableName};
        use sutura_domain::pinned::view::ScopedView;
        use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

        let source = SourceName::parse("metadata").expect("source");
        let model = Model::discovery_only(
            ModelName::parse("orders").expect("model"),
            TableName::parse("orders").expect("table"),
            Vec::<sutura_domain::catalog::Column>::new(),
            Description::default(),
        );
        let mut ownership = SearchOwnership::default();
        ownership.record("warehouse", [&model]).expect("owner");
        let definitions = Definitions::assemble(vec![model], Vec::new(), Vec::new()).expect("definitions");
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
        .expect("pin");
        let view = ScopedView::everything(&pinned);
        let providers = vec![SearchProvider::new(String::from("warehouse"), Arc::new(MissingFacetMapping))];
        let request = CatalogSearchRequest::new(
            None,
            CatalogSearchFilter::new(None, None, None, Some(CatalogSearchFacet::DataContract)),
            10,
            None,
            Vec::new(),
        )
        .expect("request");
        let page = super::search(
            &providers,
            false,
            &ownership,
            &view,
            &request,
            MergeOrder::Grouped,
            &CursorCodec::new([9; 32]),
            None,
            Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("budget")),
        )
        .expect("a provider limitation is reported in the page");
        let failure = page.failed.first().expect("configuration failure is named");
        assert_eq!(failure.reason, "facet_not_configured");
        assert_eq!(failure.setting, Some("data_contract_property"));
        assert!(page.after.is_none());
        assert!(!page.complete);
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
}
