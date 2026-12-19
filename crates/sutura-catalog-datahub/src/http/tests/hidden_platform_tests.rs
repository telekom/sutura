//! A dataset's platform is served in search hits and facet counts, so a platform holding a hidden
//! character makes the dataset urn malformed: the dataset is skipped, not listed.

use std::collections::BTreeSet;

use serde_json::json;

use crate::http::HttpReaderError;
use crate::http::harvest::harvest_dataset;
use crate::http::lineage::{LinkPolicy, read};

fn dataset(platform: &str) -> serde_json::Value {
    json!({
        "urn": format!("urn:li:dataset:(urn:li:dataPlatform:{platform},acme.sales.orders,PROD)"),
        "schemaMetadata": { "value": { "fields": [{ "fieldPath": "order_id" }] } },
    })
}

#[test]
fn a_dataset_whose_platform_holds_a_hidden_character_is_skipped_as_malformed() {
    let mut skips = Vec::new();
    for platform in ["big\u{202E}query", "big\u{E0041}query", "big\u{200B}query"] {
        let harvested = harvest_dataset(&dataset(platform), &mut BTreeSet::new(), false, &mut skips)
            .expect("a graceful harvest skips instead of refusing");
        assert!(harvested.is_none(), "{platform:?} is not listed");
    }
    let plain = harvest_dataset(&dataset("bigquery"), &mut BTreeSet::new(), false, &mut skips)
        .expect("a graceful harvest reads the dataset");
    assert!(plain.is_some(), "a plain platform is kept");
    let codes: Vec<&str> = skips.iter().map(|skip| skip.reason().code()).collect();
    assert_eq!(codes, ["malformed_entity"; 3]);
    assert!(
        skips.iter().all(|skip| skip.platform().is_none()),
        "the skip does not name the platform"
    );
}

#[test]
fn a_strict_harvest_refuses_a_platform_holding_a_hidden_character() {
    let result = harvest_dataset(&dataset("big\u{202E}query"), &mut BTreeSet::new(), true, &mut Vec::new());
    assert!(matches!(result, Err(HttpReaderError::UnexpectedShape { .. })), "{result:?}");
}

#[test]
fn a_sibling_or_upstream_on_a_platform_holding_a_hidden_character_is_skipped() {
    let own = harvest_dataset(&dataset("bigquery"), &mut BTreeSet::new(), true, &mut Vec::new())
        .expect("a strict harvest reads the dataset")
        .expect("a strict harvest never skips");
    let entity = json!({
        "siblings": { "value": { "primary": true, "siblings": [
            "urn:li:dataset:(urn:li:dataPlatform:snow\u{202E}flake,acme.sales.orders,PROD)",
            "urn:li:dataset:(urn:li:dataPlatform:snowflake,acme.sales.orders,PROD)"
        ] } },
        "upstreamLineage": { "value": { "upstreams": [
            { "type": "COPY", "dataset": "urn:li:dataset:(urn:li:dataPlatform:s3\u{200B},raw.orders,PROD)" },
            { "type": "COPY", "dataset": "urn:li:dataset:(urn:li:dataPlatform:s3,raw.orders,PROD)" }
        ] } },
    });
    let mut skips = Vec::new();
    let (lineage, siblings) = read(&entity, &own, LinkPolicy::ALL, false, &mut skips).expect("a graceful read skips");
    assert_eq!(siblings.members().len(), 1);
    assert_eq!(lineage.upstreams().len(), 1);
    assert_eq!(skips.len(), 2);
}
