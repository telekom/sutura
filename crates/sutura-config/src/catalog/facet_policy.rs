/// Which optional discovery facets a `datahub` catalog requests and serves. Both default on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FacetPolicy {
    domains: bool,
    incidents: bool,
}

impl FacetPolicy {
    pub const ALL: Self = Self {
        domains: true,
        incidents: true,
    };

    /// The policy a catalog entry's `serve_domains` and `incidents` keys declare; an absent key keeps the default.
    #[must_use]
    pub const fn written(domains: Option<bool>, incidents: Option<bool>) -> Self {
        Self {
            domains: !matches!(domains, Some(false)),
            incidents: !matches!(incidents, Some(false)),
        }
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
