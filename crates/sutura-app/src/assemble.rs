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
//!   instead, and logs the drop at `info`; see [`assemble_weighted_bounded`].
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

use std::collections::{BTreeMap, BTreeSet};

use sutura_domain::capabilities::{MetadataCapabilities, UnfaithfulDeclaration};
use sutura_domain::catalog::{
    CatalogPrecedence, Definitions, DefinitionsByteBound, InconsistentDefinitions, UnlinkedContribution,
};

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
    /// Unequal precedence resolves, logging the drop at `info` (see [`assemble_weighted_bounded`]);
    /// this is only the tie, because guessing which wins on a tie is the exact "a precedence rule nobody stated"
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
/// naming a kind [`resolve_elements`] does not actually check. Neither `DefinitionKind`
/// nor `Capability` in `sutura_domain` fits: the first does not distinguish a model from a
/// relationship (both are `Structure`), and the second has no variant for either. A small closed
/// enum local to this composition step is what the issue's "existing typed vocabulary or a small
/// closed enum if needed" resolves to here.
///
/// **The limit, next to the claim.** Closure - a seventh call site naming a kind this type has no
/// variant for is a compile error - is held by the compiler, for all six variants. WHICH kind a
/// given call site in [`resolve_elements`] names is pinned by a test for two of them,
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
    precedence: CatalogPrecedence,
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
/// `github.com/telekom/sutura#2127`. Each bundle/contribution is paired with its own weight, rather
/// than taking a parallel `&[CatalogPrecedence]` slice - a caller cannot drop one entry from either
/// side without the pairing itself shrinking too, which a zipped-but-separate pair of slices does
/// not prevent (a shorter weight slice used to silently stop pairing; a mismatched length is no
/// longer representable).
///
/// On a collision between two contributors providing the same metric or element: the
/// higher-precedence contributor's value is kept and the lower one's is dropped without a refusal -
/// this is precedence doing exactly what it is configured to do, and it is logged at `info`. Equal
/// precedence on an actual collision is unresolved by definition and stays the typed
/// [`CompositionError::MetricCollision`]/[`CompositionError::ElementCollision`] refusal, naming both
/// sources, exactly as [`assemble_linked_bounded`] (every weight `0`) always has.
///
/// **The limit:** metric names that differ only in ASCII case are one metric here. A glossary
/// entry, caveat or worked example that names the dropped twin's own spelling no longer resolves, so
/// the composition is refused without naming a source. An exact twin's notes resolve against the
/// winner. It fails closed and nothing is served.
pub fn assemble_weighted_bounded(
    bundles: &[(PinnedDefinitions, CatalogPrecedence)],
    unlinked: &[(UnlinkedContribution, CatalogPrecedence)],
    bound: DefinitionsByteBound,
) -> Result<PinnedDefinitions, CompositionError> {
    let bundles: Vec<_> = bundles.iter().map(|(bundle, precedence)| (bundle, *precedence)).collect();
    let unlinked: Vec<_> = unlinked.iter().map(|(input, precedence)| (input, *precedence)).collect();
    assemble_weighted(&bundles, &unlinked, bound)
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
    let zero = CatalogPrecedence::new(0);
    let bundles: Vec<_> = bundles.iter().map(|bundle| (bundle, zero)).collect();
    let unlinked: Vec<_> = unlinked.iter().map(|input| (input, zero)).collect();
    assemble_weighted(&bundles, &unlinked, bound)
}

/// Shared implementation behind [`assemble_linked_bounded`] (every weight `0`) and
/// [`assemble_weighted_bounded`] (an operator-declared weight per contributor).
fn assemble_weighted<'a>(
    bundles: &[(&'a PinnedDefinitions, CatalogPrecedence)],
    unlinked: &[(&'a UnlinkedContribution, CatalogPrecedence)],
    bound: DefinitionsByteBound,
) -> Result<PinnedDefinitions, CompositionError> {
    let version = bundles
        .first()
        .map(|(bundle, _)| bundle.version())
        .or_else(|| unlinked.first().map(|(input, _)| input.version()))
        .ok_or(CompositionError::Empty)?
        .clone();
    let mut contributions = Vec::with_capacity(bundles.len());

    for (bundle, precedence) in bundles {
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
            precedence: *precedence,
        });
    }

    for (input, precedence) in unlinked {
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
            precedence: *precedence,
        });
    }

    // Exactly one source may provide a given kind for a given entity, at a given precedence. A
    // higher-precedence contributor wins a collision, and the drop is logged at `info`; equal
    // precedence on an actual collision is refused, naming both sources - a silent winner between two EQUALLY weighted
    // sources is the failure ADR 0011 exists to refuse.
    // A contributor that lost at least one actual collision, and never won one anywhere else, is
    // excluded from the composed manifest - `github.com/telekom/sutura#2127` review: it
    // contributed nothing to the result, so recording it as a source would claim provenance it
    // does not hold. `losers` names only sources an explicit collision dropped; it is NOT the
    // complement of "won something" - a contributor that simply has no items of a given kind, or
    // none at all (a declared-empty catalog, or the pre-existing single-kind/zero-precedence
    // path, where nothing ever collides), never enters `losers` and stays in the manifest exactly
    // as it always has.
    let mut winners: BTreeSet<SourceName> = BTreeSet::new();
    let mut losers: BTreeSet<SourceName> = BTreeSet::new();

    let metrics = resolve_metrics(&contributions, &mut winners, &mut losers)?;
    let models = resolve_elements(&contributions, ElementKind::Model, &mut winners, &mut losers, |c| {
        Box::new(c.content.models().map(|m| (m.name().clone(), m.clone())))
    })?;
    let relationships = resolve_elements(&contributions, ElementKind::Relationship, &mut winners, &mut losers, |c| {
        Box::new(c.content.relationships().map(|r| (r.name().clone(), r.clone())))
    })?;
    let glossary = resolve_elements(&contributions, ElementKind::GlossaryTerm, &mut winners, &mut losers, |c| {
        Box::new(c.content.glossary().map(|e| (e.term().clone(), e.clone())))
    })?;
    let caveats = resolve_elements(&contributions, ElementKind::Caveat, &mut winners, &mut losers, |c| {
        Box::new(c.content.caveats().map(|n| (n.name().clone(), n.clone())))
    })?;
    let absences = resolve_elements(&contributions, ElementKind::Absence, &mut winners, &mut losers, |c| {
        Box::new(c.content.absences().map(|a| (a.phrase().clone(), a.clone())))
    })?;
    let examples = resolve_elements(&contributions, ElementKind::WorkedExample, &mut winners, &mut losers, |c| {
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

    // The composed manifest is every contributor's own record, keyed by name, EXCEPT a pure
    // loser - one that lost an actual collision and won nothing elsewhere, so it contributed
    // nothing to `definitions`/`knowledge` and is not a source of the result. A contributor that
    // never entered a collision (nothing to lose) stays in, declared-empty or not. Collection
    // order is content order, which the digest relies on.
    let manifest = ContributionManifest::parse(
        contributions
            .iter()
            .filter(|c| !losers.contains(&c.name) || winners.contains(&c.name))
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
type Precedented<T> = (CatalogPrecedence, SourceName, T);

/// Resolves every contributor's metrics by precedence: a higher weight wins a collision and the
/// drop is logged at `info`; equal weight on an actual collision refuses, naming both sources. Names
/// that differ only in ASCII case are one metric here, because [`Definitions::assemble_bounded`]
/// refuses such a pair; the collision names the later spelling.
///
/// **The limit:** a dropped twin's glossary entries, caveats and worked examples still name its own
/// spelling, which no longer resolves, so [`Knowledge::assemble`] refuses the composition without
/// naming a source. An exact twin's notes resolve against the winner, so this is the one place a
/// folded twin is treated less gracefully. It fails closed and nothing is served.
fn resolve_metrics(
    contributions: &[Contributor<'_>],
    winners: &mut BTreeSet<SourceName>,
    losers: &mut BTreeSet<SourceName>,
) -> Result<Vec<sutura_domain::catalog::Metric>, CompositionError> {
    let mut by_name: BTreeMap<String, Precedented<sutura_domain::catalog::Metric>> = BTreeMap::new();
    for contribution in contributions {
        for metric in contribution.content.metrics() {
            let name = metric.name().clone();
            let folded = name.as_str().to_ascii_lowercase();
            match by_name.get(&folded) {
                None => {
                    by_name.insert(folded, (contribution.precedence, contribution.name.clone(), metric.clone()));
                }
                Some((weight, dropped, loser)) if contribution.precedence > *weight => {
                    tracing::info!(
                        metric = %name,
                        dropped_metric = %loser.name(),
                        winner = %contribution.name,
                        dropped = %dropped,
                        "mixed-catalog precedence override"
                    );
                    losers.insert(dropped.clone());
                    by_name.insert(folded, (contribution.precedence, contribution.name.clone(), metric.clone()));
                }
                Some((weight, existing, winner)) if contribution.precedence < *weight => {
                    tracing::info!(
                        metric = %winner.name(),
                        dropped_metric = %name,
                        winner = %existing,
                        dropped = %contribution.name,
                        "mixed-catalog precedence override"
                    );
                    losers.insert(contribution.name.clone());
                }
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
    Ok(by_name
        .into_values()
        .map(|(_, source, metric)| {
            winners.insert(source);
            metric
        })
        .collect())
}

/// Resolves one element kind (a model, a relationship, a glossary term, a caveat, an absence or a
/// worked example) across every contributor by precedence, the same rule as [`resolve_metrics`]:
/// higher weight wins and the drop is logged at `info`, equal weight on an actual collision refuses
/// naming both sources.
///
/// `items` projects one contributor's content to `(identifier, owned element)` pairs; boxed because
/// each of the six call sites in [`assemble_weighted`] names a different element and key type.
fn resolve_elements<K, T>(
    contributions: &[Contributor<'_>],
    kind: ElementKind,
    winners: &mut BTreeSet<SourceName>,
    losers: &mut BTreeSet<SourceName>,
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
                Some((weight, dropped, _)) if contribution.precedence > *weight => {
                    tracing::info!(
                        element = %key,
                        ?kind,
                        winner = %contribution.name,
                        dropped = %dropped,
                        "mixed-catalog precedence override"
                    );
                    losers.insert(dropped.clone());
                    by_key.insert(key, (contribution.precedence, contribution.name.clone(), value));
                }
                Some((weight, existing, _)) if contribution.precedence < *weight => {
                    tracing::info!(
                        element = %key,
                        ?kind,
                        winner = %existing,
                        dropped = %contribution.name,
                        "mixed-catalog precedence override"
                    );
                    losers.insert(contribution.name.clone());
                }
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
    Ok(by_key
        .into_values()
        .map(|(_, source, value)| {
            winners.insert(source);
            value
        })
        .collect())
}

#[cfg(test)]
mod tests;
