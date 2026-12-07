//! Catalog consistency for object-store models.

use super::{Definitions, Description, InconsistentDefinitions, JoinKey, JoinKeys, Model, Relationship};
use crate::model::{ColumnName, ExecutableModelTable, JoinType, ModelName, ObjectKey, RelationshipName, SourceName, TableName};

fn column(raw: &str) -> ColumnName {
    ColumnName::parse(raw).expect("test column parses")
}

fn model_name(raw: &str) -> ModelName {
    ModelName::parse(raw).expect("test model name parses")
}

fn relationship_name(raw: &str) -> RelationshipName {
    RelationshipName::parse(raw).expect("test relationship name parses")
}

fn model(name: &str, source: &str, columns: &[&str]) -> Model {
    Model::new(
        model_name(name),
        SourceName::parse(source).expect("test source parses"),
        TableName::parse(name).expect("test table parses"),
        columns.iter().map(|raw| column(raw)),
        Description::default(),
    )
}

#[test]
fn a_relationship_cannot_join_a_root_relative_object_key_as_a_database_table() {
    let object_store = Model::new(
        model_name("orders"),
        SourceName::parse("files").expect("source name parses"),
        ExecutableModelTable::object_store(
            TableName::parse("orders").expect("logical table name parses"),
            ObjectKey::parse("nested/orders.csv").expect("object key parses"),
        ),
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
