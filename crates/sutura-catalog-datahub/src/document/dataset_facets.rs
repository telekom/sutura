use sutura_domain::catalog::DatasetFacets;

use super::DatasetAspect;

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the facets are a concern of their own, split out to keep document.rs under the line cap"
)]
impl DatasetAspect {
    /// Attaches what the dataset's subtypes, view properties, custom properties and containers say.
    #[must_use]
    pub fn with_facets(mut self, facets: DatasetFacets) -> Self {
        self.facets = facets;
        self
    }

    pub const fn facets(&self) -> &DatasetFacets {
        &self.facets
    }
}
