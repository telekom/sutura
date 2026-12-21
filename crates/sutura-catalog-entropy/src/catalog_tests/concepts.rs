//! What a contract's concept links do, and do not do, to the models they describe.

use std::collections::BTreeSet;

use sutura_domain::catalog::{AudienceGrant, DefinitionsByteBound};
use sutura_domain::model::{AudienceId, ColumnName};

use super::*;
use crate::concept::ConceptLinkBase;

const BASE: &str = "https://marketplace.example/acme/semantics/";
const LINK: &str = "https://marketplace.example/acme/semantics/finance";

pub(super) fn link(concept: &str) -> Value {
    json!({"type": "semantics", "url": format!("{LINK}/{concept}")})
}

pub(super) fn concepts() -> Value {
    json!([
        {
            "id": "recurring_revenue", "name": "recurring_revenue", "kind": "metric",
            "description": "Monthly recurring revenue from active subscriptions",
            "business_name": "Recurring Revenue", "unit": "EUR", "better_when": "higher",
            "tags": ["finance", "subscription"],
            "ai_context": {"synonyms": ["MRR", "subscription income"]},
            "formula": "SUM(never_compiled_formula)", "classification": "restricted"
        },
        {"id": "customer", "name": "customer", "kind": "entity", "description": "A paying customer", "tags": ["core"]},
        {"id": "amount_eur", "name": "amount_eur", "kind": "property", "description": "Invoice amount in euro", "unit": "EUR"}
    ])
}

/// One bound `orders` table with a link at each of the three levels, one link that names no concept
/// and one definition that is not a concept link.
pub(super) fn contract(servers: &Value) -> Value {
    json!({
        "id": "contract-1",
        "kind": "DataContract",
        "apiVersion": "v3.1.0",
        "servers": servers,
        "authoritativeDefinitions": [link("recurring_revenue")],
        "schema": [{
            "name": "orders",
            "description": "Customer orders.",
            "authoritativeDefinitions": [link("customer")],
            "properties": [
                {"name": "amount", "physicalType": "integer", "description": "Order amount",
                 "authoritativeDefinitions": [link("amount_eur")]},
                {"name": "day", "physicalType": "date",
                 "authoritativeDefinitions": [link("ghost"), {"type": "businessDefinition", "url": "https://x.example/d"}]}
            ]
        }]
    })
}

pub(super) fn postgres() -> Value {
    json!([{"type": "postgres", "host": "db.example", "database": "ledger", "schema": "public"}])
}

pub(super) fn serve(contract: &Value, concept_answers: Vec<Scripted>) -> FakeServer {
    let mut answers = vec![
        Scripted::ok(&json!([{"id": "product-1"}])),
        Scripted::ok(&json!([contract])),
        Scripted::ok(&json!({
            "id": "product-1", "kind": "DataProduct", "apiVersion": "v1.0.0",
            "outputPorts": [{"name": "orders", "contractId": "contract-1"}]
        })),
    ];
    answers.extend(concept_answers);
    FakeServer::start(answers)
}

pub(super) fn listed() -> Vec<Scripted> {
    vec![Scripted::ok(&json!([{"namespace": "finance"}])), Scripted::ok(&concepts())]
}

pub(super) fn catalog_over(server: &FakeServer, read_concepts: bool, bound: bool, audience: Audience) -> EntropyCatalog {
    catalog_bounded(server, read_concepts, bound, audience, DefinitionsByteBound::default())
}

pub(super) fn catalog_bounded(
    server: &FakeServer,
    read_concepts: bool,
    bound: bool,
    audience: Audience,
    definitions: DefinitionsByteBound,
) -> EntropyCatalog {
    let bounds = ReadBounds::parse(5, 0x0010_0000).expect("valid read bounds");
    let reader = Reader::new(
        Endpoint::parse(&server.endpoint()).expect("loopback endpoint"),
        fixed(bounds, None),
        sutura_http_client::token::TokenSource::fixed(sutura_domain::identity::Secret::new("fixture-token"))
            .expect("a bearer value"),
        bounds,
    )
    .with_semantic_concepts(read_concepts.then(|| ConceptLinkBase::parse(BASE).expect("a link base")));
    let bindings = if bound {
        vec![
            Binding::new(
                Backend::Postgres,
                String::from("postgres"),
                BTreeMap::from([(String::from("host"), String::from("db.example"))]),
                SourceName::parse("warehouse").expect("valid source name"),
            )
            .expect("binding has a field beyond type"),
        ]
    } else {
        Vec::new()
    };
    EntropyCatalog::new(
        SourceName::parse("marketplace").expect("valid catalog name"),
        DefinitionVersion::parse("fixture").expect("valid version"),
        reader,
        bindings,
        definitions,
        String::from("sutura_metrics"),
        audience,
    )
}

pub(super) fn orders(bundle: &sutura_domain::pinned::PinnedDefinitions) -> sutura_domain::catalog::Model {
    bundle
        .definitions()
        .models()
        .get(&ModelName::parse("orders").expect("valid model name"))
        .expect("the schema is present")
        .clone()
}

#[test]
fn links_at_the_three_levels_describe_the_model_and_its_column() {
    let server = serve(&contract(&postgres()), listed());
    let catalog = catalog_over(&server, true, true, Audience::Open);
    let model = orders(&catalog.load().expect("loads"));
    insta::assert_snapshot!(model.description(), @"
    Customer orders.

    Concept customer (entity): A paying customer
    Concept Recurring Revenue (metric): Monthly recurring revenue from active subscriptions. Unit: EUR. Better when: higher. Context: MRR, subscription income
    ");
    insta::assert_debug_snapshot!(model.tags().collect::<Vec<_>>(), @r#"
    [
        "core",
        "finance",
        "subscription",
    ]
    "#);
    insta::assert_debug_snapshot!(model.terms(), @r#"
    [
        "customer",
        "recurring_revenue",
        "Recurring Revenue",
    ]
    "#);
    let amount = model.column(&ColumnName::parse("amount").expect("a column")).expect("amount");
    insta::assert_snapshot!(amount.description(), @"
    Order amount

    Concept amount eur (property): Invoice amount in euro. Unit: EUR
    ");
    let day = model.column(&ColumnName::parse("day").expect("a column")).expect("day");
    assert_eq!(day.description(), "");
    insta::assert_debug_snapshot!(catalog.load_status().counts(), @r#"
    {
        "unresolved_concept_link": 1,
    }
    "#);
    drop(server.finish());
}

#[test]
fn an_unbound_model_carries_the_same_metadata_on_its_fields() {
    let server = serve(&contract(&json!([])), listed());
    let catalog = catalog_over(&server, true, false, Audience::Open);
    let model = orders(&catalog.load().expect("loads"));
    assert!(model.source().is_none());
    assert!(
        model
            .description()
            .starts_with("Customer orders.\n\nConcept customer (entity)")
    );
    let amount = model.metadata_column("amount").expect("amount");
    insta::assert_debug_snapshot!(
        (amount.description(), amount.tags().collect::<Vec<_>>(), amount.terms().collect::<Vec<_>>()),
        @r#"
    (
        Some(
            "Order amount\n\nConcept amount eur (property): Invoice amount in euro. Unit: EUR",
        ),
        [],
        [
            "amount_eur",
        ],
    )
    "#
    );
    drop(server.finish());
}

#[test]
fn nothing_is_attached_or_counted_unless_concepts_were_asked_for() {
    let server = serve(&contract(&postgres()), Vec::new());
    let catalog = catalog_over(&server, false, true, Audience::Open);
    let model = orders(&catalog.load().expect("loads"));
    assert_eq!(model.description(), "Customer orders.");
    assert_eq!(model.tags().count(), 0);
    assert_eq!(model.terms(), &[] as &[String]);
    assert!(catalog.load_status().counts().is_empty());
    assert_eq!(server.finish().len(), 3, "no semantics request was made");
}

#[test]
fn a_concept_changes_neither_access_nor_what_a_query_is_planned_over() {
    let restricted = || {
        Audience::Restricted(
            AudienceGrant::parse(BTreeSet::from([AudienceId::parse("finance").expect("an audience id")])).expect("one id grants"),
        )
    };
    let with_server = serve(&contract(&postgres()), listed());
    let with = catalog_over(&with_server, true, true, restricted()).load().expect("loads");
    let without_server = serve(&contract(&postgres()), Vec::new());
    let without = catalog_over(&without_server, false, true, restricted())
        .load()
        .expect("loads");
    drop((with_server.finish(), without_server.finish()));
    let (with_model, without_model) = (orders(&with), orders(&without));
    assert_eq!(with_model.audience(), Some(&restricted()));
    assert_eq!(with_model.audience(), without_model.audience());
    assert_eq!(with_model.source(), without_model.source());
    assert_eq!(with_model.table(), without_model.table());
    let types = |model: &sutura_domain::catalog::Model| {
        model
            .columns()
            .map(|column| (column.name().clone(), column.data_type().cloned(), column.nullable()))
            .collect::<Vec<_>>()
    };
    assert_eq!(types(&with_model), types(&without_model));
    assert_eq!(with.definitions().metrics(), without.definitions().metrics());
    assert_eq!(with.definitions().relationships(), without.definitions().relationships());
}

#[test]
fn the_formula_and_the_classification_are_never_surfaced() {
    let server = serve(&contract(&postgres()), listed());
    let model = orders(&catalog_over(&server, true, true, Audience::Open).load().expect("loads"));
    drop(server.finish());
    let everything = serde_json::to_string(&model).expect("a model serializes");
    for hidden in ["never_compiled_formula", "SUM(", "restricted"] {
        assert!(!everything.contains(hidden), "{hidden:?} reached the model: {everything}");
    }
}

#[test]
fn a_concept_text_a_description_refuses_is_dropped_and_counted_without_losing_the_model() {
    let hostile = json!([{"id": "customer", "name": "customer", "description": "pay\u{202e}load", "unit": "EUR"}]);
    let server = serve(
        &contract(&postgres()),
        vec![Scripted::ok(&json!([{"namespace": "finance"}])), Scripted::ok(&hostile)],
    );
    let catalog = catalog_over(&server, true, true, Audience::Open);
    let model = orders(&catalog.load().expect("the model still loads"));
    drop(server.finish());
    assert_eq!(model.description(), "Customer orders.\n\nConcept customer. Unit: EUR");
    assert_eq!(catalog.load_status().counts().get("invalid_concept_text"), Some(&1));
}

#[test]
fn a_tag_or_a_term_with_the_arabic_letter_mark_is_dropped_and_counted_while_the_model_loads() {
    let marked = json!([{
        "id": "customer", "name": "customer", "business_name": "Cust\u{61c}omer",
        "description": "A paying customer", "tags": ["co\u{61c}re", "core"]
    }]);
    let server = serve(
        &contract(&postgres()),
        vec![Scripted::ok(&json!([{"namespace": "finance"}])), Scripted::ok(&marked)],
    );
    let catalog = catalog_over(&server, true, true, Audience::Open);
    let model = orders(&catalog.load().expect("the model still loads"));
    drop(server.finish());
    assert_eq!(model.tags().collect::<Vec<_>>(), ["core"]);
    assert_eq!(model.terms(), ["customer"]);
    // Two, the tag and the term. The label `Cust\u{61c}omer` also reaches the concept line, which a
    // description accepts with the mark, so it is not counted: that is what `Some(&2)` pins.
    assert_eq!(catalog.load_status().counts().get("invalid_concept_text"), Some(&2));
}

#[test]
fn a_tag_or_a_term_with_any_invisible_character_the_report_names_is_dropped_and_counted() {
    let marked = json!([{
        "id": "customer", "name": "customer", "business_name": "Customer\u{fe0f}",
        "description": "A paying customer", "tags": ["core\u{fe0f}", "core"]
    }]);
    let server = serve(
        &contract(&postgres()),
        vec![Scripted::ok(&json!([{"namespace": "finance"}])), Scripted::ok(&marked)],
    );
    let catalog = catalog_over(&server, true, true, Audience::Open);
    let model = orders(&catalog.load().expect("the model still loads"));
    drop(server.finish());
    assert_eq!(model.tags().collect::<Vec<_>>(), ["core"]);
    assert_eq!(model.terms(), ["customer"]);
    assert_eq!(catalog.load_status().counts().get("invalid_concept_text"), Some(&2));
}

#[test]
fn a_description_with_no_room_for_the_concept_keeps_the_contract_prose_and_counts() {
    let mut full = contract(&postgres());
    full["schema"][0]["description"] = json!("x".repeat(4090));
    let server = serve(&full, listed());
    let catalog = catalog_over(&server, true, true, Audience::Open);
    let model = orders(&catalog.load().expect("loads"));
    drop(server.finish());
    assert_eq!(model.description().len(), 4090);
    assert_eq!(catalog.load_status().counts().get("concept_text_dropped"), Some(&1));
}

#[test]
fn links_past_the_per_level_cap_are_counted_and_ignored() {
    let many: Vec<Value> = (0..10)
        .map(|n| json!({"id": format!("c{n}"), "name": format!("c{n}")}))
        .collect();
    let mut linked = contract(&postgres());
    linked["authoritativeDefinitions"] = json!([]);
    linked["schema"][0]["authoritativeDefinitions"] = json!((0..10).map(|n| link(&format!("c{n}"))).collect::<Vec<_>>());
    let server = serve(
        &linked,
        vec![Scripted::ok(&json!([{"namespace": "finance"}])), Scripted::ok(&json!(many))],
    );
    let catalog = catalog_over(&server, true, true, Audience::Open);
    let model = orders(&catalog.load().expect("loads"));
    drop(server.finish());
    assert_eq!(model.terms().len(), crate::concept::MAX_LINKS_PER_LEVEL);
    assert_eq!(catalog.load_status().counts().get("concept_link_over_cap"), Some(&2));
}

#[test]
fn a_link_to_another_organisation_describes_nothing_and_is_counted() {
    let mut foreign = contract(&postgres());
    foreign["schema"][0]["authoritativeDefinitions"] = json!([
        {"type": "semantics", "url": "https://marketplace.example/other/semantics/finance/customer"},
        {"type": "semantics", "url": "https://elsewhere.example/acme/semantics/finance/customer"}
    ]);
    foreign["authoritativeDefinitions"] = json!([]);
    let server = serve(&foreign, listed());
    let catalog = catalog_over(&server, true, true, Audience::Open);
    let model = orders(&catalog.load().expect("loads"));
    drop(server.finish());
    assert_eq!(model.description(), "Customer orders.");
    assert_eq!(model.tags().count(), 0);
    assert_eq!(catalog.load_status().counts().get("unresolved_concept_link"), Some(&3));
}

#[test]
fn an_iri_two_concepts_share_is_counted_and_resolves_neither_without_refusing_the_load() {
    let shared = json!([
        {"id": "customer", "name": "customer", "description": "A paying customer", "iri": "urn:shared"},
        {"id": "recurring_revenue", "name": "recurring_revenue", "iri": "urn:shared"}
    ]);
    let mut linked = contract(&postgres());
    linked["schema"][0]["authoritativeDefinitions"] = json!([link("customer"), {"type": "semantics", "url": "urn:shared"}]);
    let server = serve(
        &linked,
        vec![Scripted::ok(&json!([{"namespace": "finance"}])), Scripted::ok(&shared)],
    );
    let catalog = catalog_over(&server, true, true, Audience::Open);
    let model = orders(&catalog.load().expect("the load is not refused"));
    drop(server.finish());
    assert!(model.description().contains("Concept customer"));
    assert_eq!(catalog.load_status().counts().get("ambiguous_concept_iri"), Some(&1));
    // The shared IRI, the column link to an absent `amount_eur` and the link to `ghost`.
    assert_eq!(catalog.load_status().counts().get("unresolved_concept_link"), Some(&3));
}

/// A contract with a certified metric, and four concepts of about 900 bytes linked at the schema.
fn bulky() -> (Value, Vec<Scripted>) {
    let mut bulky = contract(&postgres());
    bulky["authoritativeDefinitions"] = json!([]);
    bulky["schema"][0]["authoritativeDefinitions"] = json!((0..4).map(|n| link(&format!("bulk{n}"))).collect::<Vec<_>>());
    bulky["customProperties"] = json!([{
        "property": "sutura_metrics",
        "value": [{
            "name": "revenue",
            "definition": {
                "model": "orders",
                "measure": {"simple": {"aggregate": "sum", "column": "amount"}},
                "time_column": "day",
                "grains": ["month"]
            }
        }]
    }]);
    let listed: Vec<Value> = (0..4)
        .map(|n| json!({"id": format!("bulk{n}"), "name": format!("bulk{n}"), "description": "x".repeat(900)}))
        .collect();
    (
        bulky,
        vec![Scripted::ok(&json!([{"namespace": "finance"}])), Scripted::ok(&json!(listed))],
    )
}

/// What one model and the contract's metric serialize to, so a bound can be set against them.
fn sized(bundle: &sutura_domain::pinned::PinnedDefinitions) -> (usize, usize) {
    let model = serde_json::to_vec(&orders(bundle)).expect("a model serializes").len();
    let metrics = bundle
        .definitions()
        .metrics()
        .values()
        .map(|metric| serde_json::to_vec(metric).expect("a metric serializes").len())
        .sum();
    (model, metrics)
}

#[test]
fn concept_text_past_the_definitions_bound_is_dropped_and_counted() {
    let (linked, concept_answers) = bulky();
    let probe = serve(&linked, Vec::new());
    let plain = catalog_over(&probe, false, true, Audience::Open).load().expect("loads");
    drop(probe.finish());
    let (model, metric) = sized(&plain);
    assert_eq!(plain.definitions().metrics().len(), 1);

    let server = serve(&linked, concept_answers);
    let bound = DefinitionsByteBound::parse(model + metric + 100).expect("a bound");
    let catalog = catalog_bounded(&server, true, true, Audience::Open, bound);
    let bundle = catalog.load().expect("concept text never refuses the load");
    drop(server.finish());
    assert_eq!(orders(&bundle).description(), "Customer orders.");
    assert_eq!(bundle.definitions().metrics().len(), 1);
    assert_eq!(catalog.load_status().counts().get("concept_text_over_budget"), Some(&1));
}

#[test]
fn concept_text_that_leaves_no_room_for_a_metric_is_dropped_and_counted() {
    let (linked, concept_answers) = bulky();
    let full = serve(&linked, concept_answers);
    let annotated = catalog_over(&full, true, true, Audience::Open).load().expect("loads");
    drop(full.finish());
    let (model, _) = sized(&annotated);
    assert!(model > 3000, "the concept text is in the model: {model}");

    let (linked, concept_answers) = bulky();
    let server = serve(&linked, concept_answers);
    let bound = DefinitionsByteBound::parse(model).expect("a bound");
    let catalog = catalog_bounded(&server, true, true, Audience::Open, bound);
    let bundle = catalog.load().expect("concept text never refuses the load");
    drop(server.finish());
    assert_eq!(orders(&bundle).description(), "Customer orders.");
    assert_eq!(bundle.definitions().metrics().len(), 1);
    assert_eq!(catalog.load_status().counts().get("concept_text_over_budget"), Some(&1));
}
