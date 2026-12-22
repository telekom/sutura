//! How many example skips a load report keeps for each skip reason, and the most a deployment may
//! ask for. Split out of `load_status.rs`, which carries the merge rule that reads it.

/// What a catalog keeps per skip reason unless it declares `offenders_per_reason`.
pub const DEFAULT_OFFENDERS_PER_REASON: usize = 5;

/// The most a deployment may declare.
///
/// A report holds at most this many examples for each skip reason it names, so the value bounds
/// both the memory of a held report and the size of the `catalog-status` answer.
pub const MAX_OFFENDERS_PER_REASON: usize = 100;

/// A declared `catalogs[].offenders_per_reason`, parsed once so every later read is infallible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct OffenderLimit(usize);

impl OffenderLimit {
    pub const DEFAULT: Self = Self(DEFAULT_OFFENDERS_PER_REASON);

    /// # Errors
    ///
    /// [`InvalidOffenderLimit`] for `0` and for any value above [`MAX_OFFENDERS_PER_REASON`].
    pub const fn parse(limit: usize) -> Result<Self, InvalidOffenderLimit> {
        if limit == 0 || limit > MAX_OFFENDERS_PER_REASON {
            return Err(InvalidOffenderLimit { limit });
        }
        Ok(Self(limit))
    }

    #[inline]
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

impl Default for OffenderLimit {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A declared `offenders_per_reason` outside `1` to [`MAX_OFFENDERS_PER_REASON`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("offenders_per_reason is {limit}, and it must be from 1 to {MAX_OFFENDERS_PER_REASON}")]
pub struct InvalidOffenderLimit {
    limit: usize,
}
