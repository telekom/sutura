//! `github.com/telekom/sutura#2151`: a non-strict load that kept models but found zero
//! relationships must not pin a declaration that composition would later call unfaithful.
//!
//! `catalog.load()` succeeding is necessary but not sufficient, the same point
//! `zero_model_load.rs` makes for the zero-model case - it is `PinnedDefinitions::pin`'s own
//! digest check, not `assemble_weighted`'s per-contributor fidelity check
//! (`crates/sutura-app/src/assemble.rs`), that this case exercises directly: the pinned
//! manifest's declared [`MetadataCapabilities`] must agree with [`MetadataCapabilities::produced`]
//! of the bundle it pins, the same comparison `checked_against` makes at composition time.

use sutura_domain::capabilities::{DeclarableKind, DefinitionKind, MetadataCapabilities};

use super::*;

/// A snapshot with models and zero relationships still starts: the declaration pinned demotes
/// only `Relationships`, the one kind this bundle does not carry.
///
/// RED against base: before `github.com/telekom/sutura#2151`'s fix, `DataHubCatalog::load` pinned
/// the fully-unconditional `<Self as SemanticCatalog>::capabilities()` whenever even one model
/// loaded, which declares `Relationships` unconditionally - so the `checked_against` call below
/// fails with `UnfaithfulDeclaration::Unprovided { kind: Relationships }` on base, and passes once
/// `load` pins a per-kind declaration against what this load actually produced instead.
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

    // The demotion is per-kind, not all-or-nothing: `Structure` - carried by the one loaded
    // model - stays unconditional, so a future load that stops producing it is still caught
    // rather than silently waved through alongside `Relationships`.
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
