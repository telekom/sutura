//! `github.com/telekom/sutura#2153`. The `sources` map [`open_one_datahub_catalog`][super] hands
//! `DataHubCatalog::new` - pulled out so the default-platform guess it makes can be tested offline
//! without a reader, the same reason [`super::query_platform_names`] is its own function.
//!
//! A catalog declaring neither `platforms:` nor `platform_instances:` keeps the one-`bigquery`
//! default (`catalogs.<name>` served by its own name) - there is no other platform name to guess
//! from. A catalog declaring `platform_instances:` WITHOUT `platforms:` must NOT fall back to that
//! default: the default's `bigquery` entry would let a `bigquery` dataset resolve a source through
//! [`DataHubCatalog::resolve_platform`](sutura_catalog_datahub::DataHubCatalog::resolve_platform)
//! even though nothing in the declared config names `bigquery`, reaching column conversion
//! instead of the `unmapped_platform` skip it must get. `platform_instances:` on its own implies
//! its own outer keys as the catalog's whole platform scope.

use std::collections::BTreeMap;

use sutura_config::catalog::{DataHubPlatform, PlatformInstances};
use sutura_domain::model::SourceName;

/// The `platform -> source` map fed to `DataHubCatalog::new` and to
/// [`super::query_platform_names`]. Mirrors `catalogs.<name>.platforms` exactly whenever that key,
/// `platform_instances:`, or both are declared; falls back to the single `bigquery` platform served
/// by `catalog_name` only when BOTH are empty.
pub(super) fn resolved_sources(
    platforms: &BTreeMap<DataHubPlatform, SourceName>,
    platform_instances: &PlatformInstances,
    catalog_name: &SourceName,
) -> BTreeMap<String, SourceName> {
    if platforms.is_empty() && platform_instances.is_empty() {
        return BTreeMap::from([(String::from("bigquery"), catalog_name.clone())]);
    }
    platforms
        .iter()
        .map(|(platform, source)| (String::from(platform.as_str()), source.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::resolved_sources;
    use std::collections::BTreeMap;
    use sutura_config::catalog::{DataHubPlatform, PlatformInstanceKey, PlatformInstances};
    use sutura_domain::model::SourceName;

    fn source(name: &str) -> SourceName {
        SourceName::parse(name).expect("a test name is a name")
    }

    /// Neither key declared: the single-`bigquery` default, served by the catalog's own name -
    /// unchanged behaviour for the common case, `#2153` must not disturb.
    #[test]
    fn with_neither_key_the_default_bigquery_platform_is_served_by_the_catalog_name() {
        let sources = resolved_sources(&BTreeMap::new(), &PlatformInstances::new(), &source("catalog"));
        assert_eq!(sources, BTreeMap::from([(String::from("bigquery"), source("catalog"))]));
    }

    /// `#2153`'s own scenario: `platform_instances:` declared, `platforms:` absent. The map must
    /// stay empty - no spurious `bigquery` entry - so a `bigquery` dataset finds no source and is
    /// skipped `unmapped_platform` rather than silently bound to the catalog's own name.
    #[test]
    fn platform_instances_alone_withholds_the_bigquery_default() {
        let mut platform_instances = PlatformInstances::new();
        platform_instances.insert(
            DataHubPlatform::parse("postgres").expect("a test platform is a platform"),
            BTreeMap::from([(
                PlatformInstanceKey::parse("prod").expect("a test instance is an instance"),
                source("pg"),
            )]),
        );
        let sources = resolved_sources(&BTreeMap::new(), &platform_instances, &source("catalog"));
        assert_eq!(sources, BTreeMap::new());
    }

    /// Combined with [`super::super::query_platform_names`] (`#2148`), the server-side allow-list
    /// for a `platform_instances:`-only catalog names exactly the declared platform - never the
    /// `bigquery` default that would otherwise widen the scope and let an unrelated platform's
    /// datasets reach column conversion (`#2153`).
    #[test]
    fn the_query_allow_list_for_an_instances_only_catalog_names_only_the_declared_platform() {
        let mut platform_instances = PlatformInstances::new();
        platform_instances.insert(
            DataHubPlatform::parse("postgres").expect("a test platform is a platform"),
            BTreeMap::from([(
                PlatformInstanceKey::parse("prod").expect("a test instance is an instance"),
                source("pg"),
            )]),
        );
        let sources = resolved_sources(&BTreeMap::new(), &platform_instances, &source("catalog"));
        let platforms = super::super::query_platform_names(&sources, &platform_instances);
        assert_eq!(platforms, ["postgres"]);
    }

    /// `platforms:` declared alongside `platform_instances:`: both are kept, the default never
    /// applies even partially.
    #[test]
    fn platforms_and_platform_instances_together_keep_both_and_no_default() {
        let platforms = BTreeMap::from([(
            DataHubPlatform::parse("bigquery").expect("a test platform is a platform"),
            source("bq"),
        )]);
        let mut platform_instances = PlatformInstances::new();
        platform_instances.insert(
            DataHubPlatform::parse("postgres").expect("a test platform is a platform"),
            BTreeMap::from([(
                PlatformInstanceKey::parse("prod").expect("a test instance is an instance"),
                source("pg"),
            )]),
        );
        let sources = resolved_sources(&platforms, &platform_instances, &source("catalog"));
        assert_eq!(sources, BTreeMap::from([(String::from("bigquery"), source("bq"))]));
    }
}
