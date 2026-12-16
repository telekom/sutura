use std::fmt::Write as _;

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

const BASE: &str = "https://host.example/acme/semantics/";

fn base() -> ConceptLinkBase {
    ConceptLinkBase::parse(BASE).expect("a link base")
}

fn located(url: &str) -> Option<(String, String)> {
    base()
        .locate(url)
        .map(|(namespace, id)| (namespace.into_owned(), id.into_owned()))
}

fn encoded(raw: &str) -> String {
    raw.bytes().fold(String::new(), |mut out, byte| {
        write!(out, "%{byte:02X}").expect("a string write");
        out
    })
}

#[test]
fn a_link_beneath_the_base_names_its_namespace_and_concept() {
    for (tail, expected) in [
        ("finance/mrr", Some(("finance", "mrr"))),
        ("finance/mrr/", Some(("finance", "mrr"))),
        ("finance/mrr?x=1#frag", Some(("finance", "mrr"))),
        ("a%20b/mrr", Some(("a b", "mrr"))),
        ("finance/a%2541", Some(("finance", "a%41"))),
        ("finance/m%C3%A9", Some(("finance", "m\u{e9}"))),
        ("finance/%2E%2E", None),
        ("finance/..", None),
        ("../mrr", None),
        ("finance/m%2Fx", None),
        ("finance/%zz", None),
        ("finance/%E9", None),
        ("finance/%", None),
        ("finance/mrr/extra", None),
        ("/mrr", None),
        ("finance/", None),
        ("finance", None),
        ("", None),
    ] {
        assert_eq!(
            located(&format!("{BASE}{tail}"))
                .as_ref()
                .map(|(namespace, id)| (namespace.as_str(), id.as_str())),
            expected,
            "{tail:?}"
        );
    }
    for url in [
        "finance/mrr",
        "/semantics/finance/mrr",
        "https://host.example/other/finance/mrr",
        "",
    ] {
        assert_eq!(located(url), None, "{url:?}");
    }
}

#[test]
fn a_link_base_is_an_https_semantics_prefix() {
    for good in [
        BASE,
        "  https://host.example/acme/semantics/  ",
        "https://host.example/semantics/",
        "http://127.0.0.1:8080/acme/semantics/",
        "http://[::1]/acme/semantics/",
    ] {
        assert!(ConceptLinkBase::parse(good).is_ok(), "{good:?}");
    }
    for (bad, why) in [
        ("", InvalidLinkBase::Scheme),
        ("host.example/acme/semantics/", InvalidLinkBase::Scheme),
        ("ftp://host.example/acme/semantics/", InvalidLinkBase::Scheme),
        ("http://host.example/acme/semantics/", InvalidLinkBase::Scheme),
        ("http://localhost/acme/semantics/", InvalidLinkBase::Scheme),
        ("https://host.example/acme/semantics/?x=1", InvalidLinkBase::Parts),
        ("https://host.example/acme/semantics/#x", InvalidLinkBase::Parts),
        ("https://user@host.example/acme/semantics/", InvalidLinkBase::Parts),
        ("https://host.example/acme/semantics", InvalidLinkBase::Path),
        ("https://host.example/acme/", InvalidLinkBase::Path),
        ("https://host.example", InvalidLinkBase::Path),
        ("https://host.example/a/../semantics/", InvalidLinkBase::Path),
    ] {
        assert_eq!(ConceptLinkBase::parse(bad), Err(why), "{bad:?}");
    }
}

#[test]
fn a_link_under_another_organisation_or_host_resolves_nothing() {
    let mut concepts = Concepts::new(base());
    concepts.insert("finance", concept("mrr", None)).expect("inserted");
    let own = format!("{BASE}finance/mrr");
    assert!(concepts.resolve(&own).is_some());
    for foreign in [
        "https://host.example/other/semantics/finance/mrr",
        "https://other.example/acme/semantics/finance/mrr",
        "https://host.example.evil.example/acme/semantics/finance/mrr",
        "http://host.example/acme/semantics/finance/mrr",
        "https://HOST.example/acme/semantics/finance/mrr",
        "https://host.example/acme/semantic/finance/mrr",
        "https://host.example/acme/semantics/../other/semantics/finance/mrr",
        "https://host.example/acme/semantics/finance/mrr/../mrr",
        "https://host.example/semantics/finance/mrr",
        "/semantics/finance/mrr",
        "finance/mrr",
    ] {
        assert!(concepts.resolve(foreign).is_none(), "{foreign:?}");
    }
}

#[test]
fn a_listed_concept_iri_resolves_even_outside_the_base() {
    let iri = "https://other.example/o/semantics/finance/mrr";
    let mut concepts = Concepts::new(base());
    concepts.insert("finance", concept("mrr", Some(iri))).expect("inserted");
    concepts.insert("finance", concept("arr", None)).expect("inserted");
    assert_eq!(
        concepts.resolve(iri).map(|(namespace, found)| (namespace, found.id())),
        Some(("finance", "mrr"))
    );
    assert!(concepts.resolve("https://other.example/o/semantics/finance/arr").is_none());
}

#[test]
fn urls_built_from_the_base_a_namespace_and_an_id_resolve() {
    let plain: Vec<char> = "abcfrXYZ019_-.~:@+ \u{e9}".chars().collect();
    let any: Vec<char> = "abfr019%?#=&;,!*'()$ .~\u{e9}\u{202e}".chars().collect();
    let mut random = Lcg(7);
    for round in 0..2000usize {
        let alphabet = if round.is_multiple_of(2) { &plain } else { &any };
        let (namespace, id) = (random.text(alphabet, 10), random.text(alphabet, 10));
        if [&namespace, &id].iter().any(|part| matches!(part.as_str(), "." | "..")) {
            continue;
        }
        let url = if round.is_multiple_of(2) {
            format!("{BASE}{namespace}/{id}")
        } else {
            format!("{BASE}{}/{}", encoded(&namespace), encoded(&id))
        };
        let mut concepts = Concepts::new(base());
        concepts.insert(&namespace, concept(&id, None)).expect("inserted");
        assert_eq!(
            concepts
                .resolve(&url)
                .map(|(found_namespace, found)| (found_namespace, found.id())),
            Some((namespace.as_str(), id.as_str())),
            "{url:?}"
        );
    }
}

#[test]
fn a_url_that_leaves_the_base_never_resolves() {
    let alphabet: Vec<char> = "abcfrXYZ019_-.~:@+".chars().collect();
    let mut random = Lcg(11);
    for _ in 0..2000 {
        let (namespace, id) = (random.text(&alphabet, 8), random.text(&alphabet, 8));
        if [&namespace, &id].iter().any(|part| matches!(part.as_str(), "." | "..")) {
            continue;
        }
        let mut concepts = Concepts::new(base());
        concepts.insert(&namespace, concept(&id, None)).expect("inserted");
        let url = format!("{BASE}{namespace}/{id}");
        assert!(concepts.resolve(&url).is_some(), "{url:?}");
        let mut chars: Vec<char> = url.chars().collect();
        let at = random.below(BASE.len());
        let original = chars[at];
        chars[at] = if original == 'z' { 'y' } else { 'z' };
        let mutated: String = chars.into_iter().collect();
        assert!(concepts.resolve(&mutated).is_none(), "{mutated:?}");
    }
}

#[test]
fn arbitrary_text_never_panics_and_never_resolves_outside_the_base_or_the_iri() {
    const NAMESPACES: [&str; 6] = ["finance", "other", "..", "%2e%2e", "", "fin%61nce"];
    const IDS: [&str; 6] = ["mrr", "other", "%6Drr", "a%2Fb", ".", "mrr/x"];
    const SUFFIXES: [&str; 6] = ["", "/", "?q=1", "#f", "/x", "%"];
    const NOISE: [&str; 8] = ["finance", "mrr", "/", "%2F", "..", "?", "#", "semantics/"];
    fn pick<'a>(random: &mut Lcg, items: &[&'a str]) -> &'a str {
        items[random.below(items.len())]
    }
    let mut concepts = Concepts::new(base());
    concepts
        .insert("finance", concept("mrr", Some("urn:concept:mrr")))
        .expect("inserted");
    let mut random = Lcg(23);
    let mut resolved = 0;
    for round in 0..5000usize {
        let url = if round.is_multiple_of(3) {
            {
                let length = random.below(8) + 1;
                std::iter::repeat_with(|| pick(&mut random, &NOISE)).take(length).collect()
            }
        } else {
            format!(
                "{BASE}{}/{}{}",
                pick(&mut random, &NAMESPACES),
                pick(&mut random, &IDS),
                pick(&mut random, &SUFFIXES)
            )
        };
        if let Some((namespace, found)) = concepts.resolve(&url) {
            resolved += 1;
            assert_eq!((namespace, found.id()), ("finance", "mrr"), "{url:?}");
            assert!(url.starts_with(BASE), "{url:?}");
        }
    }
    assert!(resolved > 100, "the generator reached only {resolved} resolvable urls");
    assert!(concepts.resolve("urn:concept:mrr").is_some());
    assert!(concepts.resolve(&format!("{BASE}finance/other")).is_none());
    assert!(concepts.resolve(&format!("{BASE}other/mrr")).is_none());
}

#[test]
fn a_link_resolves_by_namespace_and_id_beneath_the_base_or_by_iri() {
    let mut concepts = Concepts::new(base());
    concepts
        .insert("finance", concept("mrr", Some("urn:concept:mrr")))
        .expect("inserted");
    for url in [format!("{BASE}finance/mrr"), String::from("urn:concept:mrr")] {
        assert_eq!(
            concepts.resolve(&url).map(|(namespace, found)| (namespace, found.id())),
            Some(("finance", "mrr"))
        );
    }
}

#[test]
fn a_repeated_concept_is_withdrawn_with_its_iri_and_an_unsafe_id_is_refused() {
    let mut concepts = Concepts::new(base());
    concepts.insert("finance", concept("mrr", Some("urn:a"))).expect("inserted");
    assert!(concepts.resolve("urn:a").is_some());
    assert_eq!(concepts.insert("finance", concept("mrr", None)), Err(ConceptError::Repeated));
    assert!(concepts.resolve("urn:a").is_none(), "no copy of a repeated concept resolves");
    assert_eq!(concepts.insert("finance", concept("mrr", None)), Err(ConceptError::Repeated));
    concepts.insert("finance", concept("arr", None)).expect("inserted");
    assert_eq!(concepts.insert("sales", concept("", None)), Err(ConceptError::Id));
    assert_eq!(concepts.insert("sales", concept("a\nb", None)), Err(ConceptError::Id));
    assert_eq!(concepts.len(), 1);
}

#[test]
fn an_iri_two_concepts_share_resolves_neither_and_is_counted_once() {
    let mut concepts = Concepts::new(base());
    concepts.insert("finance", concept("mrr", Some("urn:a"))).expect("inserted");
    assert_eq!(concepts.ambiguous_iris(), 0);
    assert!(concepts.resolve("urn:a").is_some());
    concepts.insert("sales", concept("other", Some("urn:a"))).expect("kept");
    concepts.insert("sales", concept("third", Some("urn:a"))).expect("kept");
    assert_eq!(concepts.ambiguous_iris(), 1);
    assert_eq!(concepts.len(), 3);
    assert!(concepts.resolve("urn:a").is_none());
    assert!(concepts.resolve(&format!("{BASE}finance/mrr")).is_some());
    assert!(concepts.resolve(&format!("{BASE}sales/other")).is_some());
}

#[test]
fn only_a_semantics_definition_is_a_concept_link() {
    let definition = |kind: &str| -> Definition {
        serde_json::from_value(json!({"type": kind, "url": "https://h.example/semantics/a/b"})).expect("a definition")
    };
    assert!(definition("semantics").concept_url().is_some());
    assert!(definition("businessDefinition").concept_url().is_none());
}
