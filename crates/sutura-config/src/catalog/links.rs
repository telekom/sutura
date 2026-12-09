/// Which of a `DataHub` dataset's `upstreamLineage` and `siblings` aspects a catalog serves.
/// Both until the deployment switches one off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkPolicy {
    lineage: bool,
    siblings: bool,
}

impl LinkPolicy {
    #[must_use]
    pub const fn new(lineage: bool, siblings: bool) -> Self {
        Self { lineage, siblings }
    }

    #[must_use]
    pub const fn lineage(self) -> bool {
        self.lineage
    }

    #[must_use]
    pub const fn siblings(self) -> bool {
        self.siblings
    }
}
