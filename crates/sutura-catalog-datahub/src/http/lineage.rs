//! Which of a dataset's `upstreamLineage` and `siblings` aspects the reader requests.

/// Both default off.
#[derive(Debug, Clone, Copy)]
pub(super) struct LinkPolicy {
    pub(super) lineage: bool,
    pub(super) siblings: bool,
}

impl LinkPolicy {
    pub(super) const NONE: Self = Self {
        lineage: false,
        siblings: false,
    };
}
