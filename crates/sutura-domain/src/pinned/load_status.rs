//! What [`super::SemanticCatalog::load_status`] returns - split out of `pinned.rs` to keep that
//! file under the hygiene gate's line cap; both types are re-exported at `crate::pinned` so every
//! existing `sutura_domain::pinned::CatalogLoadStatus` path keeps working unchanged.

use std::collections::BTreeMap;

/// One dropped element, generic across adapters: a plain string urn rather than any adapter's own
/// newtype, so this type costs the domain no dependency on an adapter crate.
///
/// `github.com/telekom/sutura#2138` part d. This is strictly more sensitive than
/// [`CatalogLoadStatus`]'s counts: a urn, and sometimes a platform or an element path, is exactly
/// the kind of value `docs/adr/20261202204523-catalog-load-status.md` argues a counts-only surface
/// must never leak. A reader of [`CatalogLoadStatus::offenders`] is trusted by its own caller to
/// have already checked that grant - this type carries no scope of its own, because a value cannot
/// refuse to be read once it exists in memory.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SkippedElement {
    urn: String,
    platform: Option<String>,
    element: Option<String>,
    reason: &'static str,
}

impl SkippedElement {
    pub fn new(urn: impl Into<String>, platform: Option<String>, element: Option<String>, reason: &'static str) -> Self {
        Self {
            urn: urn.into(),
            platform,
            element,
            reason,
        }
    }

    #[must_use]
    pub fn urn(&self) -> &str {
        &self.urn
    }

    #[must_use]
    pub fn platform(&self) -> Option<&str> {
        self.platform.as_deref()
    }

    #[must_use]
    pub fn element(&self) -> Option<&str> {
        self.element.as_deref()
    }

    #[must_use]
    pub const fn reason(&self) -> &'static str {
        self.reason
    }
}

/// A catalog-agnostic count of what the last [`super::SemanticCatalog::load`] dropped, by reason,
/// plus a bounded list of which elements.
///
/// `github.com/telekom/sutura#2138` part d. The counts are the whole of what a counts-only surface
/// may show; [`Self::offenders`] is the strictly more sensitive list every surface must gate behind
/// its own, narrower capability - see `docs/adr/20261202204523-catalog-load-status.md`.
/// `SkippedElement` is a plain-string type rather than any adapter's own newtype, which is what lets
/// a status route or `describe_catalog` sum across catalog kinds without depending on
/// `sutura-catalog-datahub` from here - the domain depends on nothing outside it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct CatalogLoadStatus {
    total: usize,
    counts: BTreeMap<&'static str, usize>,
    offenders: Vec<SkippedElement>,
}

impl CatalogLoadStatus {
    /// Builds a status from its total and its per-reason counts, with no retained offenders - the
    /// shape every call site before part d's correction still uses when it has no element list to
    /// give.
    pub const fn new(total: usize, counts: BTreeMap<&'static str, usize>) -> Self {
        Self {
            total,
            counts,
            offenders: Vec::new(),
        }
    }

    /// Builds a status with a retained, bounded offender list alongside its counts - the one
    /// constructor `From<&LoadReport>` in `sutura-catalog-datahub` uses, so `total`, `counts` and
    /// `offenders` are derived from the same report and cannot disagree with itself.
    #[must_use]
    pub const fn with_offenders(total: usize, counts: BTreeMap<&'static str, usize>, offenders: Vec<SkippedElement>) -> Self {
        Self {
            total,
            counts,
            offenders,
        }
    }

    /// `true` for a catalog that dropped nothing - either because it loaded cleanly, or because it
    /// has no concept of a drop at all. The two are not distinguishable from this type alone; see
    /// [`super::SemanticCatalog::load_status`]'s default-method doc for why that is the intended
    /// shape.
    pub const fn is_empty(&self) -> bool {
        self.total == 0
    }

    /// How many elements were dropped in total, across every reason.
    pub const fn total(&self) -> usize {
        self.total
    }

    /// How many were dropped per reason, keyed by the adapter's own stable reason code (e.g.
    /// `sutura_catalog_datahub::report::SkipReason::code`).
    pub const fn counts(&self) -> &BTreeMap<&'static str, usize> {
        &self.counts
    }

    /// The retained, bounded example elements - never wider than the producing adapter's own
    /// retention limit, and empty for an adapter (or a caller) that never populated one. **Strictly
    /// more sensitive than [`Self::counts`]: a reader must hold its own, narrower capability before
    /// showing this to a caller** - see the type-level doc.
    #[must_use]
    pub fn offenders(&self) -> &[SkippedElement] {
        &self.offenders
    }

    /// Folds `other` into `self`, summing `total`, merging `counts` reason by reason, and
    /// appending `offenders` up to [`MERGED_OFFENDER_LIMIT`] - how a deployment with more than one
    /// open catalog reduces each one's status to a single value (`OpenedCatalogs::load_status` in
    /// `sutura-cli`). Each catalog's list is already bounded; this bounds the merged one too, so
    /// `total` exceeding `offenders().len()` is how a reader learns the list was truncated.
    pub fn merge(&mut self, other: &Self) {
        self.total += other.total;
        for (&reason, &count) in &other.counts {
            *self.counts.entry(reason).or_insert(0) += count;
        }
        let room = MERGED_OFFENDER_LIMIT.saturating_sub(self.offenders.len());
        self.offenders.extend(other.offenders.iter().take(room).cloned());
    }
}

/// The most offenders a merged [`CatalogLoadStatus`] keeps, however many catalogs it folds.
pub const MERGED_OFFENDER_LIMIT: usize = 100;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{CatalogLoadStatus, MERGED_OFFENDER_LIMIT, SkippedElement};

    #[test]
    fn a_merged_status_keeps_exact_totals_but_a_bounded_offender_list() {
        let one = |n: usize| {
            let offenders = (0..n)
                .map(|i| SkippedElement::new(format!("urn:{i}"), None, None, "invalid_column"))
                .collect();
            CatalogLoadStatus::with_offenders(n, BTreeMap::from([("invalid_column", n)]), offenders)
        };
        let mut merged = one(60);
        merged.merge(&one(60));
        assert_eq!(merged.total(), 120);
        assert_eq!(merged.counts(), &BTreeMap::from([("invalid_column", 120)]));
        assert_eq!(merged.offenders().len(), MERGED_OFFENDER_LIMIT);
    }
}
