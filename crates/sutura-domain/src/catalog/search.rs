//! Bounded, per-catalog discovery search. The port contains no catalog grammar: adapters translate
//! these closed filters to their native search surface and return only loaded model names.

use std::collections::BTreeMap;

use crate::model::ModelName;
use crate::warehouse::deadline::Deadline;

/// A catalog field whose presence may be selected without accepting native query syntax.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSearchFacet {
    DataContract,
    ViewDefinition,
    Lineage,
    ColumnLineage,
    Domain,
    Incident,
    Owner,
    Tag,
    GlossaryTerm,
}

/// A constrained subtype filter. `Other` keeps unknown source values searchable only as the
/// unclassified group, never by passing arbitrary source syntax through this port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSearchSubtype {
    Table,
    View,
    Topic,
    Container,
    File,
    Other,
}

/// The allowlisted filters for one catalog search.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogSearchFilter {
    subtype: Option<CatalogSearchSubtype>,
    platform: Option<String>,
    domain: Option<String>,
    has: Option<CatalogSearchFacet>,
}

impl CatalogSearchFilter {
    #[must_use]
    pub const fn new(
        subtype: Option<CatalogSearchSubtype>,
        platform: Option<String>,
        domain: Option<String>,
        has: Option<CatalogSearchFacet>,
    ) -> Self {
        Self {
            subtype,
            platform,
            domain,
            has,
        }
    }

    #[must_use]
    pub const fn subtype(&self) -> Option<CatalogSearchSubtype> {
        self.subtype
    }
    #[must_use]
    pub fn platform(&self) -> Option<&str> {
        self.platform.as_deref()
    }
    #[must_use]
    pub fn domain(&self) -> Option<&str> {
        self.domain.as_deref()
    }
    #[must_use]
    pub const fn has(&self) -> Option<CatalogSearchFacet> {
        self.has
    }
}

/// Maximum free-text bytes accepted by this catalog search contract.
pub const MAX_CATALOG_SEARCH_QUERY_BYTES: usize = 256;
/// Maximum number of hits in one catalog-local page.
pub const MAX_CATALOG_SEARCH_PAGE_SIZE: u16 = 100;

const MAX_FILTER_BYTES: usize = 256;
const MAX_PROVIDER_CURSOR_BYTES: usize = 4096;

fn valid_text(value: &str, max_bytes: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max_bytes && !value.chars().any(char::is_control)
}

const fn valid_provider_cursor(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_PROVIDER_CURSOR_BYTES
}

/// One catalog-local request. `visible_models` is the caller's already-scoped, loaded name set;
/// providers must apply it before producing hit or facet data.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogSearchRequest {
    query: Option<String>,
    filters: CatalogSearchFilter,
    limit: u16,
    after: Option<String>,
    visible_models: Vec<ModelName>,
}

impl CatalogSearchRequest {
    pub fn new(
        query: Option<String>,
        filters: CatalogSearchFilter,
        limit: u16,
        after: Option<String>,
        visible_models: Vec<ModelName>,
    ) -> Result<Self, CatalogSearchError> {
        if query
            .as_deref()
            .is_some_and(|value| !valid_text(value, MAX_CATALOG_SEARCH_QUERY_BYTES))
            || [filters.platform(), filters.domain()]
                .into_iter()
                .flatten()
                .any(|value| !valid_text(value, MAX_FILTER_BYTES))
            || limit == 0
            || limit > MAX_CATALOG_SEARCH_PAGE_SIZE
            || after.as_deref().is_some_and(|cursor| !valid_provider_cursor(cursor))
        {
            return Err(CatalogSearchError::BadRequest);
        }
        Ok(Self {
            query,
            filters,
            limit,
            after,
            visible_models,
        })
    }

    #[must_use]
    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }
    #[must_use]
    pub const fn filters(&self) -> &CatalogSearchFilter {
        &self.filters
    }
    #[must_use]
    pub const fn limit(&self) -> u16 {
        self.limit
    }
    #[must_use]
    pub fn after(&self) -> Option<&str> {
        self.after.as_deref()
    }
    #[must_use]
    pub fn visible_models(&self) -> &[ModelName] {
        &self.visible_models
    }
}

/// A catalog-local relevance score. Ordering across different catalogs is intentionally undefined.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, serde::Serialize)]
#[serde(transparent)]
pub struct CatalogSearchScore(f32);

impl CatalogSearchScore {
    pub const fn new(value: f32) -> Result<Self, CatalogSearchError> {
        if value.is_finite() {
            Ok(Self(value))
        } else {
            Err(CatalogSearchError::NonFiniteScore)
        }
    }
    #[must_use]
    pub const fn get(self) -> f32 {
        self.0
    }
}

/// A hit that names only a model this catalog loaded and the caller may see.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogSearchHit {
    name: ModelName,
    score: Option<CatalogSearchScore>,
    subtype: Option<CatalogSearchSubtype>,
    platform: Option<String>,
    domain: Option<String>,
    has: Vec<CatalogSearchFacet>,
    summary: String,
}

impl CatalogSearchHit {
    #[must_use]
    pub const fn new(name: ModelName, summary: String) -> Self {
        Self {
            name,
            score: None,
            subtype: None,
            platform: None,
            domain: None,
            has: Vec::new(),
            summary,
        }
    }
    #[must_use]
    pub fn with_facets(
        mut self,
        subtype: Option<CatalogSearchSubtype>,
        platform: Option<String>,
        domain: Option<String>,
        has: Vec<CatalogSearchFacet>,
    ) -> Self {
        self.subtype = subtype;
        self.platform = platform;
        self.domain = domain;
        self.has = has;
        self
    }
    #[must_use]
    pub const fn with_score(mut self, score: CatalogSearchScore) -> Self {
        self.score = Some(score);
        self
    }
    #[must_use]
    pub const fn name(&self) -> &ModelName {
        &self.name
    }
    #[must_use]
    pub const fn score(&self) -> Option<CatalogSearchScore> {
        self.score
    }
    #[must_use]
    pub const fn subtype(&self) -> Option<CatalogSearchSubtype> {
        self.subtype
    }
    #[must_use]
    pub fn platform(&self) -> Option<&str> {
        self.platform.as_deref()
    }
    #[must_use]
    pub fn domain(&self) -> Option<&str> {
        self.domain.as_deref()
    }
    #[must_use]
    pub fn has(&self) -> &[CatalogSearchFacet] {
        &self.has
    }
    /// Remove prose while preserving the remaining hit fields.
    pub fn clear_summary(&mut self) {
        self.summary.clear();
    }
    #[must_use]
    pub fn summary(&self) -> &str {
        &self.summary
    }
}

/// Counts for the complete catalog-local matching set, computed after caller visibility and loaded
/// model filtering. Keys are values of the closed facet types or catalog-provided labels.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct CatalogSearchFacetCounts {
    subtypes: BTreeMap<CatalogSearchSubtype, u32>,
    platforms: BTreeMap<String, u32>,
    domains: BTreeMap<String, u32>,
    has: BTreeMap<CatalogSearchFacet, u32>,
}

impl CatalogSearchFacetCounts {
    #[must_use]
    pub const fn new(
        subtypes: BTreeMap<CatalogSearchSubtype, u32>,
        platforms: BTreeMap<String, u32>,
        domains: BTreeMap<String, u32>,
        has: BTreeMap<CatalogSearchFacet, u32>,
    ) -> Self {
        Self {
            subtypes,
            platforms,
            domains,
            has,
        }
    }
    #[must_use]
    pub const fn subtypes(&self) -> &BTreeMap<CatalogSearchSubtype, u32> {
        &self.subtypes
    }
    #[must_use]
    pub const fn platforms(&self) -> &BTreeMap<String, u32> {
        &self.platforms
    }
    #[must_use]
    pub const fn domains(&self) -> &BTreeMap<String, u32> {
        &self.domains
    }
    #[must_use]
    pub const fn has(&self) -> &BTreeMap<CatalogSearchFacet, u32> {
        &self.has
    }
}

/// Which visible matches a provider's facet counts describe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSearchFacetCoverage {
    /// Counts include all scoped matches for the request.
    Complete,
    /// Counts cover only the visible rows in this page.
    Page,
    /// The provider did not measure scoped counts.
    Unavailable,
}

/// One page of a catalog-local search. `complete` says whether the provider exhausted its result
/// set; a cursor is opaque to the caller and must remain scoped to this catalog.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogSearchPage {
    hits: Vec<CatalogSearchHit>,
    facets: CatalogSearchFacetCounts,
    facet_coverage: CatalogSearchFacetCoverage,
    after: Option<String>,
    complete: bool,
    not_loaded: u32,
}

impl CatalogSearchPage {
    #[must_use]
    pub const fn new(
        hits: Vec<CatalogSearchHit>,
        facets: CatalogSearchFacetCounts,
        after: Option<String>,
        complete: bool,
        not_loaded: u32,
    ) -> Self {
        Self {
            hits,
            facets,
            facet_coverage: CatalogSearchFacetCoverage::Complete,
            after,
            complete,
            not_loaded,
        }
    }
    #[must_use]
    pub const fn with_facet_coverage(mut self, coverage: CatalogSearchFacetCoverage) -> Self {
        self.facet_coverage = coverage;
        self
    }

    #[must_use]
    pub const fn facet_coverage(&self) -> CatalogSearchFacetCoverage {
        self.facet_coverage
    }

    /// Checks the provider's page size and continuation before merge or serialization.
    #[must_use]
    pub fn fits_request(&self, request: &CatalogSearchRequest) -> bool {
        self.hits.len() <= usize::from(request.limit())
            && self.after.as_deref().map_or(self.complete, |cursor| {
                !self.complete && valid_provider_cursor(cursor) && request.after() != Some(cursor)
            })
    }

    #[must_use]
    pub fn hits(&self) -> &[CatalogSearchHit] {
        &self.hits
    }

    /// Transfers the hits to a caller that owns the page.
    #[must_use]
    pub fn into_hits(self) -> Vec<CatalogSearchHit> {
        self.hits
    }
    #[must_use]
    pub const fn facets(&self) -> &CatalogSearchFacetCounts {
        &self.facets
    }
    #[must_use]
    pub fn after(&self) -> Option<&str> {
        self.after.as_deref()
    }
    #[must_use]
    pub const fn complete(&self) -> bool {
        self.complete
    }
    #[must_use]
    pub const fn not_loaded(&self) -> u32 {
        self.not_loaded
    }
}

/// Search-provider failures. Expected unsupported capability is represented by not implementing
/// [`CatalogSearch`]; operational failures remain errors so a caller cannot mistake them for an
/// empty result.
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum CatalogSearchError {
    #[error("catalog search request is invalid or exceeds its bound")]
    BadRequest,
    #[error("catalog search returned a non-finite score")]
    NonFiniteScore,
    #[error("the catalog search deadline is spent")]
    DeadlineExceeded,
}

/// A request this provider cannot answer until its declared catalog capability is configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogSearchRefusal {
    /// The selected presence facet needs a deployment-defined index mapping.
    FacetNotConfigured {
        facet: CatalogSearchFacet,
        setting: &'static str,
    },
    /// A caller's filter value is absent from this provider's caller-visible loaded corpus.
    InvalidFilter {
        field: &'static str,
        allowed_values: Vec<String>,
    },
}

impl CatalogSearchRefusal {
    /// Capture a bounded list of values already scoped to the caller-visible corpus.
    #[must_use]
    pub fn invalid_filter(field: &'static str, values: impl IntoIterator<Item = String>) -> Self {
        const MAX_VALUES: usize = 32;
        const MAX_VALUE_CHARS: usize = 128;
        let allowed_values = values
            .into_iter()
            .take(MAX_VALUES)
            .map(|value| value.chars().take(MAX_VALUE_CHARS).collect())
            .collect();
        Self::InvalidFilter { field, allowed_values }
    }

    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::FacetNotConfigured { .. } => "facet_not_configured",
            Self::InvalidFilter { .. } => "invalid_filter",
        }
    }
}

/// Optional native search port implemented by catalog adapters that support discovery search.
pub trait CatalogSearch: Send + Sync {
    /// Why this provider could not complete its search, retained as its adapter-specific type.
    type Error: core::error::Error + Send + Sync + 'static;

    /// Refuses a known configuration gap before attempting provider I/O.
    fn refusal(&self, _request: &CatalogSearchRequest) -> Option<CatalogSearchRefusal> {
        None
    }

    /// Caller-visible values for filter validation, independent of current matches or cursor.
    fn known_filter_values(&self, _request: &CatalogSearchRequest, _field: &'static str) -> Option<Vec<String>> {
        None
    }

    /// Distinct caller-visible loaded models on the requested platform, independent of query matches.
    fn loaded_platform_count(&self, _platform: &str, _visible: &[ModelName]) -> Option<u32> {
        None
    }

    /// Searches this catalog. Implementations must not pass caller syntax to a backing service and
    /// must apply `visible_models` before returning names, facet values, or counts.
    fn search(&self, request: &CatalogSearchRequest, deadline: Deadline) -> Result<CatalogSearchPage, Self::Error>;
}

#[cfg(test)]
mod tests {
    use super::{CatalogSearchFacetCounts, CatalogSearchFilter, CatalogSearchPage, CatalogSearchRequest};

    #[test]
    fn search_refuses_unbounded_terms_and_repeated_provider_cursors() {
        let filter = CatalogSearchFilter::new(None, Some("x".repeat(257)), None, None);
        assert_eq!(
            CatalogSearchRequest::new(None, filter, 1, None, Vec::new()).expect_err("oversize filter"),
            super::CatalogSearchError::BadRequest
        );
        let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 1, Some("page".into()), Vec::new())
            .expect("valid continuation");
        let page = CatalogSearchPage::new(Vec::new(), CatalogSearchFacetCounts::default(), Some("page".into()), false, 0);
        assert!(!page.fits_request(&request));
    }
}
