//! `#2148`: the server-side `query=` must keep a dataset EXCLUDED by `environments`, `domains` or
//! `tags` off the wire entirely - the same claim [`super::platform_filter`] already measures for
//! `platforms`, extended to the other three axes [`build_dataset_query`] pushes server-side.
//! `urn_prefixes`/`exclude_urn_prefixes` stay client-side-only (that function's own doc comment
//! states why) and so are not measured here.
//!
//! Each cell seeds one dataset the filter must keep (`WANTED`) and one it must exclude
//! (`EXCLUDED_*`) directly against the live tier, builds the same `query=` the composition root
//! would build for a deployment naming only the wanted value, and asserts the loaded
//! [`DataHubCatalog`]'s own [`LoadReport`] names zero skips - not `SkipReason::OutOfScope`, not
//! anything else - because the excluded dataset was never fetched to begin with. Without a
//! passing cell here, the matching config key would have to move back to client-side-only, the
//! same stated limit `urn_prefixes` already carries - `docs/integrations/catalogs/datahub.md`
//! says which.
#![cfg(test)]

use std::collections::BTreeMap;

use sutura_catalog_datahub::document::Snapshot;
use sutura_catalog_datahub::http::{
    DEFAULT_MAX_ENTITIES, DEFAULT_MAX_RESPONSE_BYTES, DEFAULT_TIMEOUT_SECONDS, Endpoint, HttpAspectReader, PageLimits,
    ReadBounds, build_dataset_query,
};
use sutura_catalog_datahub::{AspectReader, DataHubCatalog, DataHubError, SkippedEntity, SkippedSnapshot};
use sutura_domain::identity::Secret;
use sutura_domain::model::SourceName;
use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};

use super::tests::{INDEX_LAG_BUDGET, agent, endpoint, pat, send};

/// This file's own platform, mapped in every cell's `sources` - distinct from
/// [`super::platform_filter::PLATFORM`] so a sibling cell's dataset sharing the tier never
/// confuses this one's page.
const PLATFORM: &str = "scope_filter_live_2148";

const SOURCE: &str = "local";

/// A `dataset` entity at the given environment, with the given domains and tags aspects attached.
/// Both aspects are omitted when their list is empty, matching how a real deployment would write
/// a dataset nobody has tagged or domained at all.
fn dataset_entity(name: &str, env: &str, domains: &[&str], tags: &[&str]) -> serde_json::Value {
    let mut entity = serde_json::json!({
        "urn": format!("urn:li:dataset:(urn:li:dataPlatform:{PLATFORM},{name},{env})"),
        "schemaMetadata": { "value": {
            "schemaName": name,
            "platform": format!("urn:li:dataPlatform:{PLATFORM}"),
            "version": 0,
            "hash": format!("{name}-hash"),
            "platformSchema": { "com.linkedin.schema.OtherSchema": { "rawSchema": "" } },
            "fields": [{
                "fieldPath": "id",
                "nativeDataType": "string",
                "type": { "type": { "com.linkedin.schema.StringType": {} } },
            }],
        } },
    });
    if !domains.is_empty() {
        entity["domains"] = serde_json::json!({ "value": { "domains": domains } });
    }
    if !tags.is_empty() {
        entity["globalTags"] = serde_json::json!({
            "value": { "tags": tags.iter().map(|tag| serde_json::json!({ "tag": tag })).collect::<Vec<_>>() },
        });
    }
    entity
}

/// Wraps [`HttpAspectReader`] dropping any relationship, for [`platform_filter::NoRelationships`]'s
/// own reason: this file writes none of its own, so a sibling cell's dangles here instead.
struct NoRelationships(HttpAspectReader);

impl AspectReader for NoRelationships {
    fn read(&self) -> Result<Snapshot, DataHubError> {
        self.read_with_skips(false).map(|(snapshot, _)| snapshot)
    }

    fn read_with_skips(&self, strict: bool) -> SkippedSnapshot {
        let (all, skips) = self.0.read_with_skips(strict)?;
        let snapshot = Snapshot::new(all.datasets().to_vec(), Vec::new(), all.metrics().to_vec());
        let skips = skips
            .into_iter()
            .filter(|skip| !matches!(skip.entity(), SkippedEntity::Relationship { .. }))
            .collect();
        Ok((snapshot, skips))
    }
}

/// Seeds `wanted` and `excluded`, loads a catalog scoped by `query`, and asserts `wanted`'s model
/// loaded and the report names zero skips - the shared body every cell below only supplies the
/// seed pair and the query for.
fn assert_only_wanted_is_fetched(metric_property: &str, wanted: &serde_json::Value, excluded: &serde_json::Value, query: String) {
    let Some(endpoint) = endpoint() else {
        return;
    };
    let agent = agent(false);
    let datasets = serde_json::json!([wanted, excluded]);
    let (status, body) = send(
        &agent,
        &format!("http://{endpoint}/openapi/v3/entity/dataset?async=false&createIfNotExists=false"),
        Some(&datasets),
    );
    assert_eq!(status, 200, "the platform accepts both seeded datasets: {body}");

    let reader = NoRelationships(
        HttpAspectReader::new(
            Endpoint::parse(&format!("http://{endpoint}")).expect("the loopback endpoint parses"),
            String::from(metric_property),
            Secret::new(pat()),
            ReadBounds::parse(DEFAULT_TIMEOUT_SECONDS, DEFAULT_MAX_RESPONSE_BYTES).expect("the default bounds are valid"),
            None,
        )
        .with_page_limits(PageLimits::parse(50, DEFAULT_MAX_ENTITIES).expect("a page of 50 is usable"))
        .with_dataset_query(Some(query)),
    );

    let mut sources = BTreeMap::new();
    drop(sources.insert(
        String::from(PLATFORM),
        SourceName::parse(SOURCE).expect("a source name is a name"),
    ));
    let catalog = DataHubCatalog::new(
        SourceName::parse(SOURCE).expect("a source name is a name"),
        DefinitionVersion::parse(metric_property).expect("a version is a version"),
        sources,
        reader,
    );
    let deadline = std::time::Instant::now() + INDEX_LAG_BUDGET;
    let read = loop {
        let read = catalog.load();
        let wanted_is_in = read.as_ref().is_ok_and(|pinned| {
            pinned
                .definitions()
                .models()
                .keys()
                .any(|name| name.as_str().starts_with(PLATFORM))
        });
        if wanted_is_in || std::time::Instant::now() >= deadline {
            break read;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    };
    read.unwrap_or_else(|error| panic!("the wanted dataset did not load within {INDEX_LAG_BUDGET:?}: {error:?}"));

    let report = catalog.last_report().expect("a load that returned Ok also leaves a report");
    assert!(
        report.skips().is_empty(),
        "the excluded dataset must never be fetched, so it can never be skipped (not even as \
         `SkipReason::OutOfScope`) - but the report names {:?}",
        report.skips()
    );
}

#[test]
#[ignore = "needs `just dev-up-datahub`; a docker service is only in the discovery file until \
            the next writer rewrites it - run `just datahub-acceptance`"]
fn origin_excludes_a_dataset_whose_environment_does_not_match() {
    let wanted = dataset_entity("orders", "PROD", &[], &[]);
    let excluded = dataset_entity("other_env", "DEV", &[], &[]);
    let query = build_dataset_query(&[PLATFORM], &["PROD"], &[], &[], &[], &[], &[])
        .expect("well under the query length limit")
        .expect("a platform and an environment are a filter");
    assert_only_wanted_is_fetched("scope_filter_live_origin_2148", &wanted, &excluded, query);
}

#[test]
#[ignore = "needs `just dev-up-datahub`; a docker service is only in the discovery file until \
            the next writer rewrites it - run `just datahub-acceptance`"]
fn domains_excludes_a_dataset_outside_the_allowed_domain() {
    const DOMAIN: &str = "urn:li:domain:scope_filter_live_2148";
    let wanted = dataset_entity("orders", "PROD", &[DOMAIN], &[]);
    let excluded = dataset_entity("other_domain", "PROD", &["urn:li:domain:not_scope_filter_live_2148"], &[]);
    let query = build_dataset_query(&[PLATFORM], &[], &[], &[DOMAIN], &[], &[], &[])
        .expect("well under the query length limit")
        .expect("a platform and a domain are a filter");
    assert_only_wanted_is_fetched("scope_filter_live_domains_2148", &wanted, &excluded, query);
}

#[test]
#[ignore = "needs `just dev-up-datahub`; a docker service is only in the discovery file until \
            the next writer rewrites it - run `just datahub-acceptance`"]
fn tags_excludes_a_dataset_not_carrying_the_allowed_tag() {
    const TAG: &str = "urn:li:tag:scope_filter_live_2148";
    let wanted = dataset_entity("orders", "PROD", &[], &[TAG]);
    let excluded = dataset_entity("other_tag", "PROD", &[], &["urn:li:tag:not_scope_filter_live_2148"]);
    let query = build_dataset_query(&[PLATFORM], &[], &[], &[], &[], &[TAG], &[])
        .expect("well under the query length limit")
        .expect("a platform and a tag are a filter");
    assert_only_wanted_is_fetched("scope_filter_live_tags_2148", &wanted, &excluded, query);
}

#[test]
#[ignore = "requires the DataHub tier; run `just datahub-acceptance`"]
fn platform_instance_keeps_only_the_indexed_instance_on_the_wire() {
    let Some(endpoint) = endpoint() else {
        return;
    };
    let platform = format!("urn:li:dataPlatform:{PLATFORM}");
    let seeded = |name, instance| {
        let mut entity = dataset_entity(name, "PROD", &[], &[]);
        entity["dataPlatformInstance"] = serde_json::json!({"value": {
            "platform": platform,
            "instance": format!("urn:li:dataPlatformInstance:({platform},{instance})"),
        }});
        entity
    };
    let (wanted, excluded) = ("instance_probe_wanted", "instance_probe_excluded");
    let (status, body) = send(
        &agent(false),
        &format!("http://{endpoint}/openapi/v3/entity/dataset?async=false&createIfNotExists=false"),
        Some(&serde_json::json!([seeded(wanted, "fixture"), seeded(excluded, "other")])),
    );
    assert_eq!(status, 200, "both instance fixtures are accepted: {body}");

    let reader = |query| {
        HttpAspectReader::new(
            Endpoint::parse(&format!("http://{endpoint}")).expect("the loopback endpoint parses"),
            String::from("scope_filter_live_instance_2180"),
            Secret::new(pat()),
            ReadBounds::parse(DEFAULT_TIMEOUT_SECONDS, DEFAULT_MAX_RESPONSE_BYTES).expect("the default bounds are valid"),
            None,
        )
        .with_dataset_query(Some(query))
    };
    let control = reader(format!("platform:{PLATFORM}"));
    let query = format!(
        r"(platform:{PLATFORM} AND platformInstance:urn\:li\:dataPlatformInstance\:\(urn\:li\:dataPlatform\:{PLATFORM},fixture\))"
    );
    let scoped = reader(query);
    let deadline = std::time::Instant::now() + INDEX_LAG_BUDGET;
    loop {
        let (control, _) = control.read_with_skips(false).expect("the platform query answers");
        let (scoped, _) = scoped.read_with_skips(false).expect("the instance query answers");
        if [wanted, excluded]
            .iter()
            .all(|name| control.datasets().iter().any(|dataset| dataset.table() == *name))
            && scoped.datasets().iter().any(|dataset| dataset.table() == wanted)
        {
            assert_eq!(
                scoped.datasets().len(),
                1,
                "the excluded instance must never reach the reader"
            );
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the indexed instance query never selected the wanted fixture"
        );
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}
