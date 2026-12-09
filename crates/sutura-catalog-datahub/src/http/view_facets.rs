//! Which of a dataset's view, custom-property and container facets the reader requests.

use sutura_domain::catalog::ViewFacetPolicy;

use super::HttpAspectReader;

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the view facets are a concern of their own, split out to keep http.rs under the line cap"
)]
impl HttpAspectReader {
    /// Which dataset facets the reader requests; the default requests none.
    #[must_use]
    pub const fn with_view_facets(mut self, policy: ViewFacetPolicy) -> Self {
        self.view_facet_policy = policy;
        self
    }
}
