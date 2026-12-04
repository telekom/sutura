//! `catalogs[].platforms` through `Settings::load`: a platform mapped to a declared source loads, and
//! one mapped to a source nobody declared is refused at start-up, naming both. The key is refused on
//! any other catalog kind, which would never read it, and written empty, null, with a null source or
//! under a name that is no platform it is refused rather than read as the default.
//!
//! `catalogs[].strict` and the `#2138` part c / `#2144` scope and search filters (`environments`,
//! `exclude_environments`, `urn_prefixes`, `exclude_urn_prefixes`, `domains`, `exclude_domains`,
//! `tags`, `exclude_tags`) live in this file too, not their own module, to stay under
//! `xtask max-lines`' cap on `settings/tests.rs` - all are `datahub`-only and share the same
//! refusal shape (`*OnOtherKind`).
//!
//! The cells read the settings only through what the base tree already exports - the refusal's
//! `Debug` and `Display`, the catalog's `Debug`, `CatalogSettings::strict` - so they build there
//! and fail on its behaviour.

use crate::catalog::InvalidCatalogSettings;
use crate::settings::{Environment, Settings, SettingsError, SettingsLoadError, Sources};

/// A `datahub` catalog mapping the `postgres` platform to `source`, over one declared `files` source
/// named `billing`.
fn overlay(source: &str) -> String {
    format!(
        "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: catalog\n    kind: datahub\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         endpoint: https://datahub.example\n    token_file: /nowhere/token\n    metric_property: m\n    \
         platforms:\n      postgres: {source}\n\
         sources:\n  billing:\n    kind: files\n    data_dir: /srv/data\n    posture: shared-service-user\n"
    )
}

#[test]
fn a_platform_mapped_to_a_declared_source_loads() {
    let sources = Sources::defaults(Environment::Development).with_overlay(overlay("billing"));
    let settings = Settings::load(&sources).expect("a platform naming a declared source loads");
    let shown = format!("{:?}", settings.catalogs());
    assert!(shown.contains("platforms: {DataHubPlatform(\"postgres\"): "), "{shown}");
    assert!(shown.contains("billing"), "{shown}");
}

/// The refusal `Settings::load` gives `overlay`, with `platforms` written as `platforms_yaml` and the
/// sources `billing` and `ledger` declared.
fn refusal(platforms_yaml: &str) -> SettingsLoadError {
    let overlay = format!(
        "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: catalog\n    kind: datahub\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         endpoint: https://datahub.example\n    token_file: /nowhere/token\n    metric_property: m\n    {platforms_yaml}\n\
         sources:\n  billing:\n    kind: files\n    data_dir: /srv/data\n    posture: shared-service-user\n  ledger:\n    kind: files\n    data_dir: /srv/ledger\n    posture: shared-service-user\n"
    );
    Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay))
        .expect_err("a platforms key that declares nothing is refused")
}

/// The catalog refusal inside `error`.
fn catalog_cause(error: &SettingsLoadError) -> &InvalidCatalogSettings {
    let SettingsError::Catalog { cause } = error.reason() else {
        panic!("expected a catalog refusal, got {error:?}");
    };
    cause
}

/// The catalog refusal inside `error`, as its variant and fields print.
fn cause(error: &SettingsLoadError) -> String {
    format!("{:?}", catalog_cause(error))
}

#[test]
fn platforms_written_empty_or_null_are_refused_rather_than_read_as_the_default() {
    for written in ["platforms: {}", "platforms:", "platforms: null"] {
        let error = refusal(written);
        assert!(cause(&error).starts_with("EmptyPlatforms"), "{written}: {error:?}");
    }
    let error = refusal("platforms:\n      postgres:");
    let shown = cause(&error);
    assert!(
        shown.starts_with("PlatformWithoutSource") && shown.contains("postgres"),
        "{shown}"
    );
}

#[test]
fn a_platform_name_that_is_empty_or_holds_whitespace_is_refused_naming_it() {
    for key in ["\"\"", "\"  \"", "\"two words\""] {
        let error = refusal(&format!("platforms:\n      {key}: billing"));
        assert!(cause(&error).starts_with("InvalidPlatform"), "{key}: {error:?}");
        let shown = catalog_cause(&error).to_string();
        assert!(shown.contains(key.trim_matches('"')), "{key}: {shown}");
    }
}

#[test]
fn two_platform_keys_equal_once_trimmed_are_refused_naming_both_spellings() {
    let error = refusal("platforms:\n      postgres: billing\n      \"postgres \": ledger");
    assert!(cause(&error).starts_with("DuplicatePlatform"), "{error:?}");
    let shown = catalog_cause(&error).to_string();
    assert!(shown.contains("\"postgres\"") && shown.contains("\"postgres \""), "{shown}");
}

#[test]
fn a_platform_mapped_to_an_undeclared_source_is_refused_naming_both() {
    let sources = Sources::defaults(Environment::Development).with_overlay(overlay("ghost"));
    let error = Settings::load(&sources).expect_err("a platform naming an undeclared source is refused");
    let SettingsError::Catalog { ref cause } = *error.reason() else {
        panic!("expected a catalog refusal, got {error:?}");
    };
    let shown = cause.to_string();
    assert!(shown.contains("postgres") && shown.contains("ghost"), "{shown}");
}

#[test]
fn platforms_on_a_markdown_catalog_is_refused_naming_the_catalog_and_key() {
    let overlay = "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: docs\n    kind: markdown\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         platforms:\n      postgres: billing\n\
         sources:\n  billing:\n    kind: files\n    data_dir: /srv/data\n    posture: shared-service-user\n";
    let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
    let error = Settings::load(&sources).expect_err("platforms on a markdown catalog is refused");
    let SettingsError::Catalog { ref cause } = *error.reason() else {
        panic!("expected a catalog refusal, got {error:?}");
    };
    assert!(format!("{cause:?}").starts_with("PlatformsOnOtherKind"), "{cause:?}");
    let shown = cause.to_string();
    assert!(shown.contains("docs") && shown.contains("platforms"), "{shown}");
}

/// A `datahub` catalog, with `strict` written as `strict_yaml` (or omitted when empty).
fn strict_overlay(strict_yaml: &str) -> String {
    format!(
        "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: catalog\n    kind: datahub\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         endpoint: https://datahub.example\n    token_file: /nowhere/token\n    metric_property: m\n    {strict_yaml}\n"
    )
}

#[test]
fn strict_absent_defaults_to_false() {
    let sources = Sources::defaults(Environment::Development).with_overlay(strict_overlay(""));
    let settings = Settings::load(&sources).expect("a datahub catalog with no strict key loads");
    let catalog = settings
        .catalogs()
        .each()
        .find(|c| c.name().as_str() == "catalog")
        .expect("the declared catalog is present");
    assert!(!catalog.strict());
}

#[test]
fn strict_true_round_trips() {
    let sources = Sources::defaults(Environment::Development).with_overlay(strict_overlay("strict: true"));
    let settings = Settings::load(&sources).expect("strict: true loads");
    let catalog = settings
        .catalogs()
        .each()
        .find(|c| c.name().as_str() == "catalog")
        .expect("the declared catalog is present");
    assert!(catalog.strict());
}

#[test]
fn strict_on_a_markdown_catalog_is_refused_naming_the_catalog_and_key() {
    let overlay = "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: docs\n    kind: markdown\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         strict: true\n";
    let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
    let error = Settings::load(&sources).expect_err("strict on a markdown catalog is refused");
    let SettingsError::Catalog { ref cause } = *error.reason() else {
        panic!("expected a catalog refusal, got {error:?}");
    };
    assert!(format!("{cause:?}").starts_with("StrictOnOtherKind"), "{cause:?}");
    let shown = cause.to_string();
    assert!(shown.contains("docs") && shown.contains("strict"), "{shown}");
}

/// A `datahub` catalog, with a scope-filter key written as `filter_yaml`.
fn scope_filter_overlay(filter_yaml: &str) -> String {
    format!(
        "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: catalog\n    kind: datahub\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         endpoint: https://datahub.example\n    token_file: /nowhere/token\n    metric_property: m\n    {filter_yaml}\n"
    )
}

#[test]
fn scope_filters_absent_default_to_empty() {
    let sources = Sources::defaults(Environment::Development).with_overlay(scope_filter_overlay(""));
    let settings = Settings::load(&sources).expect("a datahub catalog with no scope filter keys loads");
    let catalog = settings
        .catalogs()
        .each()
        .find(|c| c.name().as_str() == "catalog")
        .expect("the declared catalog is present");
    assert_eq!(catalog.environments(), Vec::<String>::new());
    assert_eq!(catalog.exclude_environments(), Vec::<String>::new());
    assert_eq!(catalog.urn_prefixes(), Vec::<String>::new());
    assert_eq!(catalog.exclude_urn_prefixes(), Vec::<String>::new());
    assert_eq!(catalog.domains(), Vec::<String>::new());
    assert_eq!(catalog.exclude_domains(), Vec::<String>::new());
    assert_eq!(catalog.tags(), Vec::<String>::new());
    assert_eq!(catalog.exclude_tags(), Vec::<String>::new());
}

#[test]
fn scope_filters_round_trip() {
    let sources = Sources::defaults(Environment::Development).with_overlay(scope_filter_overlay(
        "environments:\n      - PROD\n    exclude_environments:\n      - DEV\n    \
         urn_prefixes:\n      - \"urn:li:dataset:(urn:li:dataPlatform:bigquery,\"\n    \
         exclude_urn_prefixes:\n      - \"urn:li:dataset:(urn:li:dataPlatform:bigquery,temp\"\n    \
         domains:\n      - \"urn:li:domain:finance\"\n    exclude_domains:\n      - \"urn:li:domain:scratch\"\n    \
         tags:\n      - \"urn:li:tag:pii\"\n    exclude_tags:\n      - \"urn:li:tag:deprecated\"",
    ));
    let settings = Settings::load(&sources).expect("datahub scope filters load");
    let catalog = settings
        .catalogs()
        .each()
        .find(|c| c.name().as_str() == "catalog")
        .expect("the declared catalog is present");
    assert_eq!(catalog.environments(), ["PROD".to_owned()]);
    assert_eq!(catalog.exclude_environments(), ["DEV".to_owned()]);
    assert_eq!(
        catalog.urn_prefixes(),
        ["urn:li:dataset:(urn:li:dataPlatform:bigquery,".to_owned()]
    );
    assert_eq!(
        catalog.exclude_urn_prefixes(),
        ["urn:li:dataset:(urn:li:dataPlatform:bigquery,temp".to_owned()]
    );
    assert_eq!(catalog.domains(), ["urn:li:domain:finance".to_owned()]);
    assert_eq!(catalog.exclude_domains(), ["urn:li:domain:scratch".to_owned()]);
    assert_eq!(catalog.tags(), ["urn:li:tag:pii".to_owned()]);
    assert_eq!(catalog.exclude_tags(), ["urn:li:tag:deprecated".to_owned()]);
}

#[test]
fn each_scope_filter_key_on_a_markdown_catalog_is_refused_naming_the_catalog_and_key() {
    for (key, yaml) in [
        ("environments", "environments:\n      - PROD"),
        ("exclude_environments", "exclude_environments:\n      - DEV"),
        ("urn_prefixes", "urn_prefixes:\n      - urn:li:dataset:(x"),
        ("exclude_urn_prefixes", "exclude_urn_prefixes:\n      - urn:li:dataset:(x"),
        ("domains", "domains:\n      - urn:li:domain:finance"),
        ("exclude_domains", "exclude_domains:\n      - urn:li:domain:scratch"),
        ("tags", "tags:\n      - urn:li:tag:pii"),
        ("exclude_tags", "exclude_tags:\n      - urn:li:tag:deprecated"),
    ] {
        let overlay = format!(
            "security:\n  identity: single-user\n  single_user_because: a test\n\
             catalogs:\n  - name: docs\n    kind: markdown\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
             {yaml}\n"
        );
        let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
        let error = Settings::load(&sources).expect_err("a scope filter key on a markdown catalog is refused");
        let SettingsError::Catalog { ref cause } = *error.reason() else {
            panic!("expected a catalog refusal, got {error:?}");
        };
        assert!(format!("{cause:?}").starts_with("ScopeFilterOnOtherKind"), "{key}: {cause:?}");
        let shown = cause.to_string();
        assert!(shown.contains("docs") && shown.contains(key), "{key}: {shown}");
    }
}
