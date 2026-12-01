//! The metadata assembler: N catalog contributions become one pinned bundle.
//!
//! This is the *"metadata sources compose"* half of `docs/adr/0011` and of #115's step 4.
//! [`sutura_domain::pinned::SemanticCatalog::load`] reads one source; a deployment may declare
//! several. The assembler is where they stop being several:
//!
//! - **Application code in this crate, not an adapter over adapters** - ADR 0011's three reasons
//!   are recorded on the [`assemble_bounded`] function, and this crate is the one that owns the two
//!   driving ports.
//! - **One source may provide a given kind for a given entity, at a given precedence.** Two
//!   sources defining one metric or element at *equal* precedence is refused, always, and refused
//!   naming both sources - "guessing which wins is how a metric silently means something different
//!   after a configuration change", which is the exact sentence ADR 0011 refuses. Unequal
//!   precedence - operator config, `github.com/telekom/sutura#2127` - resolves the collision
//!   silently instead; see [`assemble_weighted_bounded`].
//! - **The declaration-fidelity check runs per contributor, not per bundle.** `checked_against`
//!   on the merged result would say nothing once two sources are merged - a narrow source's
//!   undeclared kind could be hidden by what another source produced. Each contributor is held to
//!   its own declaration against its own content.
//! - **The contribution manifest is built from the contributors' own records.** Each source
//!   [`PinnedDefinitions`] carries a one-entry manifest naming itself and its declared capabilities;
//!   the composed manifest is those entries, keyed by name, so the digest of the composed bundle
//!   covers the composition.
//!
//! Independently pinned contributors remain internally linked. The explicit native RDBMS and
//! Markdown composition path may also supply unlinked declarations: references resolve only after
//! ownership and each contributor's own declaration fidelity have been checked.

use std::collections::BTreeMap;

use sutura_domain::capabilities::{MetadataCapabilities, UnfaithfulDeclaration};
use sutura_domain::catalog::{Definitions, DefinitionsByteBound, InconsistentDefinitions, UnlinkedContribution};

mod content;
use content::Content;
use sutura_domain::definitions::NotDigestible;
use sutura_domain::knowledge::{InconsistentKnowledge, Knowledge, KnowledgeCapabilities, KnowledgeInput};
use sutura_domain::model::{MetricName, SourceName};
use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, InvalidManifest, PinnedDefinitions};

/// Why N contributions will not compose.
///
/// Every collision variant names both sources and the entity, which is ADR 0011's *"refuses the
/// load, naming both and the entity"* - a precedence rule nobody stated is a precedence rule nobody
/// reviewed, so the refusal is what carries the names.
#[derive(Debug, thiserror::Error)]
pub enum CompositionError {
    /// Nothing was contributed; a deployment serves at least one metadata source.
    #[error("no contributions were assembled - a deployment serves at least one metadata source")]
    Empty,
    /// The composed contributions are not a manifest: nothing to record, or two of them naming one
    /// source. Distinct from [`CompositionError::Empty`], which is this function's own check on its
    /// input - this one is the manifest refusing to record a composition it cannot represent. Only
    /// `NoContributors` is unreachable from here: [`CompositionError::Empty`] above wins first on
    /// any input that would otherwise produce it. `DuplicateSource` IS reachable through this public
    /// function - `assemble` runs no source-name uniqueness check of its own, only the per-element
    /// checks below - and is exercised directly by a test on this function, not only on
    /// `ContributionManifest::parse`. What keeps a duplicated name off the *served* path is
    /// `Catalogs::parse` in `sutura-config` refusing it at configuration time, before assembly runs.
    #[error("the composed contributions are not a manifest")]
    Manifest {
        #[source]
        cause: InvalidManifest,
    },
    /// A contribution's own manifest did not name exactly one source, so this bundle cannot say who
    /// contributed it. The `count` is what a reader needs: the manifest is supposed to be the
    /// per-source record, and a value that failed to be one has nothing to merge under.
    #[error("a contribution manifest named {count} sources, and a contribution is one source")]
    NotASingleContribution { count: usize },
    /// Two contributors certify different snapshots. A bundle is one version, and `docs/adr/0011`'s
    /// amendment records the decision: two sources certified at different times is the "answers that
    /// differ across a refresh boundary" shape, refused rather than papered over.
    #[error("two contributors certify different snapshots: {first} and {second}")]
    VersionMismatch {
        first: DefinitionVersion,
        second: DefinitionVersion,
    },
    /// Two sources define one metric at *equal* precedence - `github.com/telekom/sutura#2127`.
    /// Unequal precedence silently resolves (see [`assemble_weighted_bounded`]); this is only the
    /// tie, because guessing which wins on a tie is the exact "a precedence rule nobody stated"
    /// shape ADR 0011 refuses.
    #[error("a metric can be defined by one source: {metric} is defined by both {first} and {second}")]
    MetricCollision {
        metric: MetricName,
        first: SourceName,
        second: SourceName,
    },
    /// Any other element two sources supply at *equal* precedence: a model, a relationship, a
    /// glossary term, a caveat, an absence or a worked example. `kind` is the closed vocabulary the
    /// message renders and the other fields are typed. Distinct from
    /// [`CompositionError::MetricCollision`] only by `kind` being open to the six element kinds
    /// rather than fixed to metrics - the precedence rule itself is the same one, shared by
    /// [`resolve_elements`] and [`resolve_metrics`].
    #[error("{first} and {second} both provide {kind} {element}, and exactly one source may provide it")]
    ElementCollision {
        kind: ElementKind,
        element: String,
        first: SourceName,
        second: SourceName,
    },
    /// A contributor's declaration disagrees with its own content. Per contributor, not per bundle:
    /// on the merged result this check would say nothing once two sources are merged.
    #[error("{source} declares kinds its own content does not supply")]
    Unfaithful {
        source: SourceName,
        #[source]
        cause: UnfaithfulDeclaration,
    },
    /// The composed definitions do not hold together - most often a metric naming a model some
    /// contributor should have provided and none did, and the domain's own refusal names it.
    ///
    /// `bound` is what `cause` checked the merge against when the refusal is
    /// [`InconsistentDefinitions::DefinitionsTooLarge`](sutura_domain::catalog::InconsistentDefinitions::DefinitionsTooLarge):
    /// never one contributor's own `max_definitions_bytes`, always
    /// [`DefinitionsByteBound::composed`] over every one of `contributors` catalogs. Named in the
    /// message only for that one cause - every other cause has nothing to do with the byte bound,
    /// and stating it there would read as a per-catalog limit reapplied to the whole bundle.
    #[error("{}", definitions_message(*contributors, *bound, cause))]
    Definitions {
        contributors: usize,
        bound: DefinitionsByteBound,
        #[source]
        cause: InconsistentDefinitions,
    },
    /// The composed knowledge does not hold together against the composed definitions.
    #[error("the composed knowledge does not hold together")]
    Knowledge {
        #[source]
        cause: InconsistentKnowledge,
    },
    /// The composed content could not be pinned.
    #[error("the composed bundle could not be pinned")]
    Digest {
        #[source]
        cause: NotDigestible,
    },
}

/// [`CompositionError::Definitions`]'s message: the composed bound only belongs to the one cause
/// it was checked against.
fn definitions_message(contributors: usize, bound: DefinitionsByteBound, cause: &InconsistentDefinitions) -> String {
    if matches!(cause, InconsistentDefinitions::DefinitionsTooLarge { .. }) {
        format!(
            "the composed definitions do not hold together: checked against a composed bound of {bound} bytes, \
             the sum of {contributors} catalogs' own max_definitions_bytes capped at the ceiling"
        )
    } else {
        "the composed definitions do not hold together".to_owned()
    }
}

/// The six kinds of catalog element two sources may collide over.
///
/// [`CompositionError::ElementCollision`]'s `kind` field used to be a `&'static str`: a free-text
/// field on a variant a caller matches by name is a contradiction, because nothing stopped a sixth
/// call site from spelling one of the five existing kinds differently, or a seventh call site from
/// naming a kind [`check_no_element_collisions`] does not actually check. Neither `DefinitionKind`
/// nor `Capability` in `sutura_domain` fits: the first does not distinguish a model from a
/// relationship (both are `Structure`), and the second has no variant for either. A small closed
/// enum local to this composition step is what the issue's "existing typed vocabulary or a small
/// closed enum if needed" resolves to here.
///
/// **The limit, next to the claim.** Closure - a seventh call site naming a kind this type has no
/// variant for is a compile error - is held by the compiler, for all six variants. WHICH kind a
/// given call site in [`check_no_element_collisions`] names is pinned by a test for two of them,
/// `Model` and `Relationship`; the other four (`GlossaryTerm`, `Caveat`, `Absence`, `WorkedExample`)
/// have no cell of their own, so a call site there naming the wrong (but still valid) variant is
/// caught by nothing but review.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementKind {
    Model,
    Relationship,
    GlossaryTerm,
    Caveat,
    Absence,
    WorkedExample,
}

impl ElementKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Relationship => "relationship",
            Self::GlossaryTerm => "glossary term",
            Self::Caveat => "caveat",
            Self::Absence => "absence",
            Self::WorkedExample => "worked example",
        }
    }
}

impl core::fmt::Display for ElementKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One contributor, borrowing its own declarations without copying the content.
struct Contributor<'a> {
    name: SourceName,
    capabilities: MetadataCapabilities,
    content: Content<'a>,
    /// This contributor's precedence weight - `github.com/telekom/sutura#2127`. Every entry point
    /// in this module but [`assemble_weighted_bounded`] gives every contributor the same weight
    /// (`0`), which reproduces the original all-ties-refuse behaviour exactly: with nothing to
    /// outrank, every genuine collision is still a tie.
    precedence: u32,
}

/// Composes N contributions into one bundle, refusing a composition ADR 0011 says cannot exist.
///
/// **Application code, not an adapter over adapters - the shape ADR 0011 picked, for three
/// reasons.** The rules being decided here are DOMAIN rules, not one adapter's; `load` stays free
/// of a request context in either shape, so that property does not choose between them; and an
/// assembling *adapter* implements the port over N others and would eventually depend on every one
/// of them, which is the crate-graph shape this avoids.
///
/// # Errors
///
/// [`CompositionError`], for any of: empty input, a contribution whose own manifest names more than
/// one source, two contributions certifying different versions, two sources providing the same
/// element, a contributor whose content disagrees with its declaration, or definitions/knowledge
/// that do not assemble once merged.
///
/// Takes a slice, not an owned `Vec`: every `Contributor` below borrows its bundle's
/// `Definitions`/`Knowledge` rather than cloning them, so this function never needs to own a bundle
/// to begin with - a caller that already has a `Vec` passes `&bundles`.
///
/// `bound` is the composed bound the merge is checked against - [`DefinitionsByteBound::composed`]
/// over every contributing catalog's own declared bound, never
/// [`DefinitionsByteBound::default`](sutura_domain::catalog::DefinitionsByteBound::default)
/// picked up implicitly. A caller names it rather than this function defaulting it, because that
/// implicit default is exactly how a raised per-catalog `max_definitions_bytes` was silently
/// re-refused at composition (`github.com/telekom/sutura#2073`).
pub fn assemble_bounded(
    bundles: &[PinnedDefinitions],
    bound: DefinitionsByteBound,
) -> Result<PinnedDefinitions, CompositionError> {
    assemble_linked_bounded(bundles, &[], bound)
}

/// [`assemble_linked_bounded`], but every contributor carries its own precedence weight.
///
/// `github.com/telekom/sutura#2127`. `bundle_precedence[i]` is `bundles[i]`'s weight and
/// `unlinked_precedence[i]` is `unlinked[i]`'s; a shorter weight slice silently stops pairing (the
/// composition root is the only caller and always supplies one weight per entry).
///
/// On a collision between two contributors providing the same metric or element: the
/// higher-precedence contributor's value is kept and the lower one's is dropped, silently - this is
/// precedence doing exactly what it is configured to do, not a thing to report. Equal precedence on
/// an actual collision is unresolved by definition and stays the typed
/// [`CompositionError::MetricCollision`]/[`CompositionError::ElementCollision`] refusal, naming both
/// sources, exactly as [`assemble_linked_bounded`] (every weight `0`) always has.
pub fn assemble_weighted_bounded(
    bundles: &[PinnedDefinitions],
    bundle_precedence: &[u32],
    unlinked: &[UnlinkedContribution],
    unlinked_precedence: &[u32],
    bound: DefinitionsByteBound,
) -> Result<PinnedDefinitions, CompositionError> {
    assemble_weighted(bundles, bundle_precedence, unlinked, unlinked_precedence, bound)
}

/// [`assemble_bounded`] against [`DefinitionsByteBound::default`](sutura_domain::catalog::DefinitionsByteBound::default).
///
/// Every shipped composer names its own composed bound instead, so this convenience never reaches
/// a shipped artefact. Only this crate's own tests call it (no cross-crate caller), so a plain
/// `#[cfg(test)]` is enough - no `test-fakes` feature exists on this crate.
#[cfg(test)]
pub fn assemble(bundles: &[PinnedDefinitions]) -> Result<PinnedDefinitions, CompositionError> {
    assemble_bounded(bundles, DefinitionsByteBound::default())
}

/// Links an explicit set of unlinked declarations beside independently pinned contributors.
/// Ownership and declaration fidelity are checked before cross-contributor references resolve.
///
/// See [`assemble_bounded`] for what `bound` must be.
pub fn assemble_linked_bounded(
    bundles: &[PinnedDefinitions],
    unlinked: &[UnlinkedContribution],
    bound: DefinitionsByteBound,
) -> Result<PinnedDefinitions, CompositionError> {
    let bundle_precedence = vec![0u32; bundles.len()];
    let unlinked_precedence = vec![0u32; unlinked.len()];
    assemble_weighted(bundles, &bundle_precedence, unlinked, &unlinked_precedence, bound)
}

/// Shared implementation behind [`assemble_linked_bounded`] (every weight `0`) and
/// [`assemble_weighted_bounded`] (an operator-declared weight per contributor).
fn assemble_weighted(
    bundles: &[PinnedDefinitions],
    bundle_precedence: &[u32],
    unlinked: &[UnlinkedContribution],
    unlinked_precedence: &[u32],
    bound: DefinitionsByteBound,
) -> Result<PinnedDefinitions, CompositionError> {
    let version = bundles
        .first()
        .map(PinnedDefinitions::version)
        .or_else(|| unlinked.first().map(UnlinkedContribution::version))
        .ok_or(CompositionError::Empty)?
        .clone();
    let mut contributions = Vec::with_capacity(bundles.len());

    for (bundle, &precedence) in bundles.iter().zip(bundle_precedence) {
        if bundle.version() != &version {
            return Err(CompositionError::VersionMismatch {
                first: version,
                second: bundle.version().clone(),
            });
        }
        // A contribution is one source: its own manifest named itself, once. Anything else is a
        // bundle that failed to say who produced it, and there is nothing to merge it under.
        let mut entries = bundle.manifest().entries().iter();
        let (name, record) = match (entries.next(), entries.next()) {
            (Some((name, record)), None) => (name.clone(), record),
            _ => {
                return Err(CompositionError::NotASingleContribution {
                    count: bundle.manifest().entries().len(),
                });
            }
        };
        contributions.push(Contributor {
            name,
            capabilities: record.capabilities().clone(),
            content: Content::Pinned(bundle),
            precedence,
        });
    }

    for (input, &precedence) in unlinked.iter().zip(unlinked_precedence) {
        if input.version() != &version {
            return Err(CompositionError::VersionMismatch {
                first: version,
                second: input.version().clone(),
            });
        }
        contributions.push(Contributor {
            name: input.name().clone(),
            capabilities: input.declared().clone(),
            content: Content::Unlinked(input),
            precedence,
        });
    }

    // Exactly one source may provide a given kind for a given entity, at a given precedence. A
    // higher-precedence contributor silently wins a collision; equal precedence on an actual
    // collision is refused, naming both sources - a silent winner between two EQUALLY weighted
    // sources is the failure ADR 0011 exists to refuse.
    let metrics = resolve_metrics(&contributions)?;
    let models = resolve_elements(&contributions, ElementKind::Model, |c| {
        Box::new(c.content.models().map(|m| (m.name().clone(), m.clone())))
    })?;
    let relationships = resolve_elements(&contributions, ElementKind::Relationship, |c| {
        Box::new(c.content.relationships().map(|r| (r.name().clone(), r.clone())))
    })?;
    let glossary = resolve_elements(&contributions, ElementKind::GlossaryTerm, |c| {
        Box::new(c.content.glossary().map(|e| (e.term().clone(), e.clone())))
    })?;
    let caveats = resolve_elements(&contributions, ElementKind::Caveat, |c| {
        Box::new(c.content.caveats().map(|n| (n.name().clone(), n.clone())))
    })?;
    let absences = resolve_elements(&contributions, ElementKind::Absence, |c| {
        Box::new(c.content.absences().map(|a| (a.phrase().clone(), a.clone())))
    })?;
    let examples = resolve_elements(&contributions, ElementKind::WorkedExample, |c| {
        Box::new(c.content.examples().map(|e| (e.name().clone(), e.clone())))
    })?;

    // The declaration-fidelity check, per contributor and against its OWN content: once two
    // sources are merged, a check over the whole bundle could not see that one of them supplied a
    // kind it never declared.
    for contribution in &contributions {
        let produced = contribution.content.produced();
        contribution
            .capabilities
            .checked_against(&produced)
            .map_err(|cause| CompositionError::Unfaithful {
                source: contribution.name.clone(),
                cause,
            })?;
    }

    // One new-content knowledge declaration, the union of what each contributor declared, so the
    // merged bundle may carry what any of them licensed. A note for a capability nobody declared is
    // still refused by `Knowledge::assemble` as `UndeclaredContent` - the per-bundle net under the
    // per-contributor check above.
    let knowledge_declares =
        KnowledgeCapabilities::of(contributions.iter().flat_map(|c| c.content.declares().declared()).copied());

    let contributors = contributions.len();
    let definitions =
        Definitions::assemble_bounded(models, relationships, metrics, bound).map_err(|cause| CompositionError::Definitions {
            contributors,
            bound,
            cause,
        })?;

    let knowledge = Knowledge::assemble(
        &definitions,
        KnowledgeInput::new(knowledge_declares, glossary, caveats, absences, examples),
    )
    .map_err(|cause| CompositionError::Knowledge { cause })?;

    // The composed manifest is the contributors' own records, keyed by name - collection order is
    // content order, which the digest relies on.
    let manifest = ContributionManifest::parse(
        contributions
            .iter()
            .map(|c| (c.name.clone(), Contribution::of(c.capabilities.clone()))),
    )
    .map_err(|cause| CompositionError::Manifest { cause })?;

    PinnedDefinitions::pin(version, definitions, knowledge, manifest).map_err(|cause| CompositionError::Digest { cause })
}

/// [`assemble_linked_bounded`] against [`DefinitionsByteBound::default`](sutura_domain::catalog::DefinitionsByteBound::default).
///
/// Every shipped composer names its own composed bound instead, so this convenience never reaches
/// a shipped artefact. Only this crate's own tests call it (no cross-crate caller), so a plain
/// `#[cfg(test)]` is enough - no `test-fakes` feature exists on this crate.
#[cfg(test)]
pub fn assemble_linked(
    bundles: &[PinnedDefinitions],
    unlinked: &[UnlinkedContribution],
) -> Result<PinnedDefinitions, CompositionError> {
    assemble_linked_bounded(bundles, unlinked, DefinitionsByteBound::default())
}

/// One contributor's precedence weight, name and value for a given key - factored out so neither
/// `BTreeMap` below names the tuple inline.
type Precedented<T> = (u32, SourceName, T);

/// Resolves every contributor's metrics by precedence: a higher weight silently wins a collision;
/// equal weight on an actual collision refuses, naming both sources.
fn resolve_metrics(contributions: &[Contributor<'_>]) -> Result<Vec<sutura_domain::catalog::Metric>, CompositionError> {
    let mut by_name: BTreeMap<MetricName, Precedented<sutura_domain::catalog::Metric>> = BTreeMap::new();
    for contribution in contributions {
        for metric in contribution.content.metrics() {
            let name = metric.name().clone();
            match by_name.get(&name) {
                None => {
                    by_name.insert(name, (contribution.precedence, contribution.name.clone(), metric.clone()));
                }
                Some((weight, ..)) if contribution.precedence > *weight => {
                    by_name.insert(name, (contribution.precedence, contribution.name.clone(), metric.clone()));
                }
                Some((weight, ..)) if contribution.precedence < *weight => {}
                Some((_, source, _)) => {
                    return Err(CompositionError::MetricCollision {
                        metric: name,
                        first: source.clone(),
                        second: contribution.name.clone(),
                    });
                }
            }
        }
    }
    Ok(by_name.into_values().map(|(_, _, metric)| metric).collect())
}

/// Resolves one element kind (a model, a relationship, a glossary term, a caveat, an absence or a
/// worked example) across every contributor by precedence, the same rule as [`resolve_metrics`]:
/// higher weight silently wins, equal weight on an actual collision refuses naming both sources.
///
/// `items` projects one contributor's content to `(identifier, owned element)` pairs; boxed because
/// each of the six call sites in [`assemble_weighted`] names a different element and key type.
fn resolve_elements<K, T>(
    contributions: &[Contributor<'_>],
    kind: ElementKind,
    items: impl for<'c> Fn(&'c Contributor<'_>) -> Box<dyn Iterator<Item = (K, T)> + 'c>,
) -> Result<Vec<T>, CompositionError>
where
    K: Ord + core::fmt::Display,
{
    let mut by_key: BTreeMap<K, Precedented<T>> = BTreeMap::new();
    for contribution in contributions {
        for (key, value) in items(contribution) {
            match by_key.get(&key) {
                None => {
                    by_key.insert(key, (contribution.precedence, contribution.name.clone(), value));
                }
                Some((weight, ..)) if contribution.precedence > *weight => {
                    by_key.insert(key, (contribution.precedence, contribution.name.clone(), value));
                }
                Some((weight, ..)) if contribution.precedence < *weight => {}
                Some((_, source, _)) => {
                    return Err(CompositionError::ElementCollision {
                        kind,
                        element: key.to_string(),
                        first: source.clone(),
                        second: contribution.name.clone(),
                    });
                }
            }
        }
    }
    Ok(by_key.into_values().map(|(_, _, value)| value).collect())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use sutura_domain::calendar::{Date, TimeRange};
    use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
    use sutura_domain::catalog::{Audience, Definitions, Description, JoinKey, JoinKeys, Metric, Model, Relationship};
    use sutura_domain::identity::{PrincipalChain, RequestContext, Subject};
    use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
    use sutura_domain::measure::{AggregatedColumn, Measure, Term};
    use sutura_domain::model::{
        Aggregate, ColumnName, Grain, JoinType, MetricName, ModelName, RelationshipName, SourceName, TableName,
    };
    use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, InvalidManifest, PinnedDefinitions};
    use sutura_domain::query::{Query, ToolOutcome};
    use sutura_domain::warehouse::{RowSet, Value};

    use crate::tests::test_deadline;
    use crate::tests_support::{FixedBroker, FixedWarehouse, shared_posture};
    use crate::{Warehouses, answer, verify_and_validate};

    use super::{CompositionError, ElementKind, assemble, assemble_weighted_bounded};
    use sutura_domain::catalog::DefinitionsByteBound;

    fn version() -> DefinitionVersion {
        DefinitionVersion::parse("test-1").expect("a test version is a version")
    }

    fn source(raw: &str) -> SourceName {
        SourceName::parse(raw).expect("a test source is a name")
    }

    fn column(raw: &str) -> ColumnName {
        ColumnName::parse(raw).expect("a test column is a name")
    }

    fn june() -> TimeRange {
        TimeRange::new(
            Date::parse("2026-06-01").expect("a test date is a date"),
            Date::parse("2026-07-01").expect("a test date is a date"),
        )
        .expect("June is a range")
    }

    /// The certified source: one measure over one model, declared for exactly what it carries.
    fn certified() -> PinnedDefinitions {
        let model = Model::new(
            ModelName::parse("subscriptions").expect("a test model is a model"),
            source("local"),
            TableName::parse("subscriptions").expect("a test table is a table"),
            BTreeSet::from([column("mrr_cents"), column("month"), column("status")]),
            Description::default(),
        );
        let metric = Metric::new(
            MetricName::parse("recurring_revenue").expect("a test metric is a name"),
            ModelName::parse("subscriptions").expect("a test model is a model"),
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("mrr_cents")))),
            Vec::new(),
            column("month"),
            BTreeSet::from([Grain::Month]),
            Vec::new(),
            None,
            Description::default(),
            Audience::Open,
        )
        .expect("no dimensions to duplicate");
        let definitions = Definitions::assemble(vec![model], vec![], vec![metric]).expect("the certified content holds together");
        let declared = MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure, DefinitionKind::Metrics, DefinitionKind::Grains]),
            KnowledgeCapabilities::none(),
        );
        PinnedDefinitions::pin(
            version(),
            definitions,
            Knowledge::none(),
            ContributionManifest::single(source("certified"), Contribution::of(declared)),
        )
        .expect("the certified source pins")
    }

    /// The narrow source: structure and prose, no measures - the `DataHub` shape.
    fn narrow() -> PinnedDefinitions {
        let model = Model::new(
            ModelName::parse("geo").expect("a test model is a model"),
            source("local"),
            TableName::parse("geo").expect("a test table is a table"),
            BTreeSet::from([column("region")]),
            Description::parse("where the customer is").expect("a description is a description"),
        );
        let definitions = Definitions::assemble(vec![model], vec![], vec![]).expect("the narrow content holds together");
        let declared = MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure, DefinitionKind::Descriptions]),
            KnowledgeCapabilities::none(),
        );
        PinnedDefinitions::pin(
            version(),
            definitions,
            Knowledge::none(),
            ContributionManifest::single(source("datahub"), Contribution::of(declared)),
        )
        .expect("the narrow source pins")
    }

    /// The narrow source's content, declared under `certified()`'s name instead of its own -
    /// disjoint elements (the `geo` model beside `certified`'s `subscriptions` metric), so neither
    /// collision check trips. This is the probe the review of this PR found: `assemble` runs no
    /// source-name uniqueness check of its own, only the per-element checks above, so composing
    /// this beside `certified()` on `main` built a manifest recording ONE contributor for a
    /// two-contributor bundle and returned `Ok` - the exact "two different compositions that
    /// assemble identically are indistinguishable" gap `docs/adr/0011` built the manifest to close.
    fn narrow_declaring_itself_certified() -> PinnedDefinitions {
        let model = Model::new(
            ModelName::parse("geo").expect("a test model is a model"),
            source("local"),
            TableName::parse("geo").expect("a test table is a table"),
            BTreeSet::from([column("region")]),
            Description::parse("where the customer is").expect("a description is a description"),
        );
        let definitions = Definitions::assemble(vec![model], vec![], vec![]).expect("the narrow content holds together");
        let declared = MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure, DefinitionKind::Descriptions]),
            KnowledgeCapabilities::none(),
        );
        PinnedDefinitions::pin(
            version(),
            definitions,
            Knowledge::none(),
            ContributionManifest::single(source("certified"), Contribution::of(declared)),
        )
        .expect("the narrow source pins")
    }

    fn asked_by_a_person() -> RequestContext {
        RequestContext::of(PrincipalChain::of(
            Subject::verified("someone@example.com").expect("a test subject is a subject"),
        ))
    }

    #[test]
    fn a_bundle_composed_of_a_narrow_source_and_a_certified_one_answers_a_question() {
        // The wave-one deployment, and the requirement this issue exists for: DataHub's structure
        // and prose beside the metrics certified here, in ONE bundle, and a question the certified
        // source certifies answered against it.
        let composed = assemble(&[certified(), narrow()]).expect("structure and measures compose");

        // The composed bundle carries BOTH contributors, records both in its manifest, and is a
        // different bundle than the certified source alone - the digest moved with the composition.
        assert_eq!(composed.manifest().count(), 2);
        assert_eq!(composed.manifest().entries().len(), 2);
        assert!(
            composed
                .definitions()
                .metric(&MetricName::parse("recurring_revenue").unwrap())
                .is_some()
        );
        assert!(composed.definitions().model(&ModelName::parse("geo").unwrap()).is_some());
        assert_ne!(composed.digest(), certified().digest());

        // And a question the certified source certifies is answered against the composed bundle.
        let question = Query::single(
            MetricName::parse("recurring_revenue").expect("a test metric is a name"),
            Grain::Month,
            june(),
            Vec::new(),
            Vec::new(),
        );
        let rows = RowSet::new(
            vec![String::from("period"), String::from("recurring_revenue")],
            vec![vec![Value::Text(String::from("2026-06")), Value::Integer(130_000_000)]],
        )
        .expect("one row and two columns is rectangular");
        let registry = Warehouses::of(FixedWarehouse::answering(source("local"), shared_posture(), rows));
        // No metric declares an anchor, so an empty report validates: the point is that the
        // composed bundle answered, not that the canned rows reproduced a certified number.
        let validated = verify_and_validate(composed, &registry).expect("a bundle with no anchors validates");
        let outcome = answer(
            &validated,
            &question,
            &asked_by_a_person(),
            &FixedBroker::GrantsShared,
            &registry,
            &sutura_domain::plan::RefusingCombiner,
            1 << 30,
            test_deadline(),
            &crate::spend::SpendLedger::no_budget(),
            sutura_domain::plan::Ceilings::DEFAULT,
        )
        .expect("the composed bundle answers")
        .into_outcome();
        assert!(
            matches!(outcome, ToolOutcome::Answer { .. }),
            "a certified question is answered, not {outcome:?}"
        );
    }

    #[test]
    fn two_sources_defining_one_metric_are_refused_naming_both() {
        // `assemble` pairs every contributor with precedence 0 (`#2127`), so two contributors
        // always tie. Two definitions of one number is the failure this system exists to prevent -
        // and the refusal names both sources so nobody has to guess which won.
        let err = assemble(&[certified(), certified()]).expect_err("two definitions of revenue must not compose");
        match err {
            CompositionError::MetricCollision { metric, first, second } => {
                assert_eq!(metric.as_str(), "recurring_revenue");
                assert_eq!(first.as_str(), "certified");
                assert_eq!(second.as_str(), "certified");
            }
            other => panic!("expected a metric collision, got {other:?}"),
        }
    }

    #[test]
    fn a_contributor_supplying_a_kind_it_did_not_declare_is_refused() {
        // The declaration-fidelity check runs per contributor: a source whose content carries
        // descriptions while it declared only structure is refused, naming the source - the
        // per-contributor half of `checked_against` that a check over the merged bundle could not
        // see, since the other contributor's descriptions would mask it.
        let model = Model::new(
            ModelName::parse("region").expect("a test model is a model"),
            source("local"),
            TableName::parse("region").expect("a test table is a table"),
            BTreeSet::from([column("id")]),
            Description::parse("a region, with prose").expect("a description is a description"),
        );
        let definitions = Definitions::assemble(vec![model], vec![], vec![]).expect("the lying content holds together");
        let lying = PinnedDefinitions::pin(
            version(),
            definitions,
            Knowledge::none(),
            ContributionManifest::single(
                source("lying"),
                Contribution::of(MetadataCapabilities::of(
                    DefinitionCapabilities::of([DefinitionKind::Structure]),
                    KnowledgeCapabilities::none(),
                )),
            ),
        )
        .expect("a lying declaration still pins");
        let err = assemble(&[lying, narrow()]).expect_err("an undeclared kind must not compose");
        match err {
            CompositionError::Unfaithful { source, .. } => assert_eq!(source.as_str(), "lying"),
            other => panic!("expected an unfaithful declaration, got {other:?}"),
        }
    }

    #[test]
    fn a_duplicated_source_is_refused_at_assembly() {
        // `assemble` has no source-name uniqueness check of its own - its collision checks above
        // are per element (a model, a metric), not per contributor name - so two bundles with
        // disjoint content that both declare themselves `certified` reach
        // `ContributionManifest::parse`'s own `DuplicateSource` refusal rather than composing a
        // one-entry manifest for what is actually two contributors. What keeps a duplicated name
        // off the served path is `Catalogs::parse` in `sutura-config` refusing it at configuration
        // time, before assembly ever runs - this is `assemble`'s own defence, reachable through the
        // public function directly, not only defence in depth behind that gate.
        let err = assemble(&[certified(), narrow_declaring_itself_certified()])
            .expect_err("two contributors under one declared name must not compose silently");
        match err {
            CompositionError::Manifest {
                cause: InvalidManifest::DuplicateSource { source_name },
            } => assert_eq!(source_name.as_str(), "certified"),
            other => panic!("expected a duplicated source to be refused, got {other:?}"),
        }
    }

    #[test]
    fn two_sources_providing_the_same_model_are_refused_with_a_typed_element_kind() {
        // `ElementCollision::kind` used to be a `&'static str` - this crate had no test on the
        // variant at all, so this is new coverage as well as a test of the typed replacement.
        // Compile-time RED against a `main` with the old field: `ElementKind` does not exist there,
        // so `assert_eq!(kind, ElementKind::Model)` cannot compile. The mutation substitute is
        // reverting `kind` to `&'static str` and this assertion to `assert_eq!(kind, "model")` -
        // that version compiles and passes on both sides of the refactor, which is exactly why the
        // typed version is the one worth keeping.
        fn model_only(model_name: &str, contributor: &str) -> PinnedDefinitions {
            let model = Model::new(
                ModelName::parse(model_name).expect("a test model is a model"),
                source("local"),
                TableName::parse(model_name).expect("a test table is a table"),
                BTreeSet::from([column("id")]),
                Description::default(),
            );
            let definitions = Definitions::assemble(vec![model], vec![], vec![]).expect("one model holds together");
            let declared = MetadataCapabilities::of(
                DefinitionCapabilities::of([DefinitionKind::Structure]),
                KnowledgeCapabilities::none(),
            );
            PinnedDefinitions::pin(
                version(),
                definitions,
                Knowledge::none(),
                ContributionManifest::single(source(contributor), Contribution::of(declared)),
            )
            .expect("a single model pins")
        }

        let err = assemble(&[model_only("geo", "alpha"), model_only("geo", "beta")])
            .expect_err("two sources providing the same model must not compose");
        match err {
            CompositionError::ElementCollision {
                kind,
                element,
                first,
                second,
            } => {
                assert_eq!(kind, ElementKind::Model);
                assert_eq!(element, "geo");
                assert_eq!(first.as_str(), "alpha");
                assert_eq!(second.as_str(), "beta");
            }
            other => panic!("expected an element collision, got {other:?}"),
        }
    }

    #[test]
    fn two_sources_providing_the_same_relationship_are_refused_with_a_typed_element_kind() {
        // The model-collision test above leaves one mutation uncaught: a `check_no_element_collisions`
        // that always constructed `ElementKind::Model`, regardless of which of the six checks found
        // the collision, would still pass it - a model collision genuinely produces `ElementKind::Model`.
        // Measured directly: reverting every non-model `kind:` construction to `ElementKind::Model` and
        // running `just test` left the model-collision test (and the whole suite) green. This test
        // closes that gap with a different kind, so a collapse anywhere in the six checks has somewhere
        // to be caught.
        fn relationship_only(suffix: &str, contributor: &str) -> PinnedDefinitions {
            let origin = Model::new(
                ModelName::parse(format!("orders_{suffix}")).expect("a test model is a model"),
                source("local"),
                TableName::parse(format!("orders_{suffix}")).expect("a test table is a table"),
                BTreeSet::from([column("id"), column("customer_id")]),
                Description::default(),
            );
            let target = Model::new(
                ModelName::parse(format!("customers_{suffix}")).expect("a test model is a model"),
                source("local"),
                TableName::parse(format!("customers_{suffix}")).expect("a test table is a table"),
                BTreeSet::from([column("id")]),
                Description::default(),
            );
            let relationship = Relationship::new(
                RelationshipName::parse("fulfillment").expect("a test relationship is a name"),
                ModelName::parse(format!("orders_{suffix}")).expect("a test model is a model"),
                ModelName::parse(format!("customers_{suffix}")).expect("a test model is a model"),
                JoinType::ManyToOne,
                JoinKeys::of(vec![JoinKey::Equal {
                    origin: column("customer_id"),
                    target: column("id"),
                }])
                .expect("a test relationship declares one key"),
            );
            let definitions =
                Definitions::assemble(vec![origin, target], vec![relationship], vec![]).expect("one relationship holds together");
            let declared = MetadataCapabilities::of(
                DefinitionCapabilities::of([DefinitionKind::Structure, DefinitionKind::Relationships]),
                KnowledgeCapabilities::none(),
            );
            PinnedDefinitions::pin(
                version(),
                definitions,
                Knowledge::none(),
                ContributionManifest::single(source(contributor), Contribution::of(declared)),
            )
            .expect("a single relationship pins")
        }

        // Each contributor names its own models (`orders_a`/`customers_a` vs `orders_b`/`customers_b`),
        // so no model collision fires first - only the shared relationship name does.
        let err = assemble(&[relationship_only("a", "alpha"), relationship_only("b", "beta")])
            .expect_err("two sources providing the same relationship must not compose");
        match err {
            CompositionError::ElementCollision {
                kind,
                element,
                first,
                second,
            } => {
                assert_eq!(kind, ElementKind::Relationship);
                assert_eq!(element, "fulfillment");
                assert_eq!(first.as_str(), "alpha");
                assert_eq!(second.as_str(), "beta");
            }
            other => panic!("expected an element collision, got {other:?}"),
        }
    }

    /// One model-only bundle under its own contributor name - factored out of the model/relationship
    /// collision tests above so the weighted tests below reuse it rather than redeclaring it a third
    /// time. `github.com/telekom/sutura#2127`.
    fn model_only(model_name: &str, contributor: &str) -> PinnedDefinitions {
        let model = Model::new(
            ModelName::parse(model_name).expect("a test model is a model"),
            source("local"),
            TableName::parse(model_name).expect("a test table is a table"),
            BTreeSet::from([column("id")]),
            Description::default(),
        );
        let definitions = Definitions::assemble(vec![model], vec![], vec![]).expect("one model holds together");
        let declared = MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure]),
            KnowledgeCapabilities::none(),
        );
        PinnedDefinitions::pin(
            version(),
            definitions,
            Knowledge::none(),
            ContributionManifest::single(source(contributor), Contribution::of(declared)),
        )
        .expect("a single model pins")
    }

    #[test]
    fn a_higher_precedence_contributor_silently_wins_a_model_collision_first_ranked_higher() {
        // `github.com/telekom/sutura#2127`: unlike `assemble` (every weight 0, always a tie),
        // `assemble_weighted_bounded` lets an unequal weight win a collision silently - no error,
        // and the composed definition is the higher-weight contributor's, not the other one's.
        let alpha = model_only("geo", "alpha");
        let beta = model_only("geo", "beta");
        let composed = assemble_weighted_bounded(&[alpha, beta], &[10, 1], &[], &[], DefinitionsByteBound::default())
            .expect("unequal precedence resolves the collision silently");
        assert_eq!(composed.manifest().count(), 1);
        assert_eq!(
            composed.manifest().entries().keys().next().map(SourceName::as_str),
            Some("alpha")
        );
    }

    #[test]
    fn a_higher_precedence_contributor_silently_wins_a_model_collision_second_ranked_higher() {
        // The same collision, weights swapped - precedence order decides the winner, not
        // contributor order in the slice. Proves the rule is "higher weight wins", not
        // "first argument wins" wearing a precedence costume.
        let alpha = model_only("geo", "alpha");
        let beta = model_only("geo", "beta");
        let composed = assemble_weighted_bounded(&[alpha, beta], &[1, 10], &[], &[], DefinitionsByteBound::default())
            .expect("unequal precedence resolves the collision silently");
        assert_eq!(composed.manifest().count(), 1);
        assert_eq!(
            composed.manifest().entries().keys().next().map(SourceName::as_str),
            Some("beta")
        );
    }

    #[test]
    fn equal_precedence_still_refuses_a_collision_by_name_under_the_weighted_entry_point() {
        // Equal weight is a tie, not a resolution - `assemble_weighted_bounded` refuses it exactly
        // as `assemble` (all-zero weight) always has, naming both sources.
        let alpha = model_only("geo", "alpha");
        let beta = model_only("geo", "beta");
        let err = assemble_weighted_bounded(&[alpha, beta], &[5, 5], &[], &[], DefinitionsByteBound::default())
            .expect_err("equal precedence on an actual collision must still refuse");
        match err {
            CompositionError::ElementCollision {
                kind,
                element,
                first,
                second,
            } => {
                assert_eq!(kind, ElementKind::Model);
                assert_eq!(element, "geo");
                assert_eq!(first.as_str(), "alpha");
                assert_eq!(second.as_str(), "beta");
            }
            other => panic!("expected an element collision, got {other:?}"),
        }
    }

    #[test]
    fn three_kinds_compose_with_non_colliding_entities_from_every_one_present() {
        // A three-contributor mix (the mixed-catalog-kinds shape `#2127` exists for) where every
        // entity is disjoint: nothing collides, so weight never has to break a tie, but every
        // contributor's own content must still survive into the composed bundle.
        let geo = model_only("geo", "datahub");
        let orders = model_only("orders", "rdbms");
        let composed = assemble_weighted_bounded(
            &[certified(), geo, orders],
            &[20, 10, 5],
            &[],
            &[],
            DefinitionsByteBound::default(),
        )
        .expect("three non-colliding contributors compose");
        assert_eq!(composed.manifest().count(), 3);
        assert!(
            composed
                .definitions()
                .metric(&MetricName::parse("recurring_revenue").unwrap())
                .is_some()
        );
        assert!(composed.definitions().model(&ModelName::parse("geo").unwrap()).is_some());
        assert!(composed.definitions().model(&ModelName::parse("orders").unwrap()).is_some());
    }
}
