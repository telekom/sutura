//! The semantic concept read: the same bounded path as every other read, failing closed.

use super::limits::reader_over;
use super::*;

fn namespaces() -> Scripted {
    Scripted::ok(&json!([{"namespace": "finance", "name": "Finance"}]))
}

fn concept(id: &str) -> serde_json::Value {
    json!({"id": id, "name": id, "kind": "metric", "description": "Recurring revenue", "formula": "SUM(x)"})
}

/// An empty marketplace followed by `rest`: the product index, the contract index, then concepts.
fn marketplace(rest: Vec<Scripted>) -> FakeServer {
    let mut answers = vec![Scripted::ok(&json!([])), Scripted::ok(&json!([]))];
    answers.extend(rest);
    FakeServer::start(answers)
}

const BASE: &str = "https://h.example/acme/semantics/";

fn base() -> ConceptLinkBase {
    ConceptLinkBase::parse(BASE).expect("a link base")
}

fn read(server: &FakeServer, bytes: u64) -> Result<Snapshot, ReadError> {
    reader_over(server, 5, bytes).with_semantic_concepts(Some(base())).snapshot()
}

#[test]
fn concepts_are_read_per_namespace_with_the_bearer_on_the_configured_origin() {
    let server = marketplace(vec![namespaces(), Scripted::ok(&json!([concept("mrr"), concept("arr")]))]);
    let snapshot = read(&server, 0x0001_0000).expect("namespaces and concepts are readable");
    let concepts = snapshot.concepts().expect("asked for");
    assert_eq!(concepts.len(), 2);
    assert!(concepts.resolve("https://h.example/acme/semantics/finance/mrr").is_some());
    let requests = server.finish();
    assert_eq!(
        requests[2].request_line(),
        "GET /api/semantics/experimental/namespaces HTTP/1.1"
    );
    assert_eq!(
        requests[3].request_line(),
        "GET /api/semantics/experimental/namespaces/finance/concepts HTTP/1.1"
    );
    assert_eq!(requests[3].authorization(), Some("Bearer fixture-token"));
}

#[test]
fn concepts_are_not_requested_unless_asked_for() {
    let server = FakeServer::start(vec![Scripted::ok(&json!([])), Scripted::ok(&json!([]))]);
    let snapshot = reader_over(&server, 5, 0x0001_0000).snapshot().expect("no concept read");
    assert!(snapshot.concepts().is_none());
    assert_eq!(server.finish().len(), 2);
}

#[test]
fn a_namespace_segment_is_encoded_in_the_path() {
    let server = marketplace(vec![Scripted::ok(&json!([{"namespace": "a b"}])), Scripted::ok(&json!([]))]);
    read(&server, 0x0001_0000).expect("readable");
    assert_eq!(
        server.finish()[3].request_line(),
        "GET /api/semantics/experimental/namespaces/a%20b/concepts HTTP/1.1"
    );
}

#[test]
fn a_refused_namespace_or_concept_list_refuses_the_load() {
    for status in [403u16, 404] {
        let listing = marketplace(vec![Scripted::status(status, "{}")]);
        let refused = read(&listing, 0x0001_0000).err();
        assert!(
            matches!(refused, Some(ReadError::Status(code)) if code == status),
            "{refused:?}"
        );
        drop(listing.finish());
        let concepts = marketplace(vec![namespaces(), Scripted::status(status, "{}")]);
        let refused = read(&concepts, 0x0001_0000).err();
        assert!(
            matches!(refused, Some(ReadError::Status(code)) if code == status),
            "{refused:?}"
        );
        drop(concepts.finish());
    }
}

#[test]
fn a_next_page_on_either_list_is_refused() {
    let link = r#"</api/semantics/experimental/namespaces?p=1>; rel="next""#;
    let namespace_page = marketplace(vec![Scripted::ok(&json!([])).with_header("Link", link)]);
    let refused = read(&namespace_page, 0x0001_0000).err();
    assert!(matches!(refused, Some(ReadError::SemanticConceptsPaged)), "{refused:?}");
    drop(namespace_page.finish());
    let concept_page = marketplace(vec![namespaces(), Scripted::ok(&json!([])).with_header("Link", link)]);
    let refused = read(&concept_page, 0x0001_0000).err();
    assert!(matches!(refused, Some(ReadError::SemanticConceptsPaged)), "{refused:?}");
    drop(concept_page.finish());
}

#[test]
fn a_document_that_is_not_a_list_is_refused() {
    let object = marketplace(vec![Scripted::ok(&json!({"namespace": "finance"}))]);
    let refused = read(&object, 0x0001_0000).err();
    assert!(
        matches!(refused, Some(ReadError::Document("semantic namespace list"))),
        "{refused:?}"
    );
    drop(object.finish());
    let concepts = marketplace(vec![namespaces(), Scripted::ok(&json!({"id": "mrr"}))]);
    let refused = read(&concepts, 0x0001_0000).err();
    assert!(
        matches!(refused, Some(ReadError::Document("semantic concept list"))),
        "{refused:?}"
    );
    drop(concepts.finish());
}

#[test]
fn a_concept_list_over_the_byte_cap_is_refused() {
    let padded = json!([{"id": "mrr", "description": "x".repeat(4096)}]);
    let server = marketplace(vec![namespaces(), Scripted::ok(&padded)]);
    let refused = read(&server, 1024).err();
    assert!(matches!(refused, Some(ReadError::Bytes)), "{refused:?}");
    drop(server.finish());
}

#[test]
fn more_concepts_than_the_budget_are_refused() {
    let many: Vec<_> = (0..=crate::concept::MAX_CONCEPTS)
        .map(|n| json!({"id": format!("c{n}")}))
        .collect();
    let server = marketplace(vec![namespaces(), Scripted::ok(&json!(many))]);
    let refused = read(&server, 64 * 1024 * 1024).err();
    assert!(matches!(refused, Some(ReadError::ConceptBudget)), "{refused:?}");
    drop(server.finish());
}

#[test]
fn more_namespaces_than_the_budget_are_refused() {
    let many: Vec<_> = (0..=crate::concept::MAX_NAMESPACES)
        .map(|n| json!({"namespace": format!("n{n}")}))
        .collect();
    let server = marketplace(vec![Scripted::ok(&json!(many))]);
    let refused = read(&server, 0x0010_0000).err();
    assert!(matches!(refused, Some(ReadError::ConceptBudget)), "{refused:?}");
    assert_eq!(server.finish().len(), 3, "no concept list was requested");
}

#[test]
fn a_repeated_concept_or_namespace_is_skipped_and_resolves_nothing() {
    let twice = marketplace(vec![
        namespaces(),
        Scripted::ok(&json!([concept("mrr"), concept("arr"), concept("mrr")])),
    ]);
    let snapshot = read(&twice, 0x0001_0000).expect("a repeated concept does not refuse the read");
    let concepts = snapshot.concepts().expect("asked for");
    assert_eq!(concepts.len(), 1, "neither copy of the repeated concept stays");
    assert!(concepts.resolve(&format!("{BASE}finance/mrr")).is_none());
    assert!(concepts.resolve(&format!("{BASE}finance/arr")).is_some());
    assert_eq!(snapshot.skipped().counts().get("repeated_concept"), Some(&1));
    drop(twice.finish());
    let namespaces_twice = marketplace(vec![
        Scripted::ok(&json!([{"namespace": "a"}, {"namespace": "a"}, {"namespace": "b"}])),
        Scripted::ok(&json!([concept("kept")])),
    ]);
    let snapshot = read(&namespaces_twice, 0x0001_0000).expect("a repeated namespace does not refuse the read");
    let concepts = snapshot.concepts().expect("asked for");
    assert_eq!(concepts.len(), 1, "only the namespace listed once is read");
    assert!(concepts.resolve(&format!("{BASE}b/kept")).is_some());
    assert_eq!(snapshot.skipped().counts().get("repeated_concept_namespace"), Some(&2));
    assert_eq!(
        namespaces_twice.finish().len(),
        4,
        "a repeated namespace's concepts are not requested"
    );
}

#[test]
fn an_invalid_concept_or_namespace_is_skipped() {
    let server = marketplace(vec![
        Scripted::ok(&json!([{"namespace": "a/b"}, {"namespace": "ok"}])),
        Scripted::ok(&json!([concept("fine"), {"id": ""}, {"id": "line\nbreak"}])),
    ]);
    let snapshot = read(&server, 0x0001_0000).expect("invalid entries do not refuse the read");
    assert_eq!(snapshot.concepts().map(Concepts::len), Some(1));
    assert_eq!(snapshot.skipped().counts().get("invalid_concept_namespace"), Some(&1));
    assert_eq!(snapshot.skipped().counts().get("invalid_concept"), Some(&2));
    drop(server.finish());
}

#[test]
fn exactly_the_namespace_and_concept_budgets_are_accepted() {
    let many: Vec<_> = (0..crate::concept::MAX_NAMESPACES)
        .map(|n| json!({"namespace": format!("n{n}")}))
        .collect();
    let mut answers = vec![Scripted::ok(&json!(many))];
    answers.extend(std::iter::repeat_with(|| Scripted::ok(&json!([]))).take(crate::concept::MAX_NAMESPACES));
    let at_namespaces = marketplace(answers);
    let snapshot = read(&at_namespaces, 0x0010_0000).expect("256 namespaces are read");
    assert_eq!(snapshot.concepts().map(Concepts::len), Some(0));
    assert_eq!(at_namespaces.finish().len(), 2 + 1 + crate::concept::MAX_NAMESPACES);

    let listed: Vec<_> = (0..crate::concept::MAX_CONCEPTS)
        .map(|n| json!({"id": format!("c{n}")}))
        .collect();
    let at_concepts = marketplace(vec![namespaces(), Scripted::ok(&json!(listed))]);
    let snapshot = read(&at_concepts, 64 * 1024 * 1024).expect("20000 concepts are read");
    assert_eq!(snapshot.concepts().map(Concepts::len), Some(crate::concept::MAX_CONCEPTS));
    drop(at_concepts.finish());
}
