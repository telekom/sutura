use serde_json::json;

use crate::document::{Contract, Port, ServerError, resolve_server};

#[test]
fn a_port_selects_one_contract_server_and_refuses_a_conflict() {
    let contract: Contract = serde_json::from_value(json!({
        "servers": [
            {"type": "postgres", "host": "db.example.com", "database": "ledger", "schema": "current"},
            {"type": "postgres", "host": "archive.example.com", "database": "ledger", "schema": "archive"}
        ]
    }))
    .expect("contract fixture");
    let port = |host: &str| {
        serde_json::from_value::<Port>(json!({
            "name": "transactions",
            "type": "postgres",
            "server": {"host": host}
        }))
        .expect("port fixture")
    };
    let matching = port("db.example.com");
    let resolved = resolve_server(&matching, &contract)
        .expect("one compatible server")
        .expect("server");
    assert_eq!(resolved.fields().get("schema"), Some(&&json!("current")));
    let conflicting = port("other.example.com");
    assert_eq!(
        resolve_server(&conflicting, &contract).expect_err("conflicting host"),
        ServerError::Conflict
    );
}
