//! `github.com/telekom/sutura#2142`: a non-strict load that kept zero models must not pin a
//! declaration that composition would later call unfaithful.
//!
//! `catalog.load()` succeeding is necessary but not sufficient - it is `PinnedDefinitions::pin`'s
//! own digest check, not `assemble_weighted`'s per-contributor fidelity check
//! (`crates/sutura-app/src/assemble.rs`), that these cases exercise directly: the pinned
//! manifest's declared [`MetadataCapabilities`] must agree with [`MetadataCapabilities::produced`]
//! of the (empty) bundle it pins, the same comparison `checked_against` makes at composition time.

use sutura_domain::capabilities::MetadataCapabilities;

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
