/// Which optional discovery facets a `datahub` catalog requests and serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FacetPolicy {
    domains: bool,
    incidents: bool,
}

impl FacetPolicy {
    #[must_use]
    pub const fn new(domains: bool, incidents: bool) -> Self {
        Self { domains, incidents }
    }

    #[must_use]
    pub const fn domains(self) -> bool {
        self.domains
    }

    #[must_use]
    pub const fn incidents(self) -> bool {
        self.incidents
    }
}
