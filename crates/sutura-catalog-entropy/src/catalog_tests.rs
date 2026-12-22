use std::collections::BTreeMap;

use serde_json::{Value, json};
use sutura_domain::catalog::{Audience, DefinitionsByteBound};
use sutura_domain::model::{ModelName, SourceName};
use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};
use sutura_http_client::test_support::{FakeServer, Scripted};
use sutura_http_client::{Endpoint, ReadBounds, fixed};

use crate::catalog::{Backend, Binding, CatalogError, EntropyCatalog};
use crate::http::Reader;

fn catalog(server: &FakeServer, bindings: Vec<Binding>) -> EntropyCatalog {
    let bounds = ReadBounds::parse(5, 0x0001_0000).expect("valid read bounds");
    let reader = Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        fixed(bounds, None),
        sutura_http_client::token::TokenSource::fixed(sutura_domain::identity::Secret::new("fixture-token"))
            .expect("a bearer value"),
        bounds,
    );
    EntropyCatalog::new(
        SourceName::parse("marketplace").expect("valid catalog name"),
        DefinitionVersion::parse("fixture").expect("valid version"),
        reader,
        bindings,
        DefinitionsByteBound::default(),
        String::from("sutura_metrics"),
        Audience::Open,
    )
}

fn marketplace(contract_servers: &[Value], physical_name: Option<&str>, product_linked: bool) -> FakeServer {
    let schema = physical_name.map_or_else(
        || {
            json!({
                "name": "orders",
                "properties": [{"name": "order_id", "physicalType": "integer", "required": true}]
            })
        },
        |physical_name| {
            json!({
                "name": "orders",
                "physicalName": physical_name,
                "properties": [{"name": "order_id", "physicalType": "integer", "required": true}]
            })
        },
    );
    let ports = if product_linked {
        vec![json!({"name": "orders", "contractId": "contract-1"})]
    } else {
        Vec::new()
    };
    let product = json!({
        "id": "product-1",
        "kind": "DataProduct",
        "apiVersion": "v1.0.0",
        "outputPorts": ports
    });
    let contract = json!({
        "id": "contract-1",
        "kind": "DataContract",
        "apiVersion": "v3.1.0",
        "servers": contract_servers,
        "schema": [schema]
    });
    FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "product-1"}])),
        Scripted::ok(&json!([contract])),
        Scripted::ok(&product),
    ])
}

fn discovered(catalog: &EntropyCatalog) {
    let bundle = catalog.load().expect("metadata is discoverable");
    let model = bundle
        .definitions()
        .models()
        .get(&ModelName::parse("orders").expect("valid model name"))
        .expect("the schema is present");
    assert!(model.source().is_none());
    assert!(model.table().as_metadata_only_name().is_some());
    assert_eq!(model.metadata_columns().len(), 1);
}

#[test]
fn a_contract_without_a_server_is_discovered_without_a_source_binding() {
    let server = marketplace(&[], None, true);
    let catalog = catalog(&server, Vec::new());

    discovered(&catalog);

    let status = catalog.load_status();
    assert_eq!(status.total(), 1);
    assert_eq!(status.counts().get("missing_server"), Some(&1));
    assert_eq!(server.finish().len(), 3);
}

#[test]
fn a_contract_with_no_matching_source_is_discovered_and_counted_once() {
    let server = marketplace(
        &[json!({"type": "postgres", "host": "db.example", "database": "ledger", "schema": "public"})],
        None,
        true,
    );
    let catalog = catalog(&server, Vec::new());

    discovered(&catalog);

    let status = catalog.load_status();
    assert_eq!(status.total(), 1);
    assert_eq!(status.counts().get("unbound_server"), Some(&1));
    assert_eq!(server.finish().len(), 3);
}

#[test]
fn an_unusable_physical_table_is_discovered_but_not_bound_to_a_source() {
    let server = marketplace(
        &[json!({"type": "postgres", "host": "db.example", "database": "ledger", "schema": "public"})],
        Some("not a sql table"),
        true,
    );
    let binding = Binding::new(
        Backend::Postgres,
        String::from("postgres"),
        BTreeMap::from([(String::from("host"), String::from("db.example"))]),
        SourceName::parse("warehouse").expect("valid source name"),
    )
    .expect("binding has a field beyond type");
    let catalog = catalog(&server, vec![binding]);

    discovered(&catalog);

    let status = catalog.load_status();
    assert_eq!(status.total(), 1);
    assert_eq!(status.counts().get("unusable_physical_model"), Some(&1));
    assert_eq!(server.finish().len(), 3);
}

#[test]
fn a_standalone_contract_is_discovered_as_metadata_without_using_its_server() {
    let server = marketplace(
        &[json!({"type": "postgres", "host": "db.example", "database": "ledger", "schema": "public"})],
        None,
        false,
    );
    let catalog = catalog(&server, Vec::new());

    discovered(&catalog);

    let status = catalog.load_status();
    assert_eq!(status.total(), 0);
    assert_eq!(server.finish().len(), 3);
}

#[test]
fn a_product_port_without_a_contract_is_counted_and_does_not_hide_other_catalog_models() {
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "product-1"}])),
        Scripted::ok(&json!([{
            "id": "standalone",
            "kind": "DataContract",
            "apiVersion": "v3.1.0",
            "schema": [{"name": "orders", "properties": [{"name": "order_id", "physicalType": "integer"}]}]
        }])),
        Scripted::ok(&json!({
            "id": "product-1",
            "kind": "DataProduct",
            "apiVersion": "v1.0.0",
            "outputPorts": [{"name": "unlinked", "type": "postgres"}]
        })),
    ]);
    let catalog = catalog(&server, Vec::new());

    discovered(&catalog);

    let status = catalog.load_status();
    assert_eq!(status.total(), 1);
    assert_eq!(status.counts().get("missing_contract"), Some(&1));
    assert_eq!(server.finish().len(), 3);
}

mod binding;

#[cfg(test)]
mod concepts;

mod definitions;

mod degrade;

#[cfg(test)]
mod dimension_labels;

#[cfg(test)]
mod folded_metric_group;

#[cfg(test)]
mod folded_metrics;

mod search;
