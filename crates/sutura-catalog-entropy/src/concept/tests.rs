use serde_json::json;

use super::*;

fn concept(id: &str, iri: Option<&str>) -> Concept {
    serde_json::from_value(json!({"id": id, "iri": iri, "formula": "SUM(never_read)", "classification": "restricted"}))
        .expect("a concept")
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, bound: usize) -> usize {
        let bound = u64::try_from(bound).expect("small");
        usize::try_from(self.next().rem_euclid(bound)).expect("small")
    }

    fn text(&mut self, alphabet: &[char], longest: usize) -> String {
        let length = self.below(longest) + 1;
        let mut out = String::new();
        for _ in 0..length {
            out.push(alphabet[self.below(alphabet.len())]);
        }
        out
    }
}

#[test]
fn a_link_names_its_namespace_and_concept_by_the_last_two_segments() {
    for (url, expected) in [
        ("https://host.example/semantics/finance/mrr", Some(("finance", "mrr"))),
        ("/semantics/finance/mrr/", Some(("finance", "mrr"))),
        ("a/b/semantics/finance/mrr?x=1#frag", Some(("finance", "mrr"))),
        ("finance/mrr", None),
        ("https://host.example/other/finance/mrr", None),
        ("https://host.example/semantics//mrr", None),
        ("https://host.example/semantics/finance/", None),
        ("", None),
    ] {
        assert_eq!(parse_link(url), expected, "{url:?}");
    }
}

#[test]
fn generated_namespace_and_id_pairs_round_trip_through_a_link() {
    let alphabet: Vec<char> = "abcXYZ019_-.~:@+ \u{e9}".chars().collect();
    let mut random = Lcg(11);
    for _ in 0..2000 {
        let (namespace, id) = (random.text(&alphabet, 12), random.text(&alphabet, 12));
        let url = format!("https://host.example/api/semantics/{namespace}/{id}");
        assert_eq!(parse_link(&url), Some((namespace.as_str(), id.as_str())), "{url:?}");
    }
}

#[test]
fn arbitrary_text_never_panics_and_never_resolves_outside_the_set() {
    let alphabet: Vec<char> = "/?#semantics:.%a b\u{0}\u{202e}\u{e9}".chars().collect();
    let mut concepts = Concepts::default();
    concepts
        .insert("finance", concept("mrr", Some("urn:concept:mrr")))
        .expect("inserted");
    let mut random = Lcg(23);
    for _ in 0..5000 {
        let url = random.text(&alphabet, 40);
        if let Some((namespace, found)) = concepts.resolve(&url) {
            assert_eq!((namespace, found.id()), ("finance", "mrr"), "{url:?}");
            assert!(url.contains("mrr"), "{url:?}");
        }
    }
    assert!(concepts.resolve("https://h.example/semantics/finance/other").is_none());
    assert!(concepts.resolve("https://h.example/semantics/other/mrr").is_none());
}

#[test]
fn a_link_resolves_by_namespace_and_id_or_by_iri() {
    let mut concepts = Concepts::default();
    concepts
        .insert("finance", concept("mrr", Some("urn:concept:mrr")))
        .expect("inserted");
    for url in ["https://h.example/semantics/finance/mrr", "urn:concept:mrr"] {
        assert_eq!(
            concepts.resolve(url).map(|(namespace, found)| (namespace, found.id())),
            Some(("finance", "mrr"))
        );
    }
}

#[test]
fn a_repeated_concept_or_iri_is_refused() {
    let mut concepts = Concepts::default();
    concepts.insert("finance", concept("mrr", Some("urn:a"))).expect("inserted");
    assert_eq!(concepts.insert("finance", concept("mrr", None)), Err(ConceptError::Repeated));
    assert_eq!(
        concepts.insert("sales", concept("other", Some("urn:a"))),
        Err(ConceptError::RepeatedIri)
    );
    assert_eq!(concepts.insert("sales", concept("", None)), Err(ConceptError::Id));
    assert_eq!(concepts.insert("sales", concept("a\nb", None)), Err(ConceptError::Id));
}

#[test]
fn only_a_semantics_definition_is_a_concept_link() {
    let definition = |kind: &str| -> Definition {
        serde_json::from_value(json!({"type": kind, "url": "https://h.example/semantics/a/b"})).expect("a definition")
    };
    assert!(definition("semantics").concept_url().is_some());
    assert!(definition("businessDefinition").concept_url().is_none());
}
