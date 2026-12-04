//! `#2144`: the server-side `query=` this crate's `HttpAspectReader::with_dataset_query` sends must
//! keep an unmapped platform's dataset OUT of the wire response entirely - never fetched, so never
//! skipped and never counted in [`LoadReport`] either. That is a different claim from
//! `SkipReason::OutOfScope`, which fires for an entity the reader DID fetch and the catalog then
//! dropped - this cell's subject is never fetched in the first place.
//!
//! Seeds two platforms directly against the live tier - `PLATFORM` (mapped in `sources`) and
//! `OTHER_PLATFORM` (not) - builds the same `query=` `sutura-cli`'s composition root would build for
//! a deployment naming only `PLATFORM`, and asserts the reader's own [`LoadReport`] names zero skips:
//! not `OutOfScope`, not anything else, because `OTHER_PLATFORM`'s dataset was never on the page to
//! begin with.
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

use super::tests::{agent, endpoint, pat, send};

/// Mapped in this cell's `sources` - the platform `build_dataset_query` allows.
const PLATFORM: &str = "snowflake";

/// NOT mapped - what the server-side filter must keep off the wire. A platform no sibling cell,
/// provisioned service or vendor system in this repository is named after, so a page from another
/// cell's run - or a reader misreading something real - never confuses this one.
const OTHER_PLATFORM: &str = "unmapped_platform_2144";

const SOURCE: &str = "local";
const VERSION: &str = "platform-filter-1";

fn dataset_entity(platform: &str, name: &str) -> serde_json::Value {
    serde_json::json!({
        "urn": format!("urn:li:dataset:(urn:li:dataPlatform:{platform},{name},PROD)"),
        "schemaMetadata": { "value": {
            "schemaName": name,
            "platform": format!("urn:li:dataPlatform:{platform}"),
            "version": 0,
            "hash": format!("{name}-hash"),
            "platformSchema": { "com.linkedin.schema.OtherSchema": { "rawSchema": "" } },
            "fields": [{
                "fieldPath": "id",
                "nativeDataType": "string",
                "type": { "type": { "com.linkedin.schema.StringType": {} } },
            }],
        } },
    })
}

/// The tier is shared with sibling cells that write `semanticModel` relationships of their own -
/// `build_dataset_query` deliberately narrows only the `dataset` entity list (see its own doc
/// comment), so an unrelated sibling's relationship is fetched here too, and would dangle once this
/// reader's dataset page excludes the models it joins. That is a sibling-isolation artifact, not
/// this cell's subject, so both the relationship itself and any skip ABOUT one are dropped before
/// the catalog ever sees them - the same isolation the golden cell's own `Ours` wrapper gives it,
/// narrowed to "none" because this cell writes no relationship of its own to keep. Delegates to
/// `read_with_skips` rather than `read`, so a dangling-endpoint defect on a sibling's relationship
/// is localised to a skip by the inner reader - in non-strict mode, the catalog's own default -
/// instead of refusing the whole read before this wrapper ever gets a snapshot to filter.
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

#[test]
#[ignore = "needs `just dev-up-datahub`; a docker service is only in the discovery file until \
            the next writer rewrites it - run `just datahub-acceptance`"]
fn an_unmapped_platform_is_never_fetched_or_counted() {
    let Some(endpoint) = endpoint() else {
        return;
    };
    let agent = agent(false);
    let datasets = serde_json::json!([dataset_entity(PLATFORM, "orders"), dataset_entity(OTHER_PLATFORM, "orders")]);
    let (status, body) = send(
        &agent,
        &format!("http://{endpoint}/openapi/v3/entity/dataset?async=false&createIfNotExists=false"),
        Some(&datasets),
    );
    assert_eq!(status, 200, "the platform accepts both seeded datasets: {body}");

    let query = build_dataset_query(&[PLATFORM], &[], &[], &[], &[], &[], &[])
        .expect("well under the query length limit")
        .expect("one platform is a filter");
    let reader = NoRelationships(
        HttpAspectReader::new(
            Endpoint::parse(&format!("http://{endpoint}")).expect("the loopback endpoint parses"),
            // Its own structured property - naming a sibling's (`golden_metric_document`,
            // `deployment_metric_document`) would certify THEIR metrics for this reader too, and
            // this cell drops relationships but not metrics, so a sibling's metric on a model this
            // reader never fetched would fail the same way `golden`'s own comment warns about.
            String::from("platform_filter_metric_document_2144"),
            Secret::new(pat()),
            ReadBounds::parse(DEFAULT_TIMEOUT_SECONDS, DEFAULT_MAX_RESPONSE_BYTES).expect("the default bounds are valid"),
            None,
        )
        .with_page_limits(PageLimits::parse(50, DEFAULT_MAX_ENTITIES).expect("a page of 50 is usable"))
        .with_dataset_query(Some(query)),
    );

    // The search index lags a synchronous write, so retry until the mapped platform's dataset
    // shows up - same discipline as the golden cell's `holds_all_written`, never until it merely
    // matches, because a lagged view missing BOTH datasets would also show zero skips and pass for
    // the wrong reason.
    let mut sources = BTreeMap::new();
    drop(sources.insert(
        String::from(PLATFORM),
        SourceName::parse(SOURCE).expect("a source name is a name"),
    ));
    let catalog = DataHubCatalog::new(
        SourceName::parse(SOURCE).expect("a source name is a name"),
        DefinitionVersion::parse(VERSION).expect("a version is a version"),
        sources,
        reader,
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let read = loop {
        let read = catalog.load();
        let mapped_is_in = read.as_ref().is_ok_and(|pinned| {
            pinned
                .definitions()
                .models()
                .keys()
                .any(|name| name.as_str().starts_with(PLATFORM))
        });
        if mapped_is_in || std::time::Instant::now() >= deadline {
            break read;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    };
    read.unwrap_or_else(|error| panic!("the mapped platform's dataset did not load within 30s: {error:?}"));

    let report = catalog.last_report().expect("a load that returned Ok also leaves a report");
    assert!(
        report.skips().is_empty(),
        "`{OTHER_PLATFORM}`'s dataset must never be fetched, so it can never be skipped (not even as \
         `SkipReason::OutOfScope`, which only fires for a dataset the reader DID read) - but the \
         report names {:?}",
        report.skips()
    );
}
