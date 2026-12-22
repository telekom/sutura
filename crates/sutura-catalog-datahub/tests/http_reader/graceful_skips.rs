use serde_json::{Value, json};

use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, ReadBounds};
use sutura_catalog_datahub::test_support::{
    DEPLOYMENT_PROPERTY, FakeServer, Scripted, dataset_page, metric_page, relationship_page,
};
use sutura_catalog_datahub::{AspectReader as _, Skip, SkipReason};
use sutura_domain::identity::Secret;
use sutura_domain::pinned::SkipEffect;

/// A generous default so a test that is not exercising the cap does not have to think about it -
/// this file's own copy of `http_reader.rs`'s `tests::GENEROUS_CAP`, kept local so causality's
/// base reconstruction reverts no line any other cell in that file relies on.
const GENEROUS_CAP: u64 = 1 << 20;

/// This file's own copy of `http_reader.rs`'s `tests::reader`, for the same reason.
fn reader(server: &FakeServer, timeout_seconds: u64, cap: u64) -> HttpAspectReader {
    HttpAspectReader::new(
        Endpoint::parse(&server.endpoint()).expect("a loopback fake server's own endpoint is a usable one"),
        String::from(DEPLOYMENT_PROPERTY),
        Secret::new(String::from("pat-under-test")),
        ReadBounds::parse(timeout_seconds, cap).expect("a positive timeout and cap are usable bounds"),
        None,
    )
}

/// How many of each entity kind a [`skips_over`] read's [`Snapshot`](sutura_catalog_datahub::document::Snapshot)
/// still carried.
struct Survivors {
    datasets: usize,
    relationships: usize,
    metrics: usize,
}

/// `read_with_skips(false)` over a server answering exactly the three pages, in the same
/// dataset/relationship/metric order `happy_path_answers` serves.
fn skips_over(dataset: &Value, relationship: &Value, metric: &Value) -> (Survivors, Vec<Skip>) {
    let server = FakeServer::start(vec![Scripted::ok(dataset), Scripted::ok(relationship), Scripted::ok(metric)]);
    let (snapshot, skips) = reader(&server, 5, GENEROUS_CAP)
        .read_with_skips(false)
        .expect("non-strict mode skips the broken element rather than refusing the whole read");
    drop(server.finish());
    (
        Survivors {
            datasets: snapshot.datasets().len(),
            relationships: snapshot.relationships().len(),
            metrics: snapshot.metrics().len(),
        },
        skips,
    )
}

/// A third dataset entity, independent of the `orders`/`customers` pair the relationship and
/// metric pages reach, so a whole-dataset skip here never cascades into the other two pages.
fn broken_dataset(fields: &Value) -> Value {
    json!({
        "urn": "urn:li:dataset:(urn:li:dataPlatform:bigquery,broken,PROD)",
        "schemaMetadata": { "value": { "fields": fields } },
    })
}

#[test]
fn a_dataset_with_missing_or_non_array_schema_fields_is_skipped_by_default() {
    for fields in [Value::Null, json!("not-an-array"), json!({})] {
        let mut dataset = dataset_page();
        dataset["entities"]
            .as_array_mut()
            .expect("entities is an array")
            .push(broken_dataset(&fields));
        let (survivors, skips) = skips_over(&dataset, &relationship_page(), &metric_page());
        assert_eq!(skips.len(), 1, "{fields:?}: {skips:?}");
        assert_eq!(
            skips[0].reason(),
            &SkipReason::MalformedEntity {
                entity: "dataset",
                field: "schemaMetadata.value.fields",
                effect: SkipEffect::DatasetLeftOut,
            },
            "{fields:?}"
        );
        assert_eq!(survivors.datasets, 2, "orders and customers both survive: {fields:?}");
        assert_eq!(survivors.relationships, 1);
        assert_eq!(survivors.metrics, 1);
    }
}

#[test]
fn a_field_with_no_fieldpath_is_skipped_and_the_rest_of_the_dataset_kept() {
    let mut dataset = dataset_page();
    let customers = &mut dataset["entities"][1];
    assert_eq!(
        customers["urn"],
        "urn:li:dataset:(urn:li:dataPlatform:bigquery,customers,PROD)"
    );
    let fields = customers["schemaMetadata"]["value"]["fields"]
        .as_array_mut()
        .expect("customers carries a fields array");
    assert_eq!(fields.len(), 2);
    drop(fields[0].as_object_mut().expect("a field is an object").remove("fieldPath"));
    let (survivors, skips) = skips_over(&dataset, &relationship_page(), &metric_page());
    assert_eq!(skips.len(), 1, "{skips:?}");
    assert_eq!(
        skips[0].reason(),
        &SkipReason::MalformedEntity {
            entity: "dataset",
            field: "fieldPath",
            effect: SkipEffect::DatasetDegraded,
        }
    );
    // The dataset itself is kept - only the one malformed field is dropped, the same way a
    // dataset with no column-level annotation keeps its other columns.
    assert_eq!(survivors.datasets, 2);
    assert_eq!(survivors.relationships, 1);
    assert_eq!(survivors.metrics, 1);
}

#[test]
fn a_relationship_endpoint_naming_a_dataset_this_read_did_not_return_is_skipped_by_default() {
    let mut dataset = dataset_page();
    // Drop `customers` so the relationship's `to` endpoint names a urn this read never saw.
    dataset["entities"].as_array_mut().expect("entities is an array").remove(1);
    let (survivors, skips) = skips_over(&dataset, &relationship_page(), &metric_page());
    assert_eq!(skips.len(), 1, "{skips:?}");
    let SkipReason::DanglingRelationshipEndpoint { field, urn } = skips[0].reason() else {
        panic!("expected a dangling endpoint, got {:?}", skips[0].reason());
    };
    assert_eq!(field, &"to");
    assert!(urn.contains("customers"), "{urn}");
    assert_eq!(survivors.datasets, 1, "only orders was read");
    assert_eq!(
        survivors.relationships, 0,
        "the whole relationship is dropped, not just one endpoint"
    );
    assert_eq!(survivors.metrics, 1);
}

#[test]
fn a_relationship_side_naming_more_than_one_column_is_skipped_by_default() {
    let mut relationship = relationship_page();
    relationship["entities"][0]["semanticModelInfo"]["value"]["relationships"][0]["fromColumns"] =
        json!(["customer_id", "a_second_column"]);
    let (survivors, skips) = skips_over(&dataset_page(), &relationship, &metric_page());
    assert_eq!(skips.len(), 1, "{skips:?}");
    assert_eq!(
        skips[0].reason(),
        &SkipReason::MalformedEntity {
            entity: "semanticModel",
            field: "fromColumns",
            effect: SkipEffect::OtherElementLeftOut,
        }
    );
    assert_eq!(survivors.datasets, 2);
    assert_eq!(survivors.relationships, 0);
    assert_eq!(survivors.metrics, 1);
}

#[test]
fn an_unmapped_cardinality_is_skipped_by_default() {
    let mut relationship = relationship_page();
    relationship["entities"][0]["semanticModelInfo"]["value"]["relationships"][0]["cardinality"] = json!("BOGUS");
    let (survivors, skips) = skips_over(&dataset_page(), &relationship, &metric_page());
    assert_eq!(skips.len(), 1, "{skips:?}");
    assert_eq!(
        skips[0].reason(),
        &SkipReason::MalformedEntity {
            entity: "semanticModel",
            field: "cardinality",
            effect: SkipEffect::OtherElementLeftOut,
        }
    );
    assert_eq!(survivors.datasets, 2);
    assert_eq!(survivors.relationships, 0);
    assert_eq!(survivors.metrics, 1);
}

/// A mutation applied to one happy-path metric page.
type MetricMutation = fn(&mut Value);

#[test]
fn a_metric_with_no_metric_info_or_no_dialects_is_skipped_by_default() {
    let mutations: [MetricMutation; 2] = [
        |metric: &mut Value| {
            metric["entities"][0]
                .as_object_mut()
                .expect("a metric entity is an object")
                .remove("metricInfo");
        },
        |metric: &mut Value| {
            metric["entities"][0]["metricInfo"]["value"]["expression"]["dialects"] = json!([]);
        },
    ];
    for mutate in mutations {
        let mut metric = metric_page();
        mutate(&mut metric);
        let (survivors, skips) = skips_over(&dataset_page(), &relationship_page(), &metric);
        assert_eq!(skips.len(), 1, "{skips:?}");
        assert!(
            matches!(skips[0].reason(), SkipReason::MalformedEntity { entity: "metric", .. }),
            "{:?}",
            skips[0].reason()
        );
        assert_eq!(survivors.datasets, 2);
        assert_eq!(survivors.relationships, 1);
        assert_eq!(survivors.metrics, 0);
    }
}

#[test]
fn a_dataset_urn_missing_its_environment_segment_is_skipped_by_default() {
    let mut dataset = dataset_page();
    // Two segments only - platform and name, no environment - so `split_dataset_urn` refuses it
    // the same way `DatasetUrn::parse` would.
    dataset["entities"][0]["urn"] = json!("urn:li:dataset:(urn:li:dataPlatform:bigquery,orders)");
    let (survivors, skips) = skips_over(&dataset, &relationship_page(), &metric_page());
    // Two skips: the malformed urn itself, and the relationship that names the now-dropped
    // `orders` urn, which dangles and is dropped too - the same cascade
    // `a_relationship_endpoint_naming_a_dataset_this_read_did_not_return_is_skipped_by_default`
    // exercises directly.
    assert_eq!(skips.len(), 2, "{skips:?}");
    assert!(
        skips.iter().any(|skip| skip.reason()
            == &SkipReason::MalformedEntity {
                entity: "dataset",
                field: "urn",
                effect: SkipEffect::DatasetLeftOut,
            }),
        "{skips:?}"
    );
    assert!(
        skips
            .iter()
            .any(|skip| matches!(skip.reason(), SkipReason::DanglingRelationshipEndpoint { .. })),
        "{skips:?}"
    );
    assert_eq!(survivors.datasets, 1, "only customers survives");
    assert_eq!(
        survivors.relationships, 0,
        "the relationship names the dropped orders urn, so it dangles and is dropped too"
    );
    assert_eq!(survivors.metrics, 1);
}

#[test]
fn a_relationship_with_no_name_field_is_skipped_by_default() {
    let mut relationship = relationship_page();
    drop(
        relationship["entities"][0]["semanticModelInfo"]["value"]["relationships"][0]
            .as_object_mut()
            .expect("a relationship element is an object")
            .remove("name"),
    );
    let (survivors, skips) = skips_over(&dataset_page(), &relationship, &metric_page());
    assert_eq!(skips.len(), 1, "{skips:?}");
    assert_eq!(
        skips[0].reason(),
        &SkipReason::MalformedEntity {
            entity: "semanticModel",
            field: "semanticModelInfo.value.relationships[].name",
            effect: SkipEffect::OtherElementLeftOut,
        }
    );
    assert_eq!(survivors.datasets, 2);
    assert_eq!(survivors.relationships, 0);
    assert_eq!(survivors.metrics, 1);
}

#[test]
fn a_semantic_model_entity_with_no_semantic_model_info_value_is_skipped_by_default() {
    let mut relationship = relationship_page();
    drop(
        relationship["entities"][0]
            .as_object_mut()
            .expect("a semanticModel entity is an object")
            .remove("semanticModelInfo"),
    );
    let (survivors, skips) = skips_over(&dataset_page(), &relationship, &metric_page());
    assert_eq!(skips.len(), 1, "{skips:?}");
    assert_eq!(
        skips[0].reason(),
        &SkipReason::MalformedEntity {
            entity: "semanticModel",
            field: "semanticModelInfo.value",
            effect: SkipEffect::OtherElementLeftOut,
        }
    );
    assert_eq!(survivors.datasets, 2);
    assert_eq!(survivors.relationships, 0);
    assert_eq!(survivors.metrics, 1);
}
