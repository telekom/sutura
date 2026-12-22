use super::load_each;
use sutura_catalog_local::LocalCatalog;
use sutura_domain::model::SourceName;
use sutura_domain::pinned::DefinitionVersion;

/// A scratch directory of this test's own, cleared on the way in - same shape
/// `sutura_catalog_local::tests::scratch` uses, since `tempfile` is not a dependency here either.
fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("sutura-cli-catalog-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).expect("a scratch directory is creatable");
    dir
}

/// `LocalCatalog::capabilities` declares `MetadataCapabilities::everything()` regardless of a
/// given directory's content, so a directory holding one model and no relationships composes
/// to a `CompositionError::Unfaithful` naming `DefinitionKind::Relationships` - the kind
/// `UnfaithfulDeclaration::Unprovided` already carries as a field. Before this fix,
/// `cause.to_string()` rendered only `CompositionError::Unfaithful`'s own message, which does not
/// interpolate that field, and the kind was reachable only by walking the `#[source]` chain.
#[test]
fn a_composition_refusal_names_the_kind_it_already_carries() {
    let root = scratch("unfaithful");
    std::fs::write(
        root.join("model.md"),
        "---\nkind: model\nname: orders\nsource: local\ntable: fct_order\ncolumns: [amount_cents]\n---\n\
             Orders, one row per order.\n",
    )
    .expect("a document is writable");
    let catalog = LocalCatalog::new(
        SourceName::parse("test").expect("a test name is a name"),
        root.clone(),
        DefinitionVersion::parse("test-1").expect("a test version is a version"),
    );
    let message = load_each(&[catalog]).expect_err("one model with no relationships is not everything");
    drop(std::fs::remove_dir_all(&root));
    assert!(
        message.contains("relationships"),
        "the flattened message should name the undersupplied kind: {message}"
    );
}

/// A tree's own `kind: declaration` document is held to its content at composition, so a
/// hand-written one cannot over-claim (`github.com/telekom/sutura#1278`).
#[test]
fn a_declaration_document_that_over_claims_does_not_compose() {
    let root = scratch("over-claims");
    std::fs::write(
        root.join("model.md"),
        "---\nkind: model\nname: orders\nsource: local\ntable: fct_order\ncolumns: [amount_cents]\n---\n\
             Orders, one row per order.\n",
    )
    .expect("a document is writable");
    std::fs::write(
        root.join("declaration.md"),
        "---\nkind: declaration\ndefinitions: [structure, descriptions, relationships]\nknowledge: []\n---\n",
    )
    .expect("a document is writable");
    let catalog = LocalCatalog::new(
        SourceName::parse("test").expect("a test name is a name"),
        root.clone(),
        DefinitionVersion::parse("test-1").expect("a test version is a version"),
    );
    let message = load_each(&[catalog]).expect_err("a tree declaring relationships it lacks does not compose");
    drop(std::fs::remove_dir_all(&root));
    assert!(
        message.contains("declares relationships, and the bundle carries none"),
        "the refusal should name the over-claimed kind: {message}"
    );
}

/// A platform reached only through `platform_instances:` (no bare `platforms:` entry for it)
/// must still land in the server-side `query=` allow-list - `#2148`. Before this fix,
/// `open_one_datahub_catalog` built that list from `sources` (the `platforms:` map) alone, so
/// such a platform's datasets were fetched with no server-side platform narrowing at all.
#[cfg(feature = "datahub")]
#[test]
fn the_platform_query_allow_list_includes_platform_instances_platforms() {
    use sutura_config::catalog::{DataHubPlatform, PlatformInstanceKey, PlatformInstances};

    let sources = std::collections::BTreeMap::from([(
        String::from("bigquery"),
        SourceName::parse("bq").expect("a test name is a name"),
    )]);
    let mut platform_instances = PlatformInstances::new();
    platform_instances.insert(
        DataHubPlatform::parse("snowflake").expect("a test platform is a platform"),
        std::collections::BTreeMap::from([(
            PlatformInstanceKey::parse("prod").expect("a test instance is an instance"),
            SourceName::parse("sf").expect("a test name is a name"),
        )]),
    );

    let platforms = super::query_platform_names(&sources, &platform_instances);

    assert_eq!(platforms, ["bigquery", "snowflake"]);
}

/// The whole wiring from a parsed `catalogs:` entry to the exact server-side `query=` -
/// `#2148`'s offline cell for `catalog_dataset_query`, run through a real `Settings::load`
/// (same overlay shape `sutura_config::settings::tests::datahub_platforms::scope_filter_overlay`
/// uses) rather than a hand-built `CatalogSettings`, so this proves the YAML keys an operator
/// writes reach `build_dataset_query` as the values it was already unit-tested against.
#[cfg(feature = "datahub")]
#[test]
fn the_dataset_query_assembled_from_settings_names_every_written_scope_filter() {
    let overlay = "security:\n  identity: single-user\n  single_user_because: a test\n\
             sources:\n  catalog:\n    posture: shared-service-user\n    kind: bigquery\n    \
             max_bytes_billed: 1073741824\n    billing:\n      service_account_project: \"acme-analytics\"\n\
             catalogs:\n  - name: catalog\n    kind: datahub\n    dir: catalog\n    data_dir: data\n    \
             version: test-1\n    endpoint: https://datahub.example\n    token_file: /nowhere/token\n    \
             metric_property: m\n    platforms:\n      bigquery: catalog\n    \
             environments: [\"PROD\"]\n    exclude_environments: [\"DEV\"]\n    \
             domains: [\"urn:li:domain:finance\"]\n    tags: [\"urn:li:tag:pii\"]\n";
    let settings = sutura_config::Settings::load(
        &sutura_config::Sources::defaults(sutura_config::Environment::Development).with_overlay(overlay),
    )
    .expect("a datahub catalog with every scope filter key loads");
    let catalog = settings
        .catalogs()
        .each()
        .find(|c| c.name().as_str() == "catalog")
        .expect("the declared catalog is present");
    let query = super::catalog_dataset_query(catalog, &["bigquery"]).expect("well under the query length limit");
    assert_eq!(
        query,
        Some(String::from(
            "platform:bigquery AND origin:PROD AND NOT origin:DEV AND domains:urn\\:li\\:domain\\:finance \
                 AND tags:urn\\:li\\:tag\\:pii"
        ))
    );
}

#[cfg(test)]
#[cfg(feature = "datahub")]
#[path = "datahub_scope_tests.rs"]
mod datahub_scope_tests;

#[cfg(test)]
#[cfg(feature = "datahub")]
#[path = "datahub_answer_label_tests.rs"]
mod datahub_answer_label_tests;

#[cfg(test)]
#[cfg(feature = "datahub")]
#[path = "datahub_offender_limit_tests.rs"]
mod datahub_offender_limit_tests;
