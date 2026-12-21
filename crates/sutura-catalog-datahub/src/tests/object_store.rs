use std::collections::BTreeMap;

use super::*;
use crate::PlatformInstances;
use sutura_domain::catalog::Model;
use sutura_domain::catalog::{DataHubPlatform, PlatformInstanceKey};

fn catalog(platform_name: &str, table: &str) -> DataHubCatalog<Stub> {
    let source = SourceName::parse("files").expect("source name parses");
    let platform = DataHubPlatform::parse(platform_name).expect("platform parses");
    let instance = PlatformInstanceKey::parse("lake-prod").expect("instance parses");
    let instances: PlatformInstances = BTreeMap::from([(platform, BTreeMap::from([(instance, source)]))]);
    let snapshot = Snapshot::new(
        vec![DatasetAspect::new(
            table.to_owned(),
            platform_name.to_owned(),
            vec![String::from("amount")],
            String::new(),
        )],
        vec![],
        vec![],
    );
    DataHubCatalog::new(name(), version(), BTreeMap::new(), Stub(snapshot))
        .with_platform_instances(&instances)
        .with_strict(true)
}

#[test]
fn object_store_platform_instances_bind_the_remainder_as_root_relative_file_keys() {
    for platform in ["s3", "gcs", "abs", "adls"] {
        let pinned = catalog(platform, "lake-prod.bucket/quarterly/orders.parquet")
            .load()
            .expect("catalog loads");
        let model: &Model = pinned.definitions().models().values().next().expect("one model");
        assert_eq!(model.source().map(sutura_domain::model::SourceName::as_str), Some("files"));
        assert_eq!(
            model.name().as_str(),
            crate::model_name(platform, "lake-prod.bucket/quarterly/orders.parquet")
        );
        assert_eq!(
            serde_json::to_value(model.table()).expect("table binding serializes"),
            serde_json::json!({"name": model.name().as_str(), "key": "bucket/quarterly/orders.parquet"})
        );
    }
}

#[test]
fn s3_platform_instance_refuses_a_parent_segment_in_the_object_key() {
    let error = catalog("s3", "lake-prod.bucket/../outside.parquet")
        .load()
        .expect_err("parent traversal is refused");
    let cause = std::error::Error::source(&error).expect("the invalid key is the source of the refusal");
    assert_eq!(
        cause.to_string(),
        "object key `bucket/../outside.parquet` contains a `..` segment"
    );
}

#[test]
fn a_dotted_bucket_path_uses_the_platform_mapping_without_a_configured_instance() {
    let source = SourceName::parse("files").expect("source name parses");
    let snapshot = Snapshot::new(
        vec![DatasetAspect::new(
            "my.bucket/quarterly/orders.parquet".to_owned(),
            "s3".to_owned(),
            vec![String::from("amount")],
            String::new(),
        )],
        vec![],
        vec![],
    );
    let pinned = DataHubCatalog::new(
        name(),
        version(),
        BTreeMap::from([(String::from("s3"), source)]),
        Stub(snapshot),
    )
    .with_strict(true)
    .load()
    .expect("a dotted bucket is not a platform-instance prefix");
    let model: &Model = pinned.definitions().models().values().next().expect("one model");
    assert_eq!(
        serde_json::to_value(model.table()).expect("table binding serializes"),
        serde_json::json!({"name": model.name().as_str(), "key": "my.bucket/quarterly/orders.parquet"})
    );
}
