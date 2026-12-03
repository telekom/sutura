use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, HttpReaderError, ReadBounds};
use sutura_catalog_datahub::test_support::{DEPLOYMENT_PROPERTY, FakeServer, Scripted, dataset_page, relationship_page};
use sutura_catalog_datahub::{AspectReader as _, DataHubError, Platform, RawUrn};
use sutura_domain::identity::Secret;

/// This file's own copy of `http_reader.rs`'s `tests::GENEROUS_CAP`, kept local so causality's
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

/// This file's own copy of `http_reader.rs`'s `tests::http_cause`, for the same reason.
fn http_cause(error: &DataHubError) -> &HttpReaderError {
    let DataHubError::Read { cause } = error else {
        panic!("a reader failure reaches DataHubCatalog as DataHubError::Read: {error}");
    };
    cause
        .downcast_ref::<HttpReaderError>()
        .unwrap_or_else(|| panic!("the boxed cause is this reader's own error type: {cause}"))
}

/// **A dataset urn missing its environment segment is refused BY NAME, not read as a
/// two-segment urn.** The non-strict mirror of this cell lives in `graceful_skips.rs`'s
/// `a_dataset_urn_missing_its_environment_segment_is_skipped_by_default`.
///
/// RED/GREEN mutation: in `split_dataset_urn`, delete the `if name.is_empty() || parts.next().is_none()`
/// check - a two-segment urn would parse with an empty or absent environment instead of refusing,
/// and this assertion goes red.
#[test]
fn a_dataset_urn_missing_its_environment_segment_is_refused() {
    let mut dataset = dataset_page();
    dataset["entities"][0]["urn"] = serde_json::json!("urn:li:dataset:(urn:li:dataPlatform:bigquery,orders)");
    let server = FakeServer::start(vec![Scripted::ok(&dataset)]);
    let error = reader(&server, 10, GENEROUS_CAP)
        .read()
        .expect_err("a urn missing its environment segment is refused");
    drop(server.finish());
    assert!(
        matches!(
            http_cause(&error),
            HttpReaderError::UnexpectedShape {
                entity: "dataset",
                field: "urn",
                ..
            }
        ),
        "expected UnexpectedShape{{entity: \"dataset\", field: \"urn\"}}, got: {}",
        http_cause(&error)
    );
}

/// **A relationship element with no `name` field is refused BY NAME, not read with an empty
/// one.** The non-strict mirror lives in `graceful_skips.rs`'s
/// `a_relationship_with_no_name_field_is_skipped_by_default`.
///
/// RED/GREEN mutation: in `harvest_relationship`, replace the `None => Err(...)` strict arm with
/// `None => ""` - a nameless relationship would be read with an empty name instead of refusing,
/// and this assertion goes red.
#[test]
fn a_relationship_with_no_name_field_is_refused() {
    let mut relationship = relationship_page();
    drop(
        relationship["entities"][0]["semanticModelInfo"]["value"]["relationships"][0]
            .as_object_mut()
            .expect("a relationship element is an object")
            .remove("name"),
    );
    let server = FakeServer::start(vec![Scripted::ok(&dataset_page()), Scripted::ok(&relationship)]);
    let error = reader(&server, 10, GENEROUS_CAP)
        .read()
        .expect_err("a relationship with no name field is refused");
    drop(server.finish());
    assert!(
        matches!(
            http_cause(&error),
            HttpReaderError::UnexpectedShape {
                entity: "semanticModel",
                field: "semanticModelInfo.value.relationships[].name",
                ..
            }
        ),
        "expected UnexpectedShape{{entity: \"semanticModel\", field: \"semanticModelInfo.value.relationships[].name\"}}, got: {}",
        http_cause(&error)
    );
}

/// **A `semanticModel` entity with no `semanticModelInfo.value` is refused BY NAME, not read as
/// carrying no relationships.** The non-strict mirror lives in `graceful_skips.rs`'s
/// `a_semantic_model_entity_with_no_semantic_model_info_value_is_skipped_by_default`.
///
/// RED/GREEN mutation: in `read_relationships`, replace the `let Some(info) = ... else { .. }`
/// refusal with `.unwrap_or(&serde_json::Value::Null)` - an entity missing the aspect would be
/// read as carrying zero relationships instead of refusing, and this assertion goes red.
#[test]
fn a_semantic_model_entity_with_no_semantic_model_info_value_is_refused() {
    let mut relationship = relationship_page();
    drop(
        relationship["entities"][0]
            .as_object_mut()
            .expect("a semanticModel entity is an object")
            .remove("semanticModelInfo"),
    );
    let server = FakeServer::start(vec![Scripted::ok(&dataset_page()), Scripted::ok(&relationship)]);
    let error = reader(&server, 10, GENEROUS_CAP)
        .read()
        .expect_err("a semanticModel entity with no semanticModelInfo.value is refused");
    drop(server.finish());
    assert!(
        matches!(
            http_cause(&error),
            HttpReaderError::UnexpectedShape {
                entity: "semanticModel",
                field: "semanticModelInfo.value",
                ..
            }
        ),
        "expected UnexpectedShape{{entity: \"semanticModel\", field: \"semanticModelInfo.value\"}}, got: {}",
        http_cause(&error)
    );
}

/// **A dataset field missing its own `fieldPath` is refused BY NAME, naming the dataset's urn
/// and platform** - the field-level mirror of the no-`schemaMetadata`-at-all cell above. A
/// review found neither existing cell pinned which entity a `fieldPath` refusal names.
///
/// RED/GREEN mutation: in `harvest_dataset`'s `fieldPath`-missing strict branch, change
/// `urn: Some(RawUrn::new(urn))` to `urn: None` - this assertion on the exact urn goes red.
#[test]
fn a_dataset_field_with_no_field_path_is_refused_naming_the_dataset() {
    let mut missing_field_path = dataset_page();
    missing_field_path["entities"][0]["schemaMetadata"]["value"]["fields"][0] = serde_json::json!({
        "nativeDataType": "BIGINT",
    });
    let server = FakeServer::start(vec![Scripted::ok(&missing_field_path)]);
    let error = reader(&server, 10, GENEROUS_CAP)
        .read()
        .expect_err("a field missing fieldPath under strict is refused");
    drop(server.finish());
    let HttpReaderError::UnexpectedShape {
        entity,
        field,
        urn,
        platform,
        endpoint,
    } = http_cause(&error)
    else {
        panic!(
            "expected UnexpectedShape{{entity: \"dataset\", field: \"schemaMetadata.value.fields[].fieldPath\"}}, got: {}",
            http_cause(&error)
        );
    };
    assert_eq!(*entity, "dataset");
    assert_eq!(*field, "schemaMetadata.value.fields[].fieldPath");
    assert_eq!(
        urn.as_ref().map(RawUrn::as_str),
        Some("urn:li:dataset:(urn:li:dataPlatform:bigquery,orders,PROD)")
    );
    assert_eq!(platform.as_ref().map(Platform::as_str), Some("bigquery"));
    assert_eq!(endpoint.as_ref().map(RawUrn::as_str), None);
}
