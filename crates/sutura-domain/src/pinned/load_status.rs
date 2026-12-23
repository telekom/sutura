//! What [`super::SemanticCatalog::load_status`] returns - split out of `pinned.rs` to keep that
//! file under the hygiene gate's line cap; both types are re-exported at `crate::pinned` so every
//! existing `sutura_domain::pinned::CatalogLoadStatus` path keeps working unchanged.

use std::collections::BTreeMap;

use super::offender_limit::OffenderLimit;
use super::skip_effect::SkipEffect;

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
    effect: Option<SkipEffect>,
}

impl SkippedElement {
    /// An element with no stated effect; [`Self::with_effect`] states one.
    pub fn new(urn: impl Into<String>, platform: Option<String>, element: Option<String>, reason: &'static str) -> Self {
        Self {
            urn: urn.into(),
            platform,
            element,
            reason,
            effect: None,
        }
    }

    #[must_use]
    pub const fn with_effect(mut self, effect: SkipEffect) -> Self {
        self.effect = Some(effect);
        self
    }

    /// What the skip cost, for a producer that states it; `None` for one that does not.
    #[must_use]
    pub const fn effect(&self) -> Option<SkipEffect> {
        self.effect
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
    models: usize,
    effects: BTreeMap<SkipEffect, usize>,
    /// The per-reason limit the producer kept offenders at. Read only by [`Self::merge`], so it is
    /// not part of the serialized status.
    #[serde(skip)]
    offender_limit: OffenderLimit,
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
            models: 0,
            effects: BTreeMap::new(),
            offender_limit: OffenderLimit::DEFAULT,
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
            models: 0,
            effects: BTreeMap::new(),
            offender_limit: OffenderLimit::DEFAULT,
        }
    }

    /// Records how many skips had each [`SkipEffect`]. A producer that states effects passes the
    /// tally of the skips it counts in `total`; a producer that states none adds nothing, so a
    /// merged status can sum to less than its `total`. Nothing checks the tally against `total`.
    #[must_use]
    pub fn with_effects(mut self, effects: BTreeMap<SkipEffect, usize>) -> Self {
        self.effects = effects;
        self
    }

    /// Records the per-reason limit the offenders were kept at, so a merge does not cut them below
    /// it. A status never given one carries [`OffenderLimit::DEFAULT`].
    #[must_use]
    pub const fn with_offender_limit(mut self, limit: OffenderLimit) -> Self {
        self.offender_limit = limit;
        self
    }

    /// Attaches the count of models the composed bundle actually kept, once the whole load has
    /// gone through - `github.com/telekom/sutura#2142`. A setter rather than a constructor
    /// argument: only the composition root holds the merged [`super::PinnedDefinitions`] this is
    /// read from, so it is attached once, after every catalog's own drop status has already been
    /// merged - never re-derived per adapter, because a model count (unlike an offender) has no
    /// per-contributor identity to lose by being counted this way.
    #[must_use]
    pub const fn with_model_count(mut self, models: usize) -> Self {
        self.models = models;
        self
    }

    /// How many models the composed bundle actually kept, as of the last load - zero for a status
    /// nothing ever attached one to, including every adapter's own [`super::SemanticCatalog::load_status`]
    /// override, which never calls [`Self::with_model_count`] itself.
    pub const fn models(&self) -> usize {
        self.models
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

    /// How many skips had each [`SkipEffect`]; empty for a producer that states none.
    pub const fn effects(&self) -> &BTreeMap<SkipEffect, usize> {
        &self.effects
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

    /// [`Self::offenders`], grouped by [`SkippedElement::reason`] and ordered by reason code
    /// (`BTreeMap` order) rather than left in encounter order - `github.com/telekom/sutura#2152`
    /// part b. [`Self::offenders`] itself arrives interleaved across reasons, since nothing
    /// upstream of this type groups while merging; every reader that renders the list - the CLI's
    /// `catalog-status` and the HTTP/MCP status-detail route - groups it the same way, so this is
    /// the one place that grouping is done rather than three. **Still strictly as sensitive as
    /// [`Self::offenders`]** - this is a view over the same data, not a narrower one.
    #[must_use]
    pub fn offenders_by_reason(&self) -> BTreeMap<&'static str, Vec<&SkippedElement>> {
        let mut grouped: BTreeMap<&'static str, Vec<&SkippedElement>> = BTreeMap::new();
        for offender in &self.offenders {
            grouped.entry(offender.reason()).or_default().push(offender);
        }
        grouped
    }

    /// Folds `other` into `self`, summing `total`, merging `counts` reason by reason, summing
    /// `effects`, and merging `offenders` per reason, each capped at [`MERGED_OFFENDER_LIMIT_PER_REASON`], or at the larger
    /// [`OffenderLimit`] of the two statuses when that is above it - how a
    /// deployment with more than one open catalog reduces each one's status to a single value
    /// (`OpenedCatalogs::load_status` in `sutura-cli`). Appending in encounter order (the first
    /// catalog's offenders, then the second's, up to one shared cap) let a catalog merged first
    /// with many offenders of a common reason crowd out a reason only the catalog merged second
    /// ever reported - merging per reason instead means the second catalog's own rare reason
    /// always gets its own room, same as `sutura_catalog_datahub::report::LoadReport::new`'s
    /// per-reason retention it is usually built from. Each catalog's list is already bounded;
    /// this bounds the merged one too, so a reason's count exceeding its retained offenders is
    /// how a reader learns that reason's list was truncated.
    pub fn merge(&mut self, other: &Self) {
        let cap = MERGED_OFFENDER_LIMIT_PER_REASON
            .max(self.offender_limit.get())
            .max(other.offender_limit.get());
        self.offender_limit = self.offender_limit.max(other.offender_limit);
        self.total += other.total;
        for (&reason, &count) in &other.counts {
            *self.counts.entry(reason).or_insert(0) += count;
        }
        for (&effect, &count) in &other.effects {
            *self.effects.entry(effect).or_insert(0) += count;
        }
        let mut kept_per_reason: BTreeMap<&'static str, usize> = BTreeMap::new();
        self.offenders.retain(|offender| {
            let kept = kept_per_reason.entry(offender.reason()).or_insert(0);
            *kept += 1;
            *kept <= cap
        });
        for kept in kept_per_reason.values_mut() {
            *kept = (*kept).min(cap);
        }
        for offender in &other.offenders {
            let kept = kept_per_reason.entry(offender.reason()).or_insert(0);
            if *kept < cap {
                self.offenders.push(offender.clone());
                *kept += 1;
            }
        }
        self.models = self.models.saturating_add(other.models);
    }
}

/// The most offenders a merged [`CatalogLoadStatus`] keeps for any single reason code, unless a
/// merged status carries a larger [`OffenderLimit`].
///
/// However many catalogs are folded - replaces a flat shared cap across every reason
/// (`github.com/telekom/sutura#2152` part b), for the same reason a single-catalog
/// `sutura_catalog_datahub::report::LoadReport` retains per reason rather than in one shared
/// queue.
pub const MERGED_OFFENDER_LIMIT_PER_REASON: usize = 20;

/// One named catalog's own [`CatalogLoadStatus`], kept apart from the merged aggregate.
///
/// `github.com/telekom/sutura#2142`'s follow-up: a deployment mixing more than one catalog *kind*
/// (`OpenedCatalogs::Mixed`) can otherwise only see the merged total, which hides a single empty
/// catalog behind a healthy neighbour's nonzero model count. Limited to `Mixed` deployments - a
/// single-kind vector of the same adapter (possibly several instances) still only reports merged,
/// since nothing upstream of this type currently names which instance is which.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PerCatalogStatus {
    name: String,
    status: CatalogLoadStatus,
}

impl PerCatalogStatus {
    #[must_use]
    pub const fn new(name: String, status: CatalogLoadStatus) -> Self {
        Self { name, status }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub const fn status(&self) -> &CatalogLoadStatus {
        &self.status
    }

    /// `true` for a catalog that kept zero models despite having something to load - the
    /// scenario `github.com/telekom/sutura#2142` names: one empty catalog next to a healthy one,
    /// invisible in a merged-only total.
    #[must_use]
    pub const fn degraded(&self) -> bool {
        self.status.total() > 0 && self.status.models() == 0
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{CatalogLoadStatus, MERGED_OFFENDER_LIMIT_PER_REASON, SkippedElement};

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
        assert_eq!(merged.offenders().len(), MERGED_OFFENDER_LIMIT_PER_REASON);
    }

    /// `github.com/telekom/sutura#2152` part b: a rare reason the SECOND catalog reports must
    /// survive the merge even when the first catalog already filled a common reason's own slice.
    #[test]
    fn a_second_catalogs_rare_reason_survives_the_merge() {
        let common = (0..150)
            .map(|i| SkippedElement::new(format!("urn:common:{i}"), None, None, "invalid_column"))
            .collect();
        let first = CatalogLoadStatus::with_offenders(150, BTreeMap::from([("invalid_column", 150)]), common);
        let rare = vec![SkippedElement::new("urn:rare:0", None, None, "duplicate_model")];
        let second = CatalogLoadStatus::with_offenders(1, BTreeMap::from([("duplicate_model", 1)]), rare);

        let mut merged = first;
        merged.merge(&second);

        assert_eq!(merged.total(), 151);
        assert!(
            merged.offenders().iter().any(|o| o.reason() == "duplicate_model"),
            "the second catalog's rare reason must not be crowded out by the first catalog's common one"
        );
    }

    #[test]
    fn a_model_count_is_attached_once_and_read_back() {
        let status = CatalogLoadStatus::default().with_model_count(0);
        assert_eq!(status.models(), 0);
        assert_eq!(status.total(), 0, "a zero-model load is not a drop");
    }

    #[test]
    fn merging_sums_the_model_count_too() {
        let mut merged = CatalogLoadStatus::default().with_model_count(2);
        merged.merge(&CatalogLoadStatus::default().with_model_count(3));
        assert_eq!(merged.models(), 5);
    }
}
