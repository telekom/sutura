//! What each skip cost the catalog, read off the status as JSON text: the effect of every reason
//! code, and the effect each harvest site states for `malformed_entity`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use sutura_domain::model::{DimensionName, ModelName};
use sutura_domain::pinned::{CatalogLoadStatus, OffenderLimit};

use super::super::harvest::{harvest_dataset, harvest_metric, harvest_relationship};
use super::super::lineage::{LinkPolicy, read as read_links};
use crate::{ElementPath, LoadReport, REPORTED_SKIP_REASON_COUNT, Skip, SkipReason, SkippedEntity};

const URN: &str = "urn:li:dataset:(urn:li:dataPlatform:bigquery,orders,PROD)";

/// The retained offenders of `skips` as `(reason code, effect)`, read from the status JSON.
fn effects_of(skips: Vec<Skip>) -> Vec<(String, Value)> {
    let status = serde_json::to_value(CatalogLoadStatus::from(&LoadReport::new(skips, OffenderLimit::DEFAULT)))
        .expect("a status serializes");
    status["offenders"]
        .as_array()
        .expect("offenders is a list")
        .iter()
        .map(|offender| {
            (
                offender["reason"].as_str().expect("a reason").to_owned(),
                offender["effect"].clone(),
            )
        })
        .collect()
}

fn skip(reason: SkipReason) -> Skip {
    Skip::new(String::from(reason.code()), SkippedEntity::NoUrn, None, None, reason)
}

/// The one `malformed_entity` skip each harvester raises for `entity`, in non-strict mode.
fn malformed(entity: &Value) -> Vec<Skip> {
    let mut skips = Vec::new();
    drop(harvest_dataset(entity, &mut BTreeSet::new(), false, &mut skips).expect("a graceful harvest skips"));
    skips
}

/// Every reason code beside the effect it must report. The expected values are written out, not
/// computed, so a change to an arm of `SkipReason::effect` fails here.
#[test]
fn every_reason_code_reports_its_effect() {
    let model = || ModelName::parse("m").expect("a test model name is a model name");
    let table = vec![
        (SkipReason::NoFields, "dataset_left_out"),
        (SkipReason::NoSchema, "dataset_left_out"),
        (
            SkipReason::UnmappedPlatform {
                platform: String::from("p"),
            },
            "dataset_left_out",
        ),
        (SkipReason::InvalidTablePath, "dataset_left_out"),
        (
            SkipReason::UnmappedPlatformInstance {
                instance: String::from("i"),
                platform: String::from("p"),
            },
            "dataset_left_out",
        ),
        (SkipReason::InvalidModelName, "dataset_left_out"),
        (SkipReason::DuplicateModel { model: model() }, "dataset_left_out"),
        (
            SkipReason::InvalidColumn {
                column: String::from("c"),
            },
            "dataset_degraded",
        ),
        (
            SkipReason::InvalidColumnDescription {
                column: ElementPath::new("c"),
            },
            "dataset_degraded",
        ),
        (SkipReason::InvalidDescription, "dataset_degraded"),
        (SkipReason::InvalidPrimaryKey, "dataset_degraded"),
        (SkipReason::OwnerWithheld { count: 1 }, "dataset_degraded"),
        (SkipReason::InvalidRelationship, "other_element_left_out"),
        (SkipReason::InvalidMetric, "other_element_left_out"),
        (SkipReason::InconsistentMetric, "other_element_left_out"),
        (
            SkipReason::DanglingRelationshipEndpoint {
                field: "from",
                urn: String::from("u"),
            },
            "other_element_left_out",
        ),
        (
            SkipReason::RelationshipDroppedModel {
                field: "from",
                model: model(),
            },
            "other_element_left_out",
        ),
        (SkipReason::MetricDroppedModel { model: model() }, "other_element_left_out"),
        (
            SkipReason::RelationshipOutOfScopeModel {
                field: "from",
                model: model(),
            },
            "other_element_left_out",
        ),
        (SkipReason::MetricOutOfScopeModel { model: model() }, "other_element_left_out"),
        (
            SkipReason::InvalidDimension {
                dimension: DimensionName::parse("d").expect("a test dimension is one"),
            },
            "other_element_degraded",
        ),
        (SkipReason::InvalidMetricDescription, "other_element_degraded"),
    ];
    let mut expected: BTreeMap<String, Value> = table
        .iter()
        .map(|(reason, effect)| (String::from(reason.code()), json!(effect)))
        .collect();
    drop(expected.insert(String::from("malformed_entity"), json!("dataset_left_out")));

    let mut skips: Vec<Skip> = table.into_iter().map(|(reason, _)| skip(reason)).collect();
    skips.extend(malformed(&json!({})));
    let reported: BTreeMap<String, Value> = effects_of(skips).into_iter().collect();

    assert_eq!(
        reported.len(),
        REPORTED_SKIP_REASON_COUNT,
        "one offender per counted reason: {reported:?}"
    );
    assert_eq!(reported, expected);
}

/// `malformed_entity` is one code with three effects, so each site states its own.
#[test]
fn a_malformed_entity_states_the_effect_of_the_site_that_raised_it() {
    let effect = |entity: &Value| effects_of(malformed(entity)).pop().expect("one skip").1;

    assert_eq!(effect(&json!({})), "dataset_left_out", "no urn");
    let wrong_shape = json!({ "urn": URN, "schemaMetadata": { "value": { "fields": "x" } } });
    assert_eq!(effect(&wrong_shape), "dataset_left_out", "fields is not a list");
    let no_path = json!({ "urn": URN, "schemaMetadata": { "value": { "fields": [{ "nativeDataType": "INT" }] } } });
    assert_eq!(
        effect(&no_path),
        "dataset_degraded",
        "one field has no path, the dataset is kept"
    );

    let mut skips = Vec::new();
    let relationship = json!({ "from": URN });
    drop(harvest_relationship(&relationship, &BTreeSet::new(), false, &mut skips, None).expect("graceful"));
    assert_eq!(
        effects_of(skips).pop().expect("one skip").1,
        "other_element_left_out",
        "a nameless relationship"
    );

    let mut skips = Vec::new();
    drop(harvest_metric(&json!({ "urn": "urn:li:metric:m" }), "p", None, false, &mut skips).expect("graceful"));
    assert_eq!(
        effects_of(skips).pop().expect("one skip").1,
        "other_element_left_out",
        "a metric with no info"
    );
}

/// A relationship whose endpoint is not a string goes through the shared relationship macro.
#[test]
fn a_relationship_with_an_unreadable_endpoint_is_left_out() {
    let mut skips = Vec::new();
    let relationship = json!({ "name": "r", "from": 5 });
    drop(harvest_relationship(&relationship, &BTreeSet::new(), false, &mut skips, None).expect("graceful"));
    assert_eq!(
        effects_of(skips),
        [(String::from("malformed_entity"), json!("other_element_left_out"))]
    );
}

/// A lineage edge that cannot be read is dropped and the dataset is kept.
#[test]
fn an_unreadable_lineage_edge_degrades_the_dataset() {
    let entity = json!({
        "urn": URN,
        "schemaMetadata": { "value": { "fields": [{ "fieldPath": "order_id" }] } },
        "upstreamLineage": { "value": { "upstreams": [{ "type": "NOT_A_KIND" }] } },
    });
    let dataset = harvest_dataset(&entity, &mut BTreeSet::new(), false, &mut Vec::new())
        .expect("graceful")
        .expect("the dataset is read");
    let mut skips = Vec::new();
    drop(read_links(&entity, &dataset, LinkPolicy::ALL, false, &mut skips).expect("graceful"));
    assert_eq!(
        effects_of(skips),
        [(String::from("malformed_entity"), json!("dataset_degraded"))]
    );
}

/// An absent `schemaMetadata` aspect is `no_schema`, and it leaves the dataset out.
#[test]
fn a_dataset_with_no_schema_is_left_out() {
    let (code, effect) = effects_of(malformed(&json!({ "urn": URN }))).pop().expect("one skip");
    assert_eq!((code.as_str(), effect), ("no_schema", json!("dataset_left_out")));
}
