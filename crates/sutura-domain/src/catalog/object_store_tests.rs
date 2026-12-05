//! Catalog consistency for object-store models.

use super::tests::{column, model, model_name, relationship_name};
use super::{Definitions, Description, InconsistentDefinitions, JoinKey, JoinKeys, Model, Relationship};
use crate::model::{JoinType, ModelTable, ObjectKey, SourceName, TableName};

#[test]
fn a_relationship_cannot_join_a_root_relative_object_key_as_a_database_table() {
    let object_store = Model::new(
        model_name("orders"),
        SourceName::parse("files").expect("source name parses"),
        ModelTable::ObjectStore {
            name: TableName::parse("orders").expect("logical table name parses"),
            key: ObjectKey::parse("nested/orders.csv").expect("object key parses"),
        },
        [column("customer_id")],
        Description::default(),
    );
    let relationship = Relationship::new(
        relationship_name("orders_customer"),
        model_name("orders"),
        model_name("customers"),
        JoinType::ManyToOne,
        JoinKeys::of(vec![JoinKey::Equal {
            origin: column("customer_id"),
            target: column("id"),
        }])
        .expect("a test relationship declares one key"),
    );
    let error = Definitions::assemble(
        vec![object_store, model("customers", "db", &["id"])],
        vec![relationship],
        vec![],
    )
    .expect_err("an object-store key is not a FROM-clause table");
    assert!(matches!(error, InconsistentDefinitions::RelationshipObjectStoreModel { .. }));
}
