use sutura_domain::catalog::ViewFacets;

use super::DatasetAspect;

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the facets are a concern of their own, split out to keep document.rs under the line cap"
)]
impl DatasetAspect {
    /// Attaches what the dataset's subtypes, view properties, custom properties and containers say.
    #[must_use]
    pub fn with_view_facets(mut self, view_facets: ViewFacets) -> Self {
        self.view_facets = view_facets;
        self
    }

    pub const fn view_facets(&self) -> &ViewFacets {
        &self.view_facets
    }
}
