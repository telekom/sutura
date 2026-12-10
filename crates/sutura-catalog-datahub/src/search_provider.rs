use super::{Arc, CatalogSearch, CatalogSearchPage, CatalogSearchRequest, DataHubCatalog, LoadedSearchMap, http};

#[cfg(feature = "http")]
impl CatalogSearch for DataHubCatalog<http::HttpAspectReader> {
    type Error = DataHubSearchError;

    fn refusal(&self, request: &CatalogSearchRequest) -> Option<sutura_domain::catalog::CatalogSearchRefusal> {
        self.search_provider().ok()?.refusal(request)
    }

    fn known_filter_values(&self, request: &CatalogSearchRequest, field: &'static str) -> Option<Vec<String>> {
        let provider = self.search_provider().ok()?;
        CatalogSearch::known_filter_values(&provider, request, field)
    }

    fn loaded_platform_count(&self, platform: &str, visible: &[sutura_domain::model::ModelName]) -> Option<u32> {
        self.search_provider().ok()?.loaded_platform_count(platform, visible)
    }

    fn search(
        &self,
        request: &CatalogSearchRequest,
        deadline: sutura_domain::warehouse::deadline::Deadline,
    ) -> Result<CatalogSearchPage, Self::Error> {
        self.search_provider()?.search(request, deadline)
    }
}

#[cfg(feature = "http")]
#[derive(Debug, thiserror::Error)]
pub enum DataHubSearchError {
    #[error(transparent)]
    Request(#[from] sutura_domain::catalog::CatalogSearchError),
    #[error(transparent)]
    Http(#[from] http::HttpReaderError),
    #[error("catalog search requires a successful catalog load")]
    NotLoaded,
}

#[cfg(feature = "http")]
impl DataHubCatalog<http::HttpAspectReader> {
    /// Freezes native search to the last successfully loaded set of exact dataset URNs.
    pub fn search_provider(&self) -> Result<DataHubSearchProvider<http::HttpAspectReader>, DataHubSearchError> {
        let loaded = self.loaded_search.read().clone().ok_or(DataHubSearchError::NotLoaded)?;
        Ok(DataHubSearchProvider::from_loaded(self.reader.clone(), loaded))
    }
}

#[cfg(feature = "http")]
#[derive(Debug, Clone)]
pub struct DataHubSearchProvider<R> {
    reader: R,
    loaded: Arc<LoadedSearchMap>,
}

#[cfg(feature = "http")]
impl DataHubSearchProvider<http::HttpAspectReader> {
    pub(crate) const fn from_loaded(reader: http::HttpAspectReader, loaded: Arc<LoadedSearchMap>) -> Self {
        Self { reader, loaded }
    }

    fn visible_platforms(&self, request: &CatalogSearchRequest) -> std::collections::BTreeSet<String> {
        let visible: std::collections::BTreeSet<_> = request
            .visible_models()
            .iter()
            .map(sutura_domain::model::ModelName::as_str)
            .collect();
        self.loaded
            .values()
            .filter(|model| visible.contains(model.name.as_str()))
            .filter_map(|model| model.facets.platform())
            .map(str::to_owned)
            .collect()
    }
}

#[cfg(feature = "http")]
impl CatalogSearch for DataHubSearchProvider<http::HttpAspectReader> {
    type Error = DataHubSearchError;

    fn refusal(&self, request: &CatalogSearchRequest) -> Option<sutura_domain::catalog::CatalogSearchRefusal> {
        use sutura_domain::catalog::{CatalogSearchFacet, CatalogSearchRefusal};

        if request.filters().has() == Some(CatalogSearchFacet::DataContract) && !self.reader.has_data_contract_property() {
            return Some(CatalogSearchRefusal::FacetNotConfigured {
                facet: CatalogSearchFacet::DataContract,
                setting: "data_contract_property",
            });
        }

        let requested = request.filters().platform()?;
        let known = self.visible_platforms(request);
        (!known.iter().any(|value| {
            value.strip_prefix("urn:li:dataPlatform:").unwrap_or(value)
                == requested.strip_prefix("urn:li:dataPlatform:").unwrap_or(requested)
        }))
        .then(|| CatalogSearchRefusal::invalid_filter("platform", known))
    }

    fn known_filter_values(&self, request: &CatalogSearchRequest, field: &'static str) -> Option<Vec<String>> {
        if field != "platform" {
            return None;
        }
        Some(self.visible_platforms(request).into_iter().collect())
    }

    fn loaded_platform_count(&self, platform: &str, visible: &[sutura_domain::model::ModelName]) -> Option<u32> {
        let platform = platform.strip_prefix("urn:li:dataPlatform:").unwrap_or(platform);
        let visible: std::collections::BTreeSet<_> = visible.iter().collect();
        let names: std::collections::BTreeSet<_> = self
            .loaded
            .values()
            .filter(|model| {
                visible.contains(&model.name)
                    && model
                        .facets
                        .platform()
                        .is_some_and(|value| value.strip_prefix("urn:li:dataPlatform:").unwrap_or(value) == platform)
            })
            .map(|model| &model.name)
            .collect();
        u32::try_from(names.len()).ok()
    }

    fn search(
        &self,
        request: &CatalogSearchRequest,
        deadline: sutura_domain::warehouse::deadline::Deadline,
    ) -> Result<CatalogSearchPage, Self::Error> {
        http::search::search(&self.reader, request, deadline, &self.loaded).map_err(DataHubSearchError::from)
    }
}
