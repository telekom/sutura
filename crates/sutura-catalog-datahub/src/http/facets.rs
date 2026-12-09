//! Which optional dataset facets the reader requests.

use super::HttpAspectReader;

/// Which optional facets the reader requests. Both default off.
#[derive(Debug, Clone, Copy)]
pub(super) struct Switches {
    pub(super) domains: bool,
    pub(super) incidents: bool,
}

impl Switches {
    pub(super) const NONE: Self = Self {
        domains: false,
        incidents: false,
    };
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the facet switches are a concern of their own, split out to keep http.rs under the line cap"
)]
impl HttpAspectReader {
    /// Whether the `domains` aspect is requested (default off).
    #[must_use]
    pub const fn with_domains(mut self, serve: bool) -> Self {
        self.facets.domains = serve;
        self
    }

    /// Whether the `incidentsSummary` aspect is requested (default off).
    #[must_use]
    pub const fn with_incidents(mut self, serve: bool) -> Self {
        self.facets.incidents = serve;
        self
    }
}
