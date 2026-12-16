use serde_json::{Value, json};
use sutura_domain::model::{IdentifierDialect, JoinType};

use super::convert;
use crate::document::Contract;

/// `customers` is the target; `orders` holds the schema-level foreign key `fk` points at it.
fn contract(customer_id: &Value, extra_customer: Option<Value>, fk: &Value) -> Contract {
    let mut customers = vec![
        json!({"name": "customer_id", "physicalType": "integer"}),
        json!({"name": "email"}),
    ];
    customers[0]
        .as_object_mut()
        .expect("a column")
        .extend(customer_id.as_object().expect("column flags").clone());
    customers.extend(extra_customer);
    serde_json::from_value(json!({
        "schema": [
            {"name": "customers", "properties": customers},
            {
                "name": "orders",
                "properties": [{"name": "order_id"}, {"name": "customer_id", "physicalName": "customer_ref"}],
                "relationships": [fk]
            }
        ]
    }))
    .expect("contract fixture")
}

fn fk(to: &str) -> Value {
    json!({"type": "foreignKey", "from": "orders.customer_id", "to": to})
}

/// What converting a contract left: the joins as JSON, or the comma-joined schemas holding a
/// relationship that was skipped.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Joins(Vec<String>),
    Skipped(String),
}

fn converted(contract: &Contract) -> Outcome {
    let converted = convert(contract, IdentifierDialect::Postgres);
    if !converted.refused.is_empty() {
        return Outcome::Skipped(converted.refused.join(","));
    }
    Outcome::Joins(
        converted
            .joins
            .iter()
            .map(|join| serde_json::to_string(join).expect("a relationship serializes"))
            .collect(),
    )
}

fn joined(contract: &Contract) -> Vec<String> {
    match converted(contract) {
        Outcome::Joins(joins) => joins,
        Outcome::Skipped(schemas) => panic!("skipped a relationship of {schemas}"),
    }
}

#[test]
fn a_unique_or_single_primary_key_target_is_many_to_one() {
    for flags in [json!({"unique": true}), json!({"primaryKey": true})] {
        let joins = joined(&contract(&flags, None, &fk("customers.customer_id")));
        assert_eq!(joins.len(), 1, "{flags}");
        let join: Value = serde_json::from_str(&joins[0]).expect("JSON");
        assert_eq!(join["name"], "orders_customer_id_customers_customer_id_fk", "{flags}");
        assert_eq!(join["join_type"], json!(JoinType::ManyToOne), "{flags}");
    }
    {
        let contract: Contract = serde_json::from_value(json!({
            "schema": [
                {"name": "customers", "properties": [{"name": "customer_id", "unique": true}]},
                {
                    "name": "orders",
                    "properties": [{"name": "customer_id"}],
                    "relationships": [fk("customers.customer_id"), fk("elsewhere.customer_id")]
                }
            ]
        }))
        .expect("contract fixture");
        let converted = convert(&contract, IdentifierDialect::Postgres);
        assert_eq!((converted.joins.len(), converted.refused), (1, vec!["orders"]));
    }
}

#[test]
fn a_target_that_is_not_provably_unique_is_skipped() {
    let composite = json!({"name": "region", "primaryKey": true});
    let cases = [
        ("no uniqueness evidence", json!({}), None),
        ("a unique=false column", json!({"unique": false}), None),
        ("one column of a composite key", json!({"primaryKey": true}), Some(composite)),
    ];
    for (label, flags, extra) in cases {
        let refused = converted(&contract(&flags, extra, &fk("customers.customer_id")));
        assert!(refused == Outcome::Skipped(String::from("orders")), "{label}: {refused:?}");
    }
}

#[test]
fn a_property_level_relationship_is_skipped() {
    let mut document = json!({
        "schema": [
            {"name": "customers", "properties": [{"name": "customer_id", "unique": true}]},
            {"name": "orders", "properties": [{
                "name": "customer_id",
                "relationships": [{"type": "foreignKey", "to": "customers.customer_id"}]
            }]}
        ]
    });
    let refused = converted(&serde_json::from_value(document.take()).expect("contract fixture"));
    assert!(refused == Outcome::Skipped(String::from("orders")), "{refused:?}");
}

#[test]
fn a_target_in_another_schema_or_another_shape_is_skipped() {
    let unique = json!({"unique": true});
    let cases = [
        ("a foreign schema", fk("elsewhere.customer_id")),
        ("a missing target column", fk("customers.absent")),
        ("a target without a column", fk("customers")),
        (
            "an origin on another model",
            json!({"type": "foreignKey", "from": "customers.customer_id", "to": "customers.customer_id"}),
        ),
        (
            "a kind that is not a foreign key",
            json!({"type": "other", "from": "orders.customer_id", "to": "customers.customer_id"}),
        ),
    ];
    for (label, fk) in cases {
        let refused = converted(&contract(&unique, None, &fk));
        assert!(refused == Outcome::Skipped(String::from("orders")), "{label}: {refused:?}");
    }
}

#[test]
fn the_join_keys_are_the_physical_column_names() {
    let joins = joined(&contract(&json!({"unique": true}), None, &fk("customers.customer_id")));
    let join: Value = serde_json::from_str(&joins[0]).expect("JSON");
    let keys = join["keys"].to_string();
    assert!(keys.contains("customer_ref") && keys.contains("customer_id"), "{keys}");
}
