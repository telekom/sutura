use std::collections::BTreeMap;

use super::*;
use crate::PlatformInstances;
use sutura_domain::catalog::Model;
use sutura_domain::catalog::{DataHubPlatform, PlatformInstanceKey};
use sutura_domain::model::ModelTable;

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
        assert_eq!(model.source().as_str(), "files");
        assert_eq!(
            model.name().as_str(),
            crate::model_name(platform, "lake-prod.bucket/quarterly/orders.parquet")
        );
        let ModelTable::ObjectStore { name, key } = model.table() else {
            panic!("an object-store platform carries an object key");
        };
        assert_eq!(name.as_str(), model.name().as_str());
        assert_eq!(key.as_str(), "bucket/quarterly/orders.parquet");
    }
}

#[test]
fn s3_platform_instance_refuses_a_parent_segment_in_the_object_key() {
    let error = catalog("s3", "lake-prod.bucket/../outside.parquet")
        .load()
        .expect_err("parent traversal is refused");
    assert!(matches!(error, DataHubError::ObjectKey { .. }));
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
    let ModelTable::ObjectStore { key, .. } = model.table() else {
        panic!("an object-store platform carries an object key");
    };
    assert_eq!(key.as_str(), "my.bucket/quarterly/orders.parquet");
}
