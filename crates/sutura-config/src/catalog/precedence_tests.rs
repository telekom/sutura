//! `#[test]`s for per-kind catalog precedence (#2127) - new in this diff, not moved from
//! anywhere. Kept in a file of their own, declared by a `mod` line this diff adds, so a base
//! reconstruction that reverts the line never attempts to compile this file either: the whole
//! module disappears rather than failing to build against the production code it exercises.
//! `devco/causality-no-base-exemptions` carries the "not run at base" exemption each test name
//! needs.

use std::path::PathBuf;

use sutura_domain::model::SourceName;
use sutura_domain::pinned::DefinitionVersion;

use super::{CatalogKind, CatalogSettings, Catalogs, InvalidCatalogSettings};

// Own copies rather than `super::tests`'s: widening those to `pub(super)` edits every base test
// that calls them, which the causality gate then reads as modified.
fn version() -> DefinitionVersion {
    DefinitionVersion::parse("test-1").expect("a test version is a version")
}

fn name(raw: &str) -> SourceName {
    SourceName::parse(raw).expect("a test catalog name is a name")
}

fn settings(name_raw: &str) -> CatalogSettings {
    CatalogSettings::parse(
        name(name_raw),
        CatalogKind::Markdown,
        PathBuf::from("/nowhere/catalog"),
        PathBuf::from("/nowhere/data"),
        version(),
    )
    .expect("a directory and a version are a settings")
}

#[test]
fn default_precedence_orders_service_kinds_above_documents_above_markdown() {
    // `github.com/telekom/sutura#2127` - a service-backed kind outranks a document kind, which
    // outranks the local/markdown fallback, with no `precedence:` written anywhere.
    assert!(CatalogKind::Datahub.default_precedence() > CatalogKind::Rdbms.default_precedence());
    assert!(CatalogKind::Openmetadata.default_precedence() > CatalogKind::Rdbms.default_precedence());
    assert!(CatalogKind::Cube.default_precedence() > CatalogKind::Rdbms.default_precedence());
    assert!(CatalogKind::Rdbms.default_precedence() > CatalogKind::Okf.default_precedence());
    assert!(CatalogKind::Rdbms.default_precedence() > CatalogKind::DataContract.default_precedence());
    assert!(CatalogKind::Okf.default_precedence() > CatalogKind::Markdown.default_precedence());
    assert_eq!(
        CatalogKind::Okf.default_precedence(),
        CatalogKind::DataContract.default_precedence()
    );
    assert_eq!(
        CatalogKind::Datahub.default_precedence(),
        CatalogKind::Openmetadata.default_precedence()
    );
}

#[test]
fn with_precedence_none_keeps_the_kinds_default() {
    let entry = settings("model");
    assert_eq!(entry.precedence(), CatalogKind::Markdown.default_precedence());
    let unchanged = entry.with_precedence(None);
    assert_eq!(unchanged.precedence(), CatalogKind::Markdown.default_precedence());
}

#[test]
fn with_precedence_some_overrides_the_kinds_default() {
    let entry = settings("model").with_precedence(Some(7));
    assert_eq!(entry.precedence(), sutura_domain::catalog::CatalogPrecedence::new(7));
}

#[test]
fn a_single_kind_deployment_may_not_override_precedence() {
    // Precedence resolves a collision between catalogs of DIFFERENT kinds - `#2127`. With only
    // one kind declared there is no collision for it to resolve, and a written weight would
    // silently do nothing, so it is refused rather than accepted and ignored.
    let overridden = settings("model").with_precedence(Some(99));
    let error = Catalogs::parse(vec![settings("structure"), overridden])
        .expect_err("a non-default precedence with one kind declared is refused");
    assert_eq!(
        error,
        InvalidCatalogSettings::PrecedenceOnSingleKind {
            name: name("model"),
            kind: "markdown",
        }
    );
}

#[test]
fn a_single_kind_deployment_may_write_the_kinds_own_default_precedence_explicitly() {
    // Writing back the exact default is a no-op, not a mix - still refused for the override
    // written on a different entry, but this one matches the default and is accepted.
    let explicit = settings("model").with_precedence(Some(CatalogKind::Markdown.default_precedence().get()));
    let catalogs =
        Catalogs::parse(vec![settings("structure"), explicit]).expect("the default written back explicitly is a no-op");
    assert_eq!(catalogs.count(), 2);
}

#[test]
fn a_mixed_kind_deployment_may_override_precedence_freely() {
    // Two declared kinds - rdbms needs no directories, so build it through `parse_optional`.
    let rdbms = CatalogSettings::parse_optional(name("live"), CatalogKind::Rdbms, None, None, version())
        .expect("an rdbms entry needs no directories")
        .with_precedence(Some(1));
    let catalogs = Catalogs::parse(vec![settings("structure"), rdbms]).expect("two declared kinds may set any precedence");
    assert_eq!(catalogs.count(), 2);
}
