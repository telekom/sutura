use serde_json::{Value, json};
use sutura_domain::model::{IdentifierDialect, JoinType};

use super::convert;
use crate::catalog::CatalogError;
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

fn converted(contract: &Contract) -> Result<Vec<String>, CatalogError> {
    convert(contract, IdentifierDialect::Postgres).map(|joins| {
        joins
            .iter()
            .map(|join| serde_json::to_string(join).expect("a relationship serializes"))
            .collect()
    })
}

#[test]
fn a_unique_or_single_primary_key_target_is_many_to_one() {
    for flags in [json!({"unique": true}), json!({"primaryKey": true})] {
        let joins = converted(&contract(&flags, None, &fk("customers.customer_id"))).expect("a provably unique target");
        assert_eq!(joins.len(), 1, "{flags}");
        let join: Value = serde_json::from_str(&joins[0]).expect("JSON");
        assert_eq!(join["name"], "orders_customer_id_customers_customer_id_fk", "{flags}");
        assert_eq!(join["join_type"], json!(JoinType::ManyToOne), "{flags}");
    }
}

#[test]
fn a_target_that_is_not_provably_unique_refuses() {
    let composite = json!({"name": "region", "primaryKey": true});
    let cases = [
        ("no uniqueness evidence", json!({}), None),
        ("a unique=false column", json!({"unique": false}), None),
        ("one column of a composite key", json!({"primaryKey": true}), Some(composite)),
    ];
    for (label, flags, extra) in cases {
        let refused = converted(&contract(&flags, extra, &fk("customers.customer_id")));
        assert!(matches!(refused, Err(CatalogError::Relationship)), "{label}: {refused:?}");
    }
}

#[test]
fn a_property_level_relationship_refuses() {
    let mut document = json!({
        "schema": [
            {"name": "customers", "properties": [{"name": "customer_id", "unique": true}]},
            {"name": "orders", "properties": [{
                "name": "customer_id",
                "relationships": [{"type": "foreignKey", "to": "customers.customer_id"}]
            }]}
        ]
    });
    let refused = convert(
        &serde_json::from_value(document.take()).expect("contract fixture"),
        IdentifierDialect::Postgres,
    );
    assert!(matches!(refused, Err(CatalogError::Relationship)), "{refused:?}");
}

#[test]
fn a_target_in_another_schema_or_another_shape_refuses() {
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
        assert!(matches!(refused, Err(CatalogError::Relationship)), "{label}: {refused:?}");
    }
}

#[test]
fn the_join_keys_are_the_physical_column_names() {
    let joins = converted(&contract(&json!({"unique": true}), None, &fk("customers.customer_id"))).expect("converts");
    let join: Value = serde_json::from_str(&joins[0]).expect("JSON");
    let keys = join["keys"].to_string();
    assert!(keys.contains("customer_ref") && keys.contains("customer_id"), "{keys}");
}
