//! Which servers a binding picks out: the type and every listed field, compared as text.

use super::*;

fn server(extra: &Value) -> Value {
    let mut server = json!({"type": "postgres", "host": "db.example", "database": "ledger", "schema": "public"});
    for (key, value) in extra.as_object().expect("extra fields are an object") {
        server[key] = value.clone();
    }
    server
}

fn postgres(fields: &[(&str, &str)]) -> Binding {
    Binding::new(
        Backend::Postgres,
        String::from("postgres"),
        fields
            .iter()
            .map(|&(name, value)| (String::from(name), String::from(value)))
            .collect(),
        SourceName::parse("warehouse").expect("valid source name"),
    )
    .expect("binding has a field beyond type")
}

fn orders(catalog: &EntropyCatalog) -> sutura_domain::catalog::Model {
    catalog
        .load()
        .expect("the marketplace loads")
        .definitions()
        .models()
        .get(&ModelName::parse("orders").expect("valid model name"))
        .expect("the schema is present")
        .clone()
}

/// Loads one linked contract with `server` against `bindings`: the model, and the unbound count.
fn loaded(server: Value, bindings: Vec<Binding>) -> (sutura_domain::catalog::Model, usize) {
    let fake = marketplace(&[server], None, true);
    let catalog = catalog(&fake, bindings);
    let model = orders(&catalog);
    let unbound = catalog.load_status().counts().get("unbound_server").copied().unwrap_or(0);
    assert_eq!(fake.finish().len(), 3);
    (model, unbound)
}

#[test]
fn a_server_whose_listed_field_differs_is_not_bound() {
    let (model, unbound) = loaded(server(&json!({})), vec![postgres(&[("host", "other.example")])]);
    assert!(model.source().is_none());
    assert!(model.table().as_metadata_only_name().is_some());
    assert_eq!(unbound, 1);
}

#[test]
fn a_server_of_another_type_is_not_bound() {
    let (model, unbound) = loaded(
        server(&json!({"type": "bigquery"})),
        vec![postgres(&[("host", "db.example")])],
    );
    assert!(model.source().is_none());
    assert_eq!(unbound, 1);
}

#[test]
fn an_integer_port_matches_its_decimal_text() {
    let (model, unbound) = loaded(server(&json!({"port": 5432})), vec![postgres(&[("port", "5432")])]);
    assert_eq!(model.source().map(SourceName::as_str), Some("warehouse"));
    assert_eq!(unbound, 0);
}

#[test]
fn a_field_absent_or_non_text_never_matches() {
    let cases = [
        ("absent", json!({}), "5432"),
        ("null", json!({"port": null}), "null"),
        ("boolean", json!({"port": true}), "true"),
        ("fraction", json!({"port": 5432.5}), "5432.5"),
        ("list", json!({"port": [5432]}), "[5432]"),
        ("object", json!({"port": {"number": 5432}}), "5432"),
    ];
    for (label, extra, expected) in cases {
        let (model, unbound) = loaded(server(&extra), vec![postgres(&[("port", expected)])]);
        assert!(model.source().is_none(), "{label} was matched");
        assert_eq!(unbound, 1, "{label} was not counted");
    }
}

#[test]
fn two_matching_bindings_skip_the_port_and_leave_nothing_to_load() {
    let fake = marketplace(&[server(&json!({}))], None, true);
    let catalog = catalog(
        &fake,
        vec![postgres(&[("host", "db.example")]), postgres(&[("database", "ledger")])],
    );
    assert!(matches!(catalog.load().err(), Some(CatalogError::Empty)));
    assert_eq!(fake.finish().len(), 3);
}
