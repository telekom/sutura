//! A bad item is skipped, counted and given no query route; the rest of the marketplace loads. What
//! refuses a load stays refused.

use sutura_domain::model::MetricName;
use sutura_domain::pinned::{CatalogLoadStatus, PinnedDefinitions};

use super::*;
use crate::http::ReadError;

#[cfg(test)]
mod folded_claim;

fn binding(field: &str, value: &str, source: &str) -> Binding {
    Binding::new(
        Backend::Postgres,
        String::from("postgres"),
        BTreeMap::from([(String::from(field), String::from(value))]),
        SourceName::parse(source).expect("valid source name"),
    )
    .expect("binding has a field beyond type")
}

/// `db.example` binds one source; `both.example` and database `shared` each bind another, so a server
/// naming both matches two.
fn bindings() -> Vec<Binding> {
    vec![
        binding("host", "db.example", "warehouse"),
        binding("host", "both.example", "first"),
        binding("database", "shared", "second"),
    ]
}

fn good_server() -> Value {
    json!({"type": "postgres", "host": "db.example", "database": "ledger", "schema": "public"})
}

fn columns() -> Value {
    json!([{"name": "amount", "physicalType": "integer"}, {"name": "day", "physicalType": "date"}])
}

fn contract_with(id: &str, models: &[&str], servers: &[Value]) -> Value {
    let schema: Vec<Value> = models
        .iter()
        .map(|name| json!({"name": name, "properties": columns()}))
        .collect();
    json!({"id": id, "kind": "DataContract", "apiVersion": "v3.1.0", "servers": servers, "schema": schema})
}

fn contract(id: &str, models: &[&str]) -> Value {
    contract_with(id, models, &[good_server()])
}

fn revenue(model: &str) -> Value {
    json!({"name": "revenue", "definition": {
        "model": model,
        "measure": {"simple": {"aggregate": "sum", "column": "amount"}},
        "time_column": "day",
        "grains": ["month"]
    }})
}

fn with_metrics(mut contract: Value, metrics: &[Value]) -> Value {
    contract["customProperties"] = json!([{"property": "sutura_metrics", "value": metrics}]);
    contract
}

/// A product with one port per `(port name, contract id, server override)`.
/// A port by name, contract id and server override.
type PortSpec<'a> = (&'a str, &'a str, Option<Value>);

fn product(id: &str, ports: &[PortSpec<'_>]) -> Value {
    let ports: Vec<Value> = ports
        .iter()
        .map(|(name, contract, server)| {
            let mut port = json!({"name": name, "contractId": contract});
            if let Some(server) = server {
                port["type"] = json!("postgres");
                port["server"] = server.clone();
            }
            port
        })
        .collect();
    json!({"id": id, "kind": "DataProduct", "apiVersion": "v1.0.0", "outputPorts": ports})
}

fn catalog_over(server: &FakeServer, semantic: bool, bytes: u64) -> EntropyCatalog {
    let bounds = ReadBounds::parse(5, bytes).expect("valid read bounds");
    let reader = Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        fixed(bounds, None),
        sutura_http_client::token::TokenSource::fixed(sutura_domain::identity::Secret::new("fixture-token"))
            .expect("a bearer value"),
        bounds,
    )
    .with_semantic_models(semantic);
    EntropyCatalog::new(
        SourceName::parse("marketplace").expect("valid catalog name"),
        DefinitionVersion::parse("fixture").expect("valid version"),
        reader,
        bindings(),
        DefinitionsByteBound::default(),
        String::from("sutura_metrics"),
        Audience::Open,
    )
}

type Loaded = (Result<PinnedDefinitions, CatalogError>, CatalogLoadStatus);

fn run(answers: Vec<Scripted>, semantic: bool, bytes: u64) -> Loaded {
    let server = FakeServer::start(answers);
    let catalog = catalog_over(&server, semantic, bytes);
    let outcome = catalog.load();
    let status = catalog.load_status();
    drop(server.finish());
    (outcome, status)
}

fn load(products: &[Value], contracts: &[Value], semantic: Option<Value>) -> Loaded {
    let mut answers = vec![Scripted::ok(&json!(products)), Scripted::ok(&json!(contracts))];
    let listed = semantic.is_some();
    answers.extend(semantic.map(|documents| Scripted::ok(&documents)));
    run(answers, listed, 0x0010_0000)
}

fn names(bundle: &PinnedDefinitions) -> Vec<&str> {
    bundle.definitions().models().keys().map(ModelName::as_str).collect()
}

/// Every model the bundle serves a query on, by name.
fn routed(bundle: &PinnedDefinitions) -> Vec<&str> {
    bundle
        .definitions()
        .models()
        .iter()
        .filter(|(_, model)| model.source().is_some())
        .map(|(name, _)| name.as_str())
        .collect()
}

type Offender = (&'static str, String, Option<String>);

fn offenders(status: &CatalogLoadStatus) -> Vec<Offender> {
    status
        .offenders()
        .iter()
        .map(|skip| (skip.reason(), skip.urn().to_owned(), skip.element().map(str::to_owned)))
        .collect()
}

fn ossie_dataset(contract: &str, schema: &str) -> Value {
    let field = |name: &str| {
        json!({"name": name, "datatype": "String",
               "expression": {"dialects": [{"dialect": "OSSIE_SQL_2026", "expression": name}]}})
    };
    json!({
        "name": schema,
        "source": "x",
        "custom_extensions": [{"vendor_name": "ENTROPY_DATA", "data":
            json!({"data_product": "p-good", "data_contract": contract, "schema": schema}).to_string()}],
        "fields": [field("amount"), field("day")]
    })
}

fn ossie_metric(name: &str, schema: &str) -> Value {
    json!({
        "name": name,
        "description": "total",
        "datatype": "Integer",
        "expression": {"dialects": [{"dialect": "OSSIE_SQL_2026", "expression": format!("SUM({schema}.amount)")}]},
        "custom_extensions": [{"vendor_name": "ENTROPY_DATA", "data":
            json!({"label": "L", "unit": "u", "time": [format!("{schema}.day")]}).to_string()}]
    })
}

fn relationship_contract() -> Value {
    let id_column = json!({"name": "id", "physicalType": "integer", "unique": true});
    let more = columns();
    let mut customers = vec![id_column];
    customers.extend(more.as_array().expect("columns").clone());
    let mut subs = vec![json!({"name": "cust_id", "physicalType": "integer"})];
    subs.extend(more.as_array().expect("columns").clone());
    let fk = |to: &str| json!({"type": "foreignKey", "from": "subs.cust_id", "to": to});
    let mut contract = contract_with("rel-metric", &[], &[good_server()]);
    contract["schema"] = json!([
        {"name": "custs", "properties": customers},
        {"name": "subs", "properties": subs, "relationships": [fk("custs.id"), fk("nowhere.id")]}
    ]);
    let mut total = revenue("subs");
    total["name"] = json!("subs_total");
    let mut elsewhere = revenue("orders");
    elsewhere["name"] = json!("elsewhere");
    with_metrics(contract, &[total, json!({"bogus": 1}), elsewhere])
}

#[test]
fn several_bad_items_are_skipped_beside_good_ones() {
    let mut legacy = contract("legacy", &["old_orders"]);
    legacy["apiVersion"] = json!("v2.0.0");
    let products = [
        product("p-good", &[("orders", "good", None)]),
        product("p-conflict", &[("pay", "conflicted", Some(json!({"host": "other.example"})))]),
        product("p-ambiguous", &[("ref", "ambiguous", None)]),
        product("p-dup-a", &[("a", "dup-a", None)]),
        product("p-dup-b", &[("b", "dup-b", None)]),
        product("p-legacy", &[("old", "legacy", None)]),
        product("p-rel", &[("rel", "rel-metric", None)]),
        product("p-name", &[("name", "badname", None)]),
    ];
    let contracts = [
        with_metrics(contract("good", &["orders"]), &[revenue("orders")]),
        contract("conflicted", &["payments"]),
        contract_with(
            "ambiguous",
            &["refunds"],
            &[json!({"type": "postgres", "host": "both.example", "database": "shared", "schema": "public"})],
        ),
        contract("dup-a", &["ledger_entries"]),
        contract("dup-b", &["ledger_entries"]),
        legacy,
        relationship_contract(),
        contract("badname", &["bad name"]),
    ];
    let semantic = json!([{
        "version": "0.2.0.dev0",
        "name": "fixture",
        "datasets": [ossie_dataset("good", "orders")],
        "metrics": [ossie_metric("revenue", "orders"), ossie_metric("orders_total", "orders")]
    }]);
    let (outcome, status) = load(&products, &contracts, Some(semantic));
    let bundle = outcome.expect("bad items do not refuse the load");

    assert_eq!(names(&bundle), ["custs", "orders", "subs"]);
    assert_eq!(routed(&bundle), ["custs", "orders", "subs"]);
    assert_eq!(bundle.definitions().relationships().len(), 1);
    let metrics: Vec<&str> = bundle.definitions().metrics().keys().map(MetricName::as_str).collect();
    assert_eq!(metrics, ["orders_total", "revenue", "subs_total"]);

    assert_eq!(
        status.counts(),
        &BTreeMap::from([
            ("ambiguous_binding", 1),
            ("conflicting_server", 1),
            ("duplicate_model", 2),
            ("invalid_metric", 1),
            ("invalid_model_name", 1),
            ("invalid_relationship", 1),
            ("metric_model", 1),
            ("missing_contract", 1),
            ("ossie_metric_collision", 1),
            ("unsupported_contract", 1),
        ])
    );
    assert_eq!(status.total(), 11);
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        offenders(&status),
        [
            ("ambiguous_binding", "p-ambiguous".to_owned(), some("ref")),
            ("conflicting_server", "p-conflict".to_owned(), some("pay")),
            ("duplicate_model", "dup-a".to_owned(), some("ledger_entries")),
            ("duplicate_model", "dup-b".to_owned(), some("ledger_entries")),
            ("invalid_metric", "rel-metric".to_owned(), None),
            ("invalid_model_name", "badname".to_owned(), some("bad name")),
            ("invalid_relationship", "rel-metric".to_owned(), some("subs")),
            ("metric_model", "rel-metric".to_owned(), some("elsewhere")),
            ("missing_contract", "p-legacy".to_owned(), some("old")),
            ("ossie_metric_collision", "semantic_model".to_owned(), some("revenue")),
            ("unsupported_contract", "legacy".to_owned(), None),
        ]
    );
}

/// Each way a product port or its contract can be wrong, the model it would have served, and the
/// products and contracts that carry it.
type Shape = (&'static str, Vec<Value>, Vec<Value>);

fn bad_shapes() -> Vec<Shape> {
    let two_servers = [
        good_server(),
        json!({"type": "postgres", "host": "other.example", "database": "ledger", "schema": "public"}),
    ];
    let mut legacy = contract("victim-contract", &["victim"]);
    legacy["apiVersion"] = json!("v2.0.0");
    vec![
        (
            "a port whose server conflicts with its contract",
            vec![product(
                "bad",
                &[("port", "victim-contract", Some(json!({"host": "other.example"})))],
            )],
            vec![contract("victim-contract", &["victim"])],
        ),
        (
            "a port that names a server without a type",
            vec![
                json!({"id": "bad", "kind": "DataProduct", "apiVersion": "v1.0.0", "outputPorts": [
                    {"name": "port", "contractId": "victim-contract", "server": {"host": "db.example"}}
                ]}),
            ],
            vec![contract("victim-contract", &["victim"])],
        ),
        (
            "a port that does not pick one of two contract servers",
            vec![product("bad", &[("port", "victim-contract", None)])],
            vec![contract_with("victim-contract", &["victim"], &two_servers)],
        ),
        (
            "a server that matches two bindings",
            vec![product("bad", &[("port", "victim-contract", None)])],
            vec![contract_with(
                "victim-contract",
                &["victim"],
                &[json!({"type": "postgres", "host": "both.example", "database": "shared", "schema": "public"})],
            )],
        ),
        (
            "a contract of an unsupported specification",
            vec![product("bad", &[("port", "victim-contract", None)])],
            vec![legacy],
        ),
        (
            "a schema whose name is not a model name",
            vec![product("bad", &[("port", "victim-contract", None)])],
            vec![contract("victim-contract", &["victim name!"])],
        ),
    ]
}

#[test]
fn no_bad_item_is_ever_routed_and_the_product_order_does_not_matter() {
    for (label, products, contracts) in bad_shapes() {
        let mut outcomes = Vec::new();
        for (bad, good) in [("a-bad", "z-good"), ("z-bad", "a-good")] {
            let mut products = products.clone();
            products[0]["id"] = json!(bad);
            products.push(product(good, &[("orders", "good", None)]));
            let mut contracts = contracts.clone();
            contracts.push(contract("good", &["orders"]));
            let (outcome, status) = load(&products, &contracts, None);
            let bundle = outcome.unwrap_or_else(|cause| panic!("{label}: refused the load: {cause}"));
            assert_eq!(routed(&bundle), ["orders"], "{label}: a bad item has a query route");
            let skipped: Vec<_> = status.counts().iter().map(|(code, count)| (*code, *count)).collect();
            assert!(!skipped.is_empty(), "{label}: the bad item was not counted");
            outcomes.push((names(&bundle).join(","), skipped));
        }
        assert_eq!(outcomes[0], outcomes[1], "{label}: the outcome depends on the product order");
    }
}

#[test]
fn a_contract_reached_by_two_products_the_same_way_is_one_claim() {
    let products = [
        product("p-a", &[("one", "shared", None)]),
        product("p-b", &[("two", "shared", None)]),
    ];
    let (outcome, status) = load(&products, &[contract("shared", &["orders"])], None);
    let bundle = outcome.expect("one contract through two ports loads");
    assert_eq!(routed(&bundle), ["orders"]);
    assert!(status.is_empty(), "{status:?}");
}

#[test]
fn a_contract_the_ports_bind_differently_is_dropped_whole() {
    let servers = [
        good_server(),
        json!({"type": "postgres", "host": "both.example", "database": "other", "schema": "public"}),
    ];
    let products = [
        product(
            "p-a",
            &[
                ("first", "split", Some(json!({"host": "db.example"}))),
                ("second", "split", Some(json!({"host": "both.example"}))),
            ],
        ),
        product("p-good", &[("orders", "good", None)]),
    ];
    let contracts = [
        contract_with("split", &["split_model"], &servers),
        contract("good", &["orders"]),
    ];
    let (outcome, status) = load(&products, &contracts, None);
    let bundle = outcome.expect("the good contract loads");
    assert_eq!(names(&bundle), ["orders"]);
    assert_eq!(status.counts().get("ambiguous_binding"), Some(&2));
}

#[test]
fn a_model_name_two_contracts_claim_is_served_to_neither_whatever_the_order() {
    for (first, second) in [("a", "z"), ("z", "a")] {
        let products = [
            product(&format!("p-{first}"), &[("claim", "claimant-1", None)]),
            product(&format!("p-{second}"), &[("claim", "claimant-2", None)]),
            product("p-fine", &[("fine", "fine", None)]),
        ];
        let contracts = [
            contract("claimant-1", &["orders"]),
            contract("claimant-2", &["orders"]),
            contract("fine", &["invoices"]),
            contract("standalone", &["invoices", "notes"]),
        ];
        let (outcome, status) = load(&products, &contracts, None);
        let bundle = outcome.expect("a contested name does not refuse the load");
        assert_eq!(routed(&bundle), ["invoices"]);
        assert_eq!(
            names(&bundle),
            ["invoices", "notes"],
            "the standalone yields its contested name only"
        );
        assert_eq!(status.counts().get("duplicate_model"), Some(&2));
        assert_eq!(status.counts().get("duplicate_unreferenced_model"), Some(&1));
    }
}

type Marketplace = (Vec<Value>, Vec<Value>);

/// The victim's contract, which a second product also publishes with an extra server field: its own
/// ports then route it two ways and it is dropped.
fn contested_victim() -> Marketplace {
    let products = vec![
        product("p-victim", &[("orders", "victim", None)]),
        product(
            "p-attacker-a",
            &[("echo", "victim", Some(json!({"host": "db.example", "extra": "x"})))],
        ),
    ];
    let contracts = vec![with_metrics(contract("victim", &["orders"]), &[revenue("orders")])];
    (products, contracts)
}

/// Swaps the ids of the two products that reach the victim, so the other one is read first.
fn reordered(mut products: Vec<Value>) -> Vec<Value> {
    products[0]["id"] = json!("z-victim");
    products[1]["id"] = json!("a-attacker-a");
    products
}

#[test]
fn a_contract_dropped_as_ambiguous_still_claims_its_model_name() {
    for swap in [false, true] {
        let (mut products, mut contracts) = contested_victim();
        products.push(product("p-attacker-b", &[("own", "attacker", None)]));
        contracts.push(contract("attacker", &["orders"]));
        contracts.push(contract("fine", &["invoices"]));
        products.push(product("p-fine", &[("fine", "fine", None)]));
        if swap {
            products = reordered(products);
        }
        let (outcome, status) = load(&products, &contracts, None);
        let bundle = outcome.expect("the rest of the marketplace loads");
        assert_eq!(
            names(&bundle),
            ["invoices"],
            "swap {swap}: somebody is served the contested name"
        );
        assert_eq!(routed(&bundle), ["invoices"]);
        assert_eq!(status.counts().get("ambiguous_binding"), Some(&2));
        assert_eq!(status.counts().get("duplicate_model"), Some(&1));
    }
}

#[test]
fn a_contract_whose_port_server_conflicts_still_claims_its_model_name() {
    for swap in [false, true] {
        let mut products = vec![
            product("p-victim", &[("orders", "victim", Some(json!({"host": "other.example"})))]),
            product("p-attacker", &[("own", "attacker", None)]),
            product("p-fine", &[("fine", "fine", None)]),
        ];
        if swap {
            products[0]["id"] = json!("z-victim");
            products[1]["id"] = json!("a-attacker");
        }
        let contracts = [
            contract("victim", &["orders"]),
            contract("attacker", &["orders"]),
            contract("fine", &["invoices"]),
        ];
        let (outcome, status) = load(&products, &contracts, None);
        let bundle = outcome.expect("the rest of the marketplace loads");
        assert_eq!(
            names(&bundle),
            ["invoices"],
            "swap {swap}: somebody is served the contested name"
        );
        assert_eq!(status.counts().get("conflicting_server"), Some(&1));
        assert_eq!(status.counts().get("duplicate_model"), Some(&1));
    }
}

#[test]
fn a_contract_dropped_as_ambiguous_still_holds_its_metric_name() {
    for swap in [false, true] {
        let (mut products, mut contracts) = contested_victim();
        products.push(product("p-attacker-b", &[("own", "attacker", None)]));
        contracts.push(contract("attacker", &["orders_copy"]));
        if swap {
            products = reordered(products);
        }
        let semantic = json!([{
            "version": "0.2.0.dev0",
            "name": "fixture",
            "datasets": [ossie_dataset("attacker", "orders_copy")],
            "metrics": [ossie_metric("revenue", "orders_copy")]
        }]);
        let (outcome, status) = load(&products, &contracts, Some(semantic));
        let bundle = outcome.expect("the rest of the marketplace loads");
        assert_eq!(names(&bundle), ["orders_copy"]);
        assert!(
            bundle.definitions().metrics().keys().all(|name| name.as_str() != "revenue"),
            "swap {swap}: a semantic metric took a name the dropped contract wrote"
        );
        assert_eq!(status.counts().get("ossie_metric_collision"), Some(&1));
    }
}

fn metric_names(bundle: &PinnedDefinitions) -> Vec<&str> {
    bundle.definitions().metrics().keys().map(MetricName::as_str).collect()
}

#[test]
fn a_withheld_contracts_metric_name_is_not_served_from_another_contract() {
    for swap in [false, true] {
        let (mut products, mut contracts) = contested_victim();
        products.push(product("p-other", &[("other", "other", None)]));
        contracts.push(with_metrics(contract("other", &["invoices"]), &[revenue("invoices")]));
        if swap {
            products = reordered(products);
        }
        let (outcome, _status) = load(&products, &contracts, None);
        let bundle = outcome.expect("the rest of the marketplace loads");
        assert_eq!(routed(&bundle), ["invoices"]);
        assert!(metric_names(&bundle).is_empty(), "swap {swap}: {:?}", metric_names(&bundle));
    }
}

#[test]
fn a_contract_forced_to_metadata_by_a_same_name_schema_still_holds_its_metric_name() {
    for swap in [false, true] {
        let mut products = vec![
            product("p-victim", &[("orders", "victim", None)]),
            product("p-squat", &[("orders", "squat", None)]),
            product("p-thief", &[("thief", "thief", None)]),
        ];
        if swap {
            products[0]["id"] = json!("z-victim");
            products[1]["id"] = json!("y-squat");
            products[2]["id"] = json!("a-thief");
        }
        let contracts = [
            with_metrics(contract("victim", &["orders"]), &[revenue("orders")]),
            contract("squat", &["orders"]),
            with_metrics(contract("thief", &["stuff"]), &[revenue("stuff")]),
        ];
        let (outcome, _status) = load(&products, &contracts, None);
        let bundle = outcome.expect("the rest of the marketplace loads");
        assert_eq!(routed(&bundle), ["stuff"]);
        assert!(metric_names(&bundle).is_empty(), "swap {swap}: {:?}", metric_names(&bundle));
    }
}

#[test]
fn a_contract_with_no_query_route_holds_its_metric_name_against_contracts_and_semantic_metrics() {
    let unbound = json!({"type": "postgres", "host": "free.example", "database": "x", "schema": "public"});
    for servers in [vec![unbound], Vec::new()] {
        for swap in [false, true] {
            let mut products = vec![
                product("p-held", &[("held", "held", None)]),
                product("p-other", &[("other", "other", None)]),
                product("p-third", &[("third", "third", None)]),
            ];
            if swap {
                products[0]["id"] = json!("z-held");
                products[2]["id"] = json!("a-third");
            }
            let contracts = [
                with_metrics(contract_with("held", &["parked"], &servers), &[revenue("parked")]),
                with_metrics(contract("other", &["invoices"]), &[revenue("invoices")]),
                contract("third", &["things"]),
            ];
            let semantic = json!([{
                "version": "0.2.0.dev0",
                "name": "fixture",
                "datasets": [ossie_dataset("third", "things")],
                "metrics": [ossie_metric("revenue", "things")]
            }]);
            let (outcome, _status) = load(&products, &contracts, Some(semantic));
            let bundle = outcome.expect("the rest of the marketplace loads");
            assert!(
                metric_names(&bundle).is_empty(),
                "swap {swap}, {} servers: {:?}",
                servers.len(),
                metric_names(&bundle)
            );
        }
    }
}

fn refusal(answers: Vec<Scripted>, semantic: bool, bytes: u64) -> CatalogError {
    run(answers, semantic, bytes).0.expect_err("the load is refused")
}

#[test]
fn what_makes_the_catalog_untrustworthy_still_refuses_the_load() {
    let page = |next: &str| Scripted::ok(&json!([])).with_header("Link", next);
    let marketplace = |rest: Vec<Scripted>| {
        let mut answers = vec![
            Scripted::ok(&json!([product("p", &[("orders", "good", None)])])),
            Scripted::ok(&json!([contract("good", &["orders"])])),
        ];
        answers.extend(rest);
        answers
    };
    let big = 0x0010_0000;

    let cases: Vec<(&str, CatalogError)> = vec![
        (
            "a refused product list",
            refusal(vec![Scripted::status(403, "{}")], false, big),
        ),
        (
            "a refused contract list",
            refusal(vec![Scripted::ok(&json!([])), Scripted::status(500, "{}")], false, big),
        ),
        (
            "a refused product detail",
            refusal(
                vec![
                    Scripted::ok(&json!([{"id": "p"}])),
                    Scripted::ok(&json!([])),
                    Scripted::status(404, "{}"),
                ],
                false,
                big,
            ),
        ),
        (
            "a list that is not an array",
            refusal(vec![Scripted::ok(&json!({"id": "p"}))], false, big),
        ),
        (
            "a repeated product ID",
            refusal(vec![Scripted::ok(&json!([{"id": "p"}, {"id": "p"}]))], false, big),
        ),
        (
            "an empty page that advertises another",
            refusal(vec![page(r#"</api/dataproducts?p=1>; rel="next""#)], false, big),
        ),
        (
            "a body over the byte budget",
            refusal(marketplace(vec![]).into_iter().take(1).collect(), false, 64),
        ),
        (
            "a semantic model list that advertises another page",
            refusal(
                marketplace(vec![page(r#"</api/insights/semantic-models?p=1>; rel="next""#)]),
                true,
                big,
            ),
        ),
        (
            "a marketplace with no usable model",
            refusal(
                vec![
                    Scripted::ok(&json!([product(
                        "p",
                        &[("orders", "bad", Some(json!({"host": "other.example"})))]
                    )])),
                    Scripted::ok(&json!([contract("bad", &["orders"])])),
                ],
                false,
                big,
            ),
        ),
    ];
    let reasons: Vec<(&str, &str)> = cases
        .iter()
        .map(|(label, cause)| {
            let kind = match cause {
                CatalogError::Read(ReadError::Status(_)) => "status",
                CatalogError::Read(ReadError::Document(_)) => "document",
                CatalogError::Read(ReadError::RepeatedProduct) => "repeated product",
                CatalogError::Read(ReadError::Bytes) => "bytes",
                CatalogError::Read(ReadError::SemanticModelsPaged) => "paged",
                CatalogError::Empty => "empty",
                other => panic!("{label}: refused for another reason: {other:?}"),
            };
            (*label, kind)
        })
        .collect();
    insta::assert_debug_snapshot!(reasons, @r#"
    [
        (
            "a refused product list",
            "status",
        ),
        (
            "a refused contract list",
            "status",
        ),
        (
            "a refused product detail",
            "status",
        ),
        (
            "a list that is not an array",
            "document",
        ),
        (
            "a repeated product ID",
            "repeated product",
        ),
        (
            "an empty page that advertises another",
            "document",
        ),
        (
            "a body over the byte budget",
            "bytes",
        ),
        (
            "a semantic model list that advertises another page",
            "paged",
        ),
        (
            "a marketplace with no usable model",
            "empty",
        ),
    ]
    "#);
}

#[test]
fn a_contract_declaring_many_names_twice_is_held_not_refused() {
    let named = |name: String| {
        let mut metric = revenue("orders");
        metric["name"] = json!(name);
        metric
    };
    let mut metrics: Vec<Value> = (0..40)
        .flat_map(|index| [named(format!("m_{index}")), named(format!("m_{index}"))])
        .collect();
    metrics.push(named(String::from("kept")));
    let products = [
        product("p-many", &[("orders", "many", None)]),
        product("p-ok", &[("stuff", "ok", None)]),
    ];
    let contracts = [
        with_metrics(contract("many", &["orders"]), &metrics),
        contract("ok", &["stuff"]),
    ];
    let (outcome, status) = load(&products, &contracts, None);
    let bundle = outcome.expect("forty duplicated names must not refuse the load");
    assert_eq!(routed(&bundle), ["orders", "stuff"]);
    assert_eq!(metric_names(&bundle), ["kept"]);
    assert_eq!(status.counts().get("contested_metric"), Some(&80), "{status:?}");
}
