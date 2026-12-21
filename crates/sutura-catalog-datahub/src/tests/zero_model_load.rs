//! `github.com/telekom/sutura#2142`: a non-strict load that kept zero models must not pin a
//! declaration that composition would later call unfaithful. `#2151` generalises the same point
//! to a load that keeps models but finds no relationship between any of them.
//!
//! `catalog.load()` succeeding is necessary but not sufficient - it is `PinnedDefinitions::pin`'s
//! own digest check, not `assemble_weighted`'s per-contributor fidelity check
//! (`crates/sutura-app/src/assemble.rs`), that these cases exercise directly: the pinned
//! manifest's declared [`MetadataCapabilities`] must agree with [`MetadataCapabilities::produced`]
//! of the bundle it pins, the same comparison `checked_against` makes at composition time.

use sutura_domain::capabilities::{DeclarableKind, DefinitionKind, MetadataCapabilities, UnfaithfulDeclaration};
use sutura_domain::catalog::DefinitionsByteBound;

use super::*;

/// A snapshot with zero datasets is a deployment with zero loadable content, not a defect - the
/// load succeeds, and what it pins agrees with what it produced.
///
/// RED against base: before `github.com/telekom/sutura#2142`'s fix, `DataHubCatalog::load` always
/// pinned `<Self as SemanticCatalog>::capabilities()`, which declares `Structure`, `Descriptions`
/// and `Relationships` unconditionally - so the `checked_against` call below fails with
/// `UnfaithfulDeclaration::Unprovided { kind: Structure }` on base, and passes once `load` pins the
/// all-conditional declaration for a non-strict, zero-model load instead.
#[test]
fn a_zero_dataset_non_strict_load_pins_a_declaration_its_own_empty_content_satisfies() {
    let snapshot = Snapshot::new(Vec::new(), Vec::new(), Vec::new());
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("zero loadable datasets is not a load refusal");
    assert!(
        pinned.definitions().models().is_empty(),
        "nothing to load produces nothing loaded"
    );

    let mut entries = pinned.manifest().entries().iter();
    let (_, record) = entries.next().expect("one contributor pinned itself");
    assert!(entries.next().is_none(), "a single catalog pins a single contribution");

    let produced = MetadataCapabilities::produced(pinned.definitions(), pinned.knowledge());
    record
        .capabilities()
        .checked_against(&produced)
        .expect("the pinned declaration agrees with the empty content it pins");
}

/// A snapshot with models and zero relationships still starts: the declaration pinned demotes
/// only `Relationships`, the one kind this bundle does not carry.
///
/// RED against base: before `github.com/telekom/sutura#2151`'s fix, `DataHubCatalog::load` pinned
/// the fully-unconditional `<Self as SemanticCatalog>::capabilities()` whenever even one model
/// loaded, which declares `Relationships` unconditionally - so the `checked_against` call below
/// fails with `UnfaithfulDeclaration::Unprovided { kind: Relationships }` on base, and passes once
/// `load` pins a declaration that demotes `Relationships` (and `Descriptions`, were it also absent)
/// against what this load actually produced instead.
#[test]
fn models_with_zero_relationships_pin_a_declaration_their_own_content_satisfies() {
    let snapshot = Snapshot::new(
        vec![dataset(
            "fct_order",
            &["order_id", "customer_id", "amount_cents"],
            "Net revenue orders, in minor units.",
        )],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("models with no relationship is not a load refusal");
    assert_eq!(pinned.definitions().models().len(), 1, "the one dataset still loads");
    assert!(
        pinned.definitions().relationships().is_empty(),
        "the snapshot carried no relationship aspect"
    );

    let mut entries = pinned.manifest().entries().iter();
    let (_, record) = entries.next().expect("one contributor pinned itself");
    assert!(entries.next().is_none(), "a single catalog pins a single contribution");

    let produced = MetadataCapabilities::produced(pinned.definitions(), pinned.knowledge());
    record
        .capabilities()
        .checked_against(&produced)
        .expect("the pinned declaration agrees with the relationship-free content it pins");

    // The demotion is per-kind, not all-or-nothing: `Structure` - decided from whether a model
    // loaded at all, not from what was produced for `Relationships` - stays unconditional, so a
    // future load that stops producing `Structure` is still caught rather than silently waved
    // through alongside `Relationships` (the next test pins that down directly).
    assert!(
        !record.capabilities().definitions().is_conditional(DefinitionKind::Structure),
        "Structure is still carried, so it stays unconditional"
    );
    assert!(
        record
            .capabilities()
            .definitions()
            .is_conditional(DefinitionKind::Relationships),
        "Relationships is absent from this load, so it is demoted to may-provide"
    );
    assert!(
        record
            .capabilities()
            .declares(DeclarableKind::Definition(DefinitionKind::Structure)),
        "Structure is still declared"
    );
}

/// A regression that stops producing `Structure` despite a model having loaded is still an
/// `Unprovided` refusal, because `DataHubCatalog::pin_capabilities` decides `Structure`'s
/// unconditional-ness from whether a model loaded, not from the same `produced`/`carried` check
/// used to demote `Descriptions`/`Relationships` - so the two cannot drift out of step with each
/// other.
///
/// This does not exercise `load` itself: `MetadataCapabilities::produced`'s own `Structure` rule
/// is `models.next().is_some()`, so a real `DataHubCatalog::load` can never produce a bundle with
/// a model but no `Structure` to desync from. What this proves instead is that the pinned
/// declaration does not rely on that always being true - it checks `checked_against` a `produced`
/// built from an empty bundle, standing in for the regression no real load can manufacture, and
/// confirms the mismatch still refuses.
#[test]
fn a_structure_regression_is_still_refused_even_though_models_pin_it_unconditionally() {
    let snapshot = Snapshot::new(
        vec![dataset(
            "fct_order",
            &["order_id", "customer_id", "amount_cents"],
            "Net revenue orders, in minor units.",
        )],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("one dataset is not a load refusal");
    let mut entries = pinned.manifest().entries().iter();
    let (_, record) = entries.next().expect("one contributor pinned itself");

    assert!(
        record
            .capabilities()
            .declares(DeclarableKind::Definition(DefinitionKind::Structure))
            && !record.capabilities().definitions().is_conditional(DefinitionKind::Structure),
        "a model loaded, so Structure is pinned unconditional and declared"
    );

    let regressed = Definitions::assemble_bounded(Vec::new(), Vec::new(), Vec::new(), DefinitionsByteBound::default())
        .expect("an empty bundle is a consistent one");
    let regressed_produced = MetadataCapabilities::produced(&regressed, &Knowledge::none());

    let err = record
        .capabilities()
        .checked_against(&regressed_produced)
        .expect_err("Structure pinned unconditional against content that carries none of it is unfaithful");
    assert_eq!(
        err,
        UnfaithfulDeclaration::Unprovided {
            kind: DeclarableKind::Definition(DefinitionKind::Structure)
        }
    );
}
