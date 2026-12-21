//! A caller-scoped read of one pinned bundle - `docs/adr/0028-who-may-see-a-metric.md`.
//!
//! [`crate::pinned::SemanticCatalog::load`] takes no request context, so a per-caller filter
//! cannot live there. [`ScopedView`] borrows the bundle instead. Mapping a claim to a
//! [`GrantedAudiences`] is deployment policy, done above this crate.

use crate::catalog::{Audience, GrantedAudiences, Metric, Model};
use crate::model::{MetricName, ModelName};
use crate::pinned::PinnedDefinitions;
use crate::visibility::HiddenModels;

/// Everything, or a caller's granted set. See [`ScopedView::everything`] and
/// [`ScopedView::granted_by`] for who may construct each.
#[derive(Debug)]
enum Scope {
    Everything,
    Granted(GrantedAudiences),
}

/// A read of a [`PinnedDefinitions`] narrowed to what one caller may see.
///
/// Both fields are private; no struct literal outside this module compiles:
///
/// ```compile_fail
/// use sutura_domain::pinned::{PinnedDefinitions, view::ScopedView};
///
/// fn _by_hand(pinned: &PinnedDefinitions) -> ScopedView<'_> {
///     ScopedView { pinned, scope: sutura_domain::pinned::view::Scope::Everything }
/// }
/// ```
///
/// The compiling twin:
///
/// ```
/// use sutura_domain::pinned::PinnedDefinitions;
/// use sutura_domain::pinned::view::ScopedView;
///
/// fn _read(pinned: &PinnedDefinitions) -> usize {
///     ScopedView::everything(pinned).metrics().count()
/// }
/// ```
#[derive(Debug)]
pub struct ScopedView<'a> {
    pinned: &'a PinnedDefinitions,
    scope: Scope,
    /// Models a source declined to show this caller - [`Self::hiding`]. Empty unless a transport
    /// asked the service which ones.
    hidden: HiddenModels,
}

impl<'a> ScopedView<'a> {
    /// Every metric, unfiltered - for the surfaces `docs/adr/0028` names as retaining the whole
    /// bundle. Public, so not sealed against misuse, and only review keeps a renderer from reading a
    /// bare `&PinnedDefinitions` instead.
    #[inline]
    #[must_use]
    pub const fn everything(pinned: &'a PinnedDefinitions) -> Self {
        Self {
            pinned,
            scope: Scope::Everything,
            hidden: HiddenModels::none(),
        }
    }

    /// A caller mapped to this set.
    #[inline]
    #[must_use]
    pub const fn granted_by(pinned: &'a PinnedDefinitions, granted: GrantedAudiences) -> Self {
        Self {
            pinned,
            scope: Scope::Granted(granted),
            hidden: HiddenModels::none(),
        }
    }

    /// This view without `hidden`'s models, nor any metric that reads one, nor any relationship
    /// that ends at one - `docs/adr/20261125083027-catalog-visibility-per-caller.md`.
    ///
    /// Only removes, whatever `hidden` holds: it is added to what is already hidden. A whole-bundle
    /// view narrowed this way is no longer [`Self::is_everything`].
    #[must_use]
    pub fn hiding(mut self, hidden: HiddenModels) -> Self {
        self.hidden = self.hidden.and(hidden);
        self
    }

    /// The bundle this view borrows from - for provenance, which is the whole bundle's digest.
    #[inline]
    #[must_use]
    pub const fn pinned(&self) -> &'a PinnedDefinitions {
        self.pinned
    }

    /// Whether this is the whole-bundle view - `docs/adr/0028`'s "explicit whole-bundle" case,
    /// the `TheDeploymentItself` caller and every operator-side command. A caller-scoped knowledge
    /// read needs to know it, because not every knowledge kind has a metric to inherit visibility
    /// from: an unscoped absence has no referent, and per the ADR is withheld unless a catalog-wide
    /// audience is granted, which only this view represents.
    #[inline]
    #[must_use]
    pub fn is_everything(&self) -> bool {
        matches!(&self.scope, Scope::Everything) && self.hidden.is_empty()
    }

    /// One metric, if declared AND this caller may see it - absent, not undescribed.
    #[must_use]
    pub fn metric(&self, name: &MetricName) -> Option<&'a Metric> {
        let metric = self.pinned.definitions().metric(name)?;
        self.visible(metric).then_some(metric)
    }

    /// Every metric this caller may see.
    pub fn metrics(&self) -> impl Iterator<Item = &'a Metric> + '_ {
        self.pinned
            .definitions()
            .metrics()
            .values()
            .filter(|metric| self.visible(metric))
    }

    /// One model, if declared AND this caller may see it - the rule [`Self::models`] lists by.
    #[must_use]
    pub fn model(&self, name: &ModelName) -> Option<&'a Model> {
        let model = self.pinned.definitions().model(name)?;
        self.visible_model(model).then_some(model)
    }

    /// Whether this caller may be told `name`: false only for a model this bundle declares and this
    /// caller may not see. A name the bundle does not declare is outside the loaded scope and
    /// discloses nothing it holds.
    #[must_use]
    pub fn may_name(&self, name: &ModelName) -> bool {
        self.pinned
            .definitions()
            .model(name)
            .is_none_or(|model| self.visible_model(model))
    }

    /// Models with an explicit audience visible to this caller. A whole-bundle view sees all.
    pub fn models(&self) -> impl Iterator<Item = &'a Model> + '_ {
        self.pinned
            .definitions()
            .models()
            .values()
            .filter(|model| self.visible_model(model))
    }

    /// A relationship is descriptive only when both endpoint models and every key are visible.
    pub fn relationships(&self) -> impl Iterator<Item = &'a crate::catalog::Relationship> + '_ {
        self.pinned.definitions().relationships().values().filter(|relationship| {
            self.model(relationship.origin_model())
                .zip(self.model(relationship.target_model()))
                .is_some_and(|(origin, target)| {
                    relationship
                        .keys()
                        .iter()
                        .all(|key| origin.column(key.origin()).is_some() && target.column(key.target()).is_some())
                })
        })
    }

    fn visible(&self, metric: &Metric) -> bool {
        let granted = match &self.scope {
            Scope::Everything => true,
            Scope::Granted(granted) => metric.audience().visible_to(granted.as_set()),
        };
        granted && !self.reads_hidden(metric)
    }

    /// Whether this caller may see a model with this audience. A caller must also check that the
    /// model is present in this view before exposing a catalog contribution under its name.
    #[must_use]
    pub fn may_see_model_audience(&self, audience: Option<&Audience>) -> bool {
        match &self.scope {
            Scope::Everything => true,
            Scope::Granted(granted) => audience.is_some_and(|value| value.visible_to(granted.as_set())),
        }
    }

    /// Whether `metric` reads a hidden model: its own, a measure term's, or one a dimension's
    /// relationship chain passes through. A metric over catalog-authored SQL is judged by its own
    /// model alone - the text is not read for the tables it names.
    fn reads_hidden(&self, metric: &Metric) -> bool {
        if self.hidden.is_empty() {
            return false;
        }
        let definitions = self.pinned.definitions();
        let hidden = |model: &ModelName| self.hidden.hides(model);
        hidden(metric.model())
            || metric
                .measure()
                .is_some_and(|measure| measure.models().into_iter().flatten().any(hidden))
            || metric
                .dimensions()
                .values()
                .filter_map(|dimension| dimension.via())
                .flatten()
                .any(|hop| {
                    definitions
                        .relationship(hop)
                        .is_some_and(|relationship| hidden(relationship.origin_model()) || hidden(relationship.target_model()))
                })
    }

    fn visible_model(&self, model: &Model) -> bool {
        self.may_see_model_audience(model.audience()) && !self.hidden.hides(model.name())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{GrantedAudiences, ScopedView};
    use crate::capabilities::MetadataCapabilities;
    use crate::catalog::{Audience, AudienceGrant, Definitions, Description, Metric, Model};
    use crate::knowledge::Knowledge;
    use crate::measure::{AggregatedColumn, Measure, Term};
    use crate::model::{Aggregate, AudienceId, ColumnName, Grain, MetricName, ModelName, SourceName, TableName};
    use crate::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

    fn column(raw: &str) -> ColumnName {
        ColumnName::parse(raw).expect("a test column is a column")
    }

    fn audience_id(raw: &str) -> AudienceId {
        AudienceId::parse(raw).expect("a test audience id is one")
    }

    fn model() -> Model {
        Model::new(
            ModelName::parse("orders").expect("a test model is a model"),
            SourceName::parse("local").expect("a test source is a source"),
            TableName::parse("orders").expect("a test table is a table"),
            BTreeSet::from([column("amount"), column("occurred_at")]),
            Description::default(),
        )
    }

    fn metric(name: &str, audience: Audience) -> Metric {
        Metric::new(
            MetricName::parse(name).expect("a test metric is a metric"),
            ModelName::parse("orders").expect("a test model is a model"),
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount")))),
            Vec::new(),
            column("occurred_at"),
            BTreeSet::from([Grain::Month]),
            Vec::new(),
            None,
            Description::default(),
            audience,
        )
        .expect("no dimensions to duplicate")
    }

    fn restricted(id: &str) -> Audience {
        Audience::Restricted(AudienceGrant::parse(BTreeSet::from([audience_id(id)])).expect("one id grants"))
    }

    fn bundle(metrics: Vec<Metric>) -> PinnedDefinitions {
        let definitions = Definitions::assemble(vec![model()], Vec::new(), metrics).expect("the test bundle is consistent");
        PinnedDefinitions::pin(
            DefinitionVersion::parse("test-1").expect("a test version is a version"),
            definitions.clone(),
            Knowledge::none(),
            ContributionManifest::single(
                SourceName::parse("local").expect("a test source is a source"),
                Contribution::of(MetadataCapabilities::produced(&definitions, &Knowledge::none())),
            ),
        )
        .expect("the test bundle hashes")
    }

    #[test]
    fn everything_sees_a_restricted_metric_that_nobody_was_granted() {
        let pinned = bundle(vec![
            metric("open_metric", Audience::Open),
            metric("finance_metric", restricted("finance")),
        ]);
        let view = ScopedView::everything(&pinned);
        assert_eq!(view.metrics().count(), 2);
        assert!(view.metric(&MetricName::parse("finance_metric").expect("a name")).is_some());
    }

    #[test]
    fn a_caller_with_no_grant_sees_only_the_open_metrics() {
        let pinned = bundle(vec![
            metric("open_metric", Audience::Open),
            metric("finance_metric", restricted("finance")),
        ]);
        let view = ScopedView::granted_by(&pinned, GrantedAudiences::none());
        assert_eq!(
            view.metrics().map(|metric| metric.name().as_str()).collect::<Vec<_>>(),
            vec!["open_metric"]
        );
        assert!(view.metric(&MetricName::parse("finance_metric").expect("a name")).is_none());
    }

    #[test]
    fn two_callers_with_different_grants_see_different_catalogs_from_one_bundle() {
        let pinned = bundle(vec![
            metric("open_metric", Audience::Open),
            metric("finance_metric", restricted("finance")),
        ]);
        let outsider = ScopedView::granted_by(&pinned, GrantedAudiences::none());
        let finance = ScopedView::granted_by(&pinned, GrantedAudiences::of(BTreeSet::from([audience_id("finance")])));
        assert_eq!(outsider.metrics().count(), 1);
        assert_eq!(finance.metrics().count(), 2);
        // Same bundle, so the digest a caller reads off provenance is identical for both.
        assert_eq!(outsider.pinned().digest(), finance.pinned().digest());
    }

    /// `docs/adr/0028`: an unmapped group neither grants nor vetoes a mapped one in the same claim.
    #[test]
    fn one_mapped_audience_among_several_granted_is_enough() {
        let pinned = bundle(vec![metric("finance_metric", restricted("finance"))]);
        let view = ScopedView::granted_by(
            &pinned,
            GrantedAudiences::of(BTreeSet::from([audience_id("engineering"), audience_id("finance")])),
        );
        assert_eq!(view.metrics().count(), 1);
    }
}
