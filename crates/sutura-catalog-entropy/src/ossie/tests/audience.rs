//! The catalog's audience is on everything it contributes, so a restricted catalog leaks nothing.

use std::collections::BTreeSet;

use sutura_domain::catalog::AudienceGrant;
use sutura_domain::model::AudienceId;

use super::*;

#[test]
fn a_restricted_catalog_audience_reaches_every_model_and_metric() {
    let contract_metric = json!([{
        "property": "sutura_metrics",
        "value": [{
            "name": "contract_revenue",
            "definition": {
                "model": "subscriptions",
                "measure": {"simple": {"aggregate": "sum", "column": "mrr_cents"}},
                "time_column": "month",
                "grains": ["month"]
            }
        }]
    }]);
    let linked = json!({
        "id": "contract-1",
        "kind": "DataContract",
        "apiVersion": "v3.1.0",
        "servers": [{"type": "postgres", "host": "db.example", "database": "ledger", "schema": "public"}],
        "schema": [{
            "name": "subscriptions",
            "properties": [
                {"name": "mrr_cents", "physicalType": "integer"},
                {"name": "month", "physicalType": "date"},
                {"name": "status", "physicalType": "text"}
            ]
        }],
        "customProperties": contract_metric
    });
    let standalone = json!({
        "id": "contract-2",
        "kind": "DataContract",
        "apiVersion": "v3.1.0",
        "schema": [{"name": "archive", "properties": [{"name": "entry_id", "physicalType": "integer"}]}]
    });
    let server = FakeServer::start(vec![
        Scripted::ok(&json!([{"id": "product-1"}])),
        Scripted::ok(&json!({
            "id": "product-1",
            "kind": "DataProduct",
            "apiVersion": "v1.0.0",
            "outputPorts": [{"name": "subscriptions", "contractId": "contract-1"}]
        })),
        Scripted::ok(&linked),
        Scripted::ok(&json!([linked, standalone])),
        Scripted::ok(&json!([model("contract-1", vec![good("semantic_revenue")])])),
    ]);
    let bounds = ReadBounds::parse(5, 0x0001_0000).expect("valid read bounds");
    let reader = Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        fixed(bounds, None),
        TokenSource::fixed(sutura_domain::identity::Secret::new("fixture-token")).expect("a bearer value"),
        bounds,
    )
    .with_semantic_models(true);
    let binding = Binding::new(
        Backend::Postgres,
        String::from("postgres"),
        BTreeMap::from([(String::from("host"), String::from("db.example"))]),
        SourceName::parse("warehouse").expect("valid source name"),
    )
    .expect("binding has a field beyond type");
    let audience = Audience::Restricted(
        AudienceGrant::parse(BTreeSet::from([AudienceId::parse("finance").expect("an audience id")])).expect("one id grants"),
    );
    let catalog = EntropyCatalog::new(
        SourceName::parse("marketplace").expect("valid catalog name"),
        DefinitionVersion::parse("fixture").expect("valid version"),
        reader,
        vec![binding],
        DefinitionsByteBound::default(),
        String::from("sutura_metrics"),
        audience.clone(),
    );
    let bundle = catalog.load().expect("the marketplace loads");
    let definitions = bundle.definitions();
    let bound = definitions.models().values().filter(|model| model.source().is_some()).count();
    let discovered = definitions.models().values().filter(|model| model.source().is_none()).count();
    assert_eq!((bound, discovered), (1, 1));
    assert!(definitions.models().values().all(|model| model.audience() == Some(&audience)));
    let names: Vec<&str> = definitions.metrics().keys().map(MetricName::as_str).collect();
    assert_eq!(names, ["contract_revenue", "semantic_revenue"]);
    assert!(definitions.metrics().values().all(|metric| metric.audience() == &audience));
    drop(server.finish());
}
