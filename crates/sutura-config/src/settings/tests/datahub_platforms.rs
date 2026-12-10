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

use crate::catalog::{DataHubPlatform, DomainUrn, InvalidCatalogSettings, PlatformInstanceKey, TagUrn};
use crate::settings::{Environment, Settings, SettingsError, SettingsLoadError, Sources};
use sutura_domain::model::SourceName;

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

fn metadata_scope_overlay(metadata_only: bool, scope: &str) -> String {
    format!(
        "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: catalog\n    kind: datahub\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         endpoint: https://datahub.example\n    token_file: /nowhere/token\n    metric_property: m\n    \
         metadata_only: {metadata_only}\n    platform_scope:\n{scope}\n"
    )
}

#[test]
fn datahub_owner_policy_defaults_full_and_accepts_groups_and_off() {
    let base = overlay("billing");
    for (written, expected) in [("", "Full"), ("owners: groups\n    ", "Groups"), ("owners: off\n    ", "Off")] {
        let text = if written.is_empty() {
            base.clone()
        } else {
            base.replace("    platforms:", &format!("    {written}platforms:"))
        };
        let settings = Settings::load(&Sources::defaults(Environment::Development).with_overlay(text))
            .expect("a declared DataHub owner policy loads");
        let shown = format!("{:?}", settings.catalogs());
        assert!(shown.contains(&format!("owners: {expected}")), "{shown}");
    }
}

#[test]
fn datahub_lineage_and_siblings_default_on_and_each_switches_off() {
    let base = overlay("billing");
    for (written, expected) in [
        ("", "lineage: true, siblings: true"),
        ("lineage: false\n    ", "lineage: false, siblings: true"),
        ("siblings: false\n    ", "lineage: true, siblings: false"),
    ] {
        let text = base.replace("    platforms:", &format!("    {written}platforms:"));
        let settings = Settings::load(&Sources::defaults(Environment::Development).with_overlay(text))
            .expect("a declared lineage and siblings policy loads");
        let shown = format!("{:?}", settings.catalogs());
        assert!(shown.contains(expected), "{expected}: {shown}");
    }
}

#[test]
fn a_lineage_or_siblings_key_on_a_markdown_catalog_is_refused_naming_the_key() {
    for key in ["lineage", "siblings"] {
        let overlay = format!(
            "security:\n  identity: single-user\n  single_user_because: a test\n\
             catalogs:\n  - name: docs\n    kind: markdown\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
             {key}: false\n"
        );
        let error = Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay))
            .expect_err("a datahub-only key on a markdown catalog is refused");
        let SettingsError::Catalog { ref cause } = *error.reason() else {
            panic!("expected a catalog refusal, got {error:?}");
        };
        assert!(format!("{cause:?}").starts_with("ScopeFilterOnOtherKind"), "{key}: {cause:?}");
        assert!(cause.to_string().contains(key), "{key}: {cause}");
    }
}

#[test]
fn metadata_only_platform_scope_parses_without_source_bindings() {
    let sources = Sources::defaults(Environment::Development)
        .with_overlay(metadata_scope_overlay(true, "      postgres: [fixture]\n      bigquery: []"));
    let settings = Settings::load(&sources).expect("metadata-only platform scope needs no sources");
    let shown = format!("{:?}", settings.catalogs());
    assert!(shown.contains("platform_scope"), "{shown}");
    assert!(
        shown.contains("postgres") && shown.contains("fixture") && shown.contains("bigquery"),
        "{shown}"
    );
}

/// A `DataHub` audience is an explicit catalog-wide visibility declaration. This uses only the
/// settings API already present on base, so the regression compiles there and is red because base
/// refuses the audience key as rdbms-only.
#[test]
fn an_explicit_datahub_audience_is_accepted() {
    let overlay = metadata_scope_overlay(true, "      postgres: [fixture]")
        .replace("    metadata_only: true", "    metadata_only: true\n    audience: open");
    let settings = Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay))
        .expect("an explicit DataHub catalog audience is accepted");
    let shown = format!("{:?}", settings.catalogs());
    assert!(shown.contains("audience: Some(Open)"), "{shown}");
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
    assert_eq!(
        catalog.domains().iter().map(DomainUrn::as_str).collect::<Vec<_>>(),
        ["urn:li:domain:finance"]
    );
    assert_eq!(
        catalog.exclude_domains().iter().map(DomainUrn::as_str).collect::<Vec<_>>(),
        ["urn:li:domain:scratch"]
    );
    assert_eq!(
        catalog.tags().iter().map(TagUrn::as_str).collect::<Vec<_>>(),
        ["urn:li:tag:pii"]
    );
    assert_eq!(
        catalog.exclude_tags().iter().map(TagUrn::as_str).collect::<Vec<_>>(),
        ["urn:li:tag:deprecated"]
    );
}

/// A `datahub` catalog, over `billing` and `ledger` sources, with `platform_instances` written as
/// `instances_yaml`.
fn platform_instance_overlay(instances_yaml: &str) -> String {
    format!(
        "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: catalog\n    kind: datahub\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         endpoint: https://datahub.example\n    token_file: /nowhere/token\n    metric_property: m\n    {instances_yaml}\n\
         sources:\n  billing:\n    kind: files\n    data_dir: /srv/data\n    posture: shared-service-user\n  ledger:\n    kind: files\n    data_dir: /srv/ledger\n    posture: shared-service-user\n"
    )
}

#[test]
fn platform_instances_written_empty_or_null_are_refused_rather_than_read_as_the_default() {
    for written in ["platform_instances: {}", "platform_instances:", "platform_instances: null"] {
        let sources = Sources::defaults(Environment::Development).with_overlay(platform_instance_overlay(written));
        let error = Settings::load(&sources).expect_err("an empty platform_instances is refused");
        let SettingsError::Catalog { ref cause } = *error.reason() else {
            panic!("expected a catalog refusal, got {error:?}");
        };
        assert!(
            format!("{cause:?}").starts_with("EmptyPlatformInstances"),
            "{written}: {cause:?}"
        );
    }
}

#[test]
fn a_platform_instance_key_that_is_blank_has_a_dot_or_an_unsafe_character_is_refused() {
    for key in ["\"\"", "\"  \"", "\"us.east\"", "\"two words\""] {
        let overlay = platform_instance_overlay(&format!("platform_instances:\n      bigquery:\n        {key}: billing"));
        let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
        let error = Settings::load(&sources).expect_err("a malformed platform_instances key is refused");
        let SettingsError::Catalog { ref cause } = *error.reason() else {
            panic!("expected a catalog refusal, got {error:?}");
        };
        let shown = format!("{cause:?}");
        assert!(shown.starts_with("InvalidPlatformInstanceKey"), "{key}: {shown}");
        assert!(shown.contains(key.trim_matches('"')), "{key}: {shown}");
    }
}

#[test]
fn a_platform_key_that_is_blank_or_whitespace_is_refused() {
    for key in ["\"\"", "\"  \""] {
        let overlay = platform_instance_overlay(&format!("platform_instances:\n      {key}:\n        us-east: billing"));
        let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
        let error = Settings::load(&sources).expect_err("a malformed platform_instances platform key is refused");
        let SettingsError::Catalog { ref cause } = *error.reason() else {
            panic!("expected a catalog refusal, got {error:?}");
        };
        let shown = format!("{cause:?}");
        assert!(shown.starts_with("InvalidPlatformInstancePlatform"), "{key}: {shown}");
    }
}

#[test]
fn two_platform_instance_keys_equal_once_trimmed_are_refused_naming_both_spellings() {
    let overlay =
        platform_instance_overlay("platform_instances:\n      bigquery:\n        \" prod\": billing\n        prod: ghost");
    let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
    let error = Settings::load(&sources).expect_err("two platform_instances keys equal once trimmed are refused");
    let SettingsError::Catalog { ref cause } = *error.reason() else {
        panic!("expected a catalog refusal, got {error:?}");
    };
    assert!(format!("{cause:?}").starts_with("DuplicatePlatformInstance"), "{cause:?}");
    let shown = cause.to_string();
    assert!(shown.contains("\" prod\"") && shown.contains("\"prod\""), "{shown}");
}

#[test]
fn a_platform_instance_written_with_no_source_is_refused_naming_it() {
    let overlay = platform_instance_overlay("platform_instances:\n      bigquery:\n        us-east:");
    let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
    let error = Settings::load(&sources).expect_err("an instance with no source is refused");
    let SettingsError::Catalog { ref cause } = *error.reason() else {
        panic!("expected a catalog refusal, got {error:?}");
    };
    assert!(format!("{cause:?}").starts_with("PlatformInstanceWithoutSource"), "{cause:?}");
    assert!(cause.to_string().contains("us-east"), "{cause}");
}

#[test]
fn a_platform_instance_mapped_to_an_undeclared_source_is_refused_naming_both() {
    let overlay = platform_instance_overlay("platform_instances:\n      bigquery:\n        us-east: ghost");
    let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
    let error = Settings::load(&sources).expect_err("an instance naming an undeclared source is refused");
    let SettingsError::Catalog { ref cause } = *error.reason() else {
        panic!("expected a catalog refusal, got {error:?}");
    };
    assert!(format!("{cause:?}").starts_with("UnknownPlatformInstanceSource"), "{cause:?}");
    let shown = cause.to_string();
    assert!(shown.contains("us-east") && shown.contains("ghost"), "{shown}");
}

#[test]
fn a_platform_instance_that_parses_cleanly_is_accepted_and_keyed_by_platform_then_instance() {
    let overlay = platform_instance_overlay("platform_instances:\n      bigquery:\n        us-east: billing");
    let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
    let settings = Settings::load(&sources).expect("a well-formed platform_instances now loads - #2146");
    let catalog = settings
        .catalogs()
        .each()
        .find(|catalog| catalog.name().as_str() == "catalog")
        .expect("the catalog is present");
    let platform = DataHubPlatform::parse("bigquery").expect("bigquery is a platform name");
    let instance = PlatformInstanceKey::parse("us-east").expect("us-east is an instance token");
    let source = catalog
        .platform_instances()
        .get(&platform)
        .and_then(|by_instance| by_instance.get(&instance))
        .expect("bigquery.us-east resolves");
    assert_eq!(source.as_str(), "billing");
}

#[test]
fn the_same_instance_token_on_two_platforms_resolves_to_two_different_sources() {
    let overlay = platform_instance_overlay(
        "platform_instances:\n      bigquery:\n        us-east: billing\n      snowflake:\n        us-east: ledger",
    );
    let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
    let settings = Settings::load(&sources).expect("two platforms naming the same instance token both load");
    let catalog = settings
        .catalogs()
        .each()
        .find(|catalog| catalog.name().as_str() == "catalog")
        .expect("the catalog is present");
    let instance = PlatformInstanceKey::parse("us-east").expect("us-east is an instance token");
    let bigquery = DataHubPlatform::parse("bigquery").expect("bigquery is a platform name");
    let snowflake = DataHubPlatform::parse("snowflake").expect("snowflake is a platform name");
    assert_eq!(
        catalog
            .platform_instances()
            .get(&bigquery)
            .and_then(|m| m.get(&instance))
            .map(SourceName::as_str),
        Some("billing")
    );
    assert_eq!(
        catalog
            .platform_instances()
            .get(&snowflake)
            .and_then(|m| m.get(&instance))
            .map(SourceName::as_str),
        Some("ledger")
    );
}

#[test]
fn platform_instances_on_a_markdown_catalog_is_refused_naming_the_catalog_and_key() {
    let overlay = "security:\n  identity: single-user\n  single_user_because: a test\n\
         catalogs:\n  - name: docs\n    kind: markdown\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
         platform_instances:\n      bigquery:\n        us-east: billing\n\
         sources:\n  billing:\n    kind: files\n    data_dir: /srv/data\n    posture: shared-service-user\n";
    let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
    let error = Settings::load(&sources).expect_err("platform_instances on a markdown catalog is refused");
    let SettingsError::Catalog { ref cause } = *error.reason() else {
        panic!("expected a catalog refusal, got {error:?}");
    };
    assert!(format!("{cause:?}").starts_with("PlatformInstancesOnOtherKind"), "{cause:?}");
    let shown = cause.to_string();
    assert!(shown.contains("docs") && shown.contains("platform_instances"), "{shown}");
}

#[test]
fn an_invalid_domain_or_tag_urn_written_on_a_datahub_catalog_itself_is_refused_by_name_and_cause() {
    for (key, yaml, variant) in [
        ("domains", "domains:\n      - \"not-a-urn\"", "InvalidDomainFilter"),
        (
            "exclude_domains",
            "exclude_domains:\n      - \"not-a-urn\"",
            "InvalidDomainFilter",
        ),
        ("tags", "tags:\n      - \"not-a-urn\"", "InvalidTagFilter"),
        ("exclude_tags", "exclude_tags:\n      - \"not-a-urn\"", "InvalidTagFilter"),
    ] {
        let overlay = scope_filter_overlay(yaml);
        let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
        let error = Settings::load(&sources).expect_err("an invalid domain/tag urn is refused");
        let SettingsError::Catalog { ref cause } = *error.reason() else {
            panic!("expected a catalog refusal, got {error:?}");
        };
        assert!(format!("{cause:?}").starts_with(variant), "{key}: {cause:?}");
        let shown = cause.to_string();
        assert!(shown.contains("catalog") && shown.contains(key), "{key}: {shown}");
    }
}

#[test]
fn an_invalid_environment_token_written_on_a_datahub_catalog_itself_is_refused_by_name_and_cause() {
    for (key, yaml) in [
        ("environments", "environments:\n      - \"not-an-env\""),
        ("exclude_environments", "exclude_environments:\n      - \"not-an-env\""),
    ] {
        let overlay = scope_filter_overlay(yaml);
        let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
        let error = Settings::load(&sources).expect_err("an invalid environment token is refused");
        let SettingsError::Catalog { ref cause } = *error.reason() else {
            panic!("expected a catalog refusal, got {error:?}");
        };
        assert!(
            format!("{cause:?}").starts_with("InvalidEnvironmentToken"),
            "{key}: {cause:?}"
        );
        let shown = cause.to_string();
        assert!(shown.contains("catalog") && shown.contains(key), "{key}: {shown}");
    }
}

#[test]
fn each_scope_filter_key_on_a_markdown_catalog_is_refused_naming_the_catalog_and_key() {
    for (key, yaml) in [
        ("environments", "environments:\n      - PROD"),
        ("exclude_environments", "exclude_environments:\n      - DEV"),
        ("urn_prefixes", "urn_prefixes:\n      - urn:li:dataset:(x"),
        ("exclude_urn_prefixes", "exclude_urn_prefixes:\n      - urn:li:dataset:(x"),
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

#[test]
fn domain_and_incident_facets_default_on_and_each_switches_off() {
    for (yaml, domains, incidents) in [
        ("", true, true),
        ("serve_domains: false", false, true),
        ("incidents: false", true, false),
        ("serve_domains: false\n    incidents: false", false, false),
    ] {
        let sources = Sources::defaults(Environment::Development).with_overlay(scope_filter_overlay(yaml));
        let settings = Settings::load(&sources).expect("a datahub catalog with facet switches loads");
        let catalog = settings
            .catalogs()
            .each()
            .find(|c| c.name().as_str() == "catalog")
            .expect("the declared catalog is present");
        assert_eq!(
            (catalog.facets().domains(), catalog.facets().incidents()),
            (domains, incidents),
            "{yaml}"
        );
    }
}

#[test]
fn each_facet_switch_on_a_markdown_catalog_is_refused_naming_the_catalog_and_key() {
    for (key, yaml) in [("serve_domains", "serve_domains: false"), ("incidents", "incidents: false")] {
        let overlay = format!(
            "security:\n  identity: single-user\n  single_user_because: a test\n\
             catalogs:\n  - name: docs\n    kind: markdown\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
             {yaml}\n"
        );
        let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
        let error = Settings::load(&sources).expect_err("a facet switch on a markdown catalog is refused");
        let SettingsError::Catalog { ref cause } = *error.reason() else {
            panic!("expected a catalog refusal, got {error:?}");
        };
        assert!(format!("{cause:?}").starts_with("ScopeFilterOnOtherKind"), "{key}: {cause:?}");
        let shown = cause.to_string();
        assert!(shown.contains("docs") && shown.contains(key), "{key}: {shown}");
    }
}

fn with_catalog_keys(yaml: &str) -> Result<Settings, SettingsLoadError> {
    let text = overlay("billing").replace("    platforms:", &format!("    {yaml}\n    platforms:"));
    Settings::load(&Sources::defaults(Environment::Development).with_overlay(text))
}

#[test]
fn datahub_data_contract_search_can_select_a_separate_property() {
    let settings = with_catalog_keys("data_contract_property: example.dataset_contract").expect("valid DataHub settings");
    let catalog = settings.catalogs().each().next().expect("one catalog");
    assert_eq!(catalog.metric_property(), Some("m"));
    let shown = format!("{catalog:?}");
    assert!(
        shown.contains(r#"data_contract_property: Some(StructuredPropertyName("example.dataset_contract"))"#),
        "{shown}"
    );
    for written in ["data_contract_property: ''", "data_contract_property: 'not qualified'"] {
        let error = with_catalog_keys(written).expect_err("an unusable qualified property is refused");
        assert!(format!("{error:?}").contains("data_contract_property"), "{error:?}");
    }
}

#[test]
fn datahub_structured_properties_default_on_with_the_policy_bounds_and_take_name_lists() {
    let shown = format!("{:?}", with_catalog_keys("owners: full").expect("defaults load").catalogs());
    assert!(
        shown.contains("max_value_bytes: 4096") && shown.contains("max_model_bytes: 16384"),
        "{shown}"
    );
    let shown = format!(
        "{:?}",
        with_catalog_keys("structured_property_deny: [io.contract.gitPath]\n    max_structured_property_bytes: 128")
            .expect("a deny list and a value cap load")
            .catalogs()
    );
    assert!(
        shown.contains("deny: {StructuredPropertyName(\"io.contract.gitPath\")}"),
        "{shown}"
    );
    assert!(shown.contains("max_value_bytes: 128"), "{shown}");
    let shown = format!(
        "{:?}",
        with_catalog_keys("structured_properties: false")
            .expect("a disabled policy loads")
            .catalogs()
    );
    assert!(shown.contains("structured_properties: None"), "{shown}");
}

#[test]
fn datahub_structured_property_keys_are_refused_when_they_would_do_nothing_or_cannot_be_used() {
    for (yaml, key) in [
        (
            "structured_properties: false\n    structured_property_deny: [a.b]",
            "structured_property_deny",
        ),
        (
            "structured_properties: false\n    max_structured_property_bytes: 128",
            "max_structured_property_bytes",
        ),
        ("structured_property_allow: ['']", "structured_property_allow"),
        ("structured_property_deny: [\"a\\nb\"]", "structured_property_deny"),
        ("max_structured_property_bytes: 10", "max_structured_property_bytes"),
        ("max_structured_property_bytes: 9999999999", "max_structured_property_bytes"),
        (
            "max_structured_property_bytes: 4096\n    max_structured_property_model_bytes: 100",
            "max_structured_property_model_bytes",
        ),
    ] {
        let error = with_catalog_keys(yaml).expect_err("an unusable structured property key is refused");
        let shown = cause(&error);
        assert!(
            shown.starts_with("InvalidStructuredProperties") && shown.contains(&format!("key: \"{key}\"")),
            "{yaml}: {shown}"
        );
    }
}

#[test]
fn each_facet_key_on_a_markdown_catalog_is_refused_naming_the_catalog_and_key() {
    for (key, yaml) in [
        ("view_definitions", "view_definitions: false"),
        ("max_view_definition_bytes", "max_view_definition_bytes: 512"),
        ("custom_properties", "custom_properties: false"),
        ("containers", "containers: false"),
        ("structured_properties", "structured_properties: false"),
        ("structured_property_allow", "structured_property_allow: ['a']"),
        ("structured_property_deny", "structured_property_deny: ['a']"),
        ("max_structured_property_bytes", "max_structured_property_bytes: 4096"),
        (
            "max_structured_property_model_bytes",
            "max_structured_property_model_bytes: 4096",
        ),
    ] {
        let overlay = format!(
            "security:\n  identity: single-user\n  single_user_because: a test\n\
             catalogs:\n  - name: docs\n    kind: markdown\n    dir: catalog\n    data_dir: data\n    version: test-1\n    \
             {yaml}\n"
        );
        let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
        let error = Settings::load(&sources).expect_err("a facet key on a markdown catalog is refused");
        let SettingsError::Catalog { ref cause } = *error.reason() else {
            panic!("expected a catalog refusal, got {error:?}");
        };
        assert!(format!("{cause:?}").starts_with("FacetKeyOnOtherKind"), "{key}: {cause:?}");
        let shown = cause.to_string();
        assert!(shown.contains("docs") && shown.contains(key), "{key}: {shown}");
    }
}

fn facets_of(keys: &str) -> Result<sutura_domain::catalog::ViewFacetPolicy, SettingsLoadError> {
    let overlay = overlay("billing").replace("    platforms:", &format!("    {keys}platforms:"));
    let settings = Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay))?;
    Ok(settings.catalogs().each().next().expect("one catalog").view_facets())
}

#[test]
fn datahub_facets_default_on_and_each_key_switches_its_facet_off() {
    use sutura_domain::catalog::{ViewDefinitionCap, ViewFacetPolicy};

    assert_eq!(facets_of("").expect("defaults load"), ViewFacetPolicy::ALL);
    let cap = ViewDefinitionCap::parse(512).expect("cap parses");
    assert_eq!(
        facets_of("view_definitions: false\n    custom_properties: false\n    containers: false\n    ").expect("loads"),
        ViewFacetPolicy::new(None, false, false)
    );
    assert_eq!(
        facets_of("max_view_definition_bytes: 512\n    ").expect("loads"),
        ViewFacetPolicy::new(Some(cap), true, true)
    );
}

#[test]
fn a_view_definition_cap_of_zero_or_past_the_ceiling_is_refused() {
    for written in ["0", "9999999999"] {
        let error = facets_of(&format!("max_view_definition_bytes: {written}\n    ")).expect_err("an unusable cap is refused");
        let shown = format!("{error:?}");
        assert!(shown.contains("InvalidViewDefinitionCap"), "{shown}");
    }
}
