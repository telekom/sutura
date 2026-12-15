//! Concept text is searched through the shared loaded-snapshot search and nowhere else, so it
//! reaches exactly the models a caller can already see.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use sutura_catalog_local::search_loaded;
use sutura_domain::catalog::{AudienceGrant, CatalogSearchFilter, CatalogSearchPage, CatalogSearchRequest, Model};
use sutura_domain::model::AudienceId;
use sutura_domain::warehouse::deadline::{Budget, Deadline};

use super::concepts::{catalog_over, listed, postgres, serve};
use super::*;

fn finance() -> Audience {
    Audience::Restricted(
        AudienceGrant::parse(BTreeSet::from([AudienceId::parse("finance").expect("an audience id")])).expect("one id grants"),
    )
}

fn two_models() -> Value {
    let mut linked = super::concepts::contract(&postgres());
    linked["schema"].as_array_mut().expect("schemas").push(json!({
        "name": "payments",
        "description": "Settled payments",
        "properties": [{"name": "id", "physicalType": "integer"}]
    }));
    linked
}

fn loaded(read_concepts: bool) -> Vec<Model> {
    let server = serve(&two_models(), if read_concepts { listed() } else { Vec::new() });
    let bundle = catalog_over(&server, read_concepts, true, finance()).load().expect("loads");
    drop(server.finish());
    bundle.definitions().models().values().cloned().collect()
}

fn search(models: &[Model], query: &str, granted: &[&str]) -> CatalogSearchPage {
    let granted: BTreeSet<AudienceId> = granted
        .iter()
        .map(|id| AudienceId::parse(id).expect("an audience id"))
        .collect();
    let visible = models
        .iter()
        .filter(|model| model.audience().is_none_or(|audience| audience.visible_to(&granted)))
        .map(|model| model.name().clone())
        .collect();
    let request = CatalogSearchRequest::new(Some(query.to_owned()), CatalogSearchFilter::default(), 10, None, visible)
        .expect("a valid search");
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(5)).expect("a budget"));
    search_loaded(models, &request, deadline).expect("the loaded snapshot answers")
}

fn names(page: &CatalogSearchPage) -> Vec<&str> {
    page.hits().iter().map(|hit| hit.name().as_str()).collect()
}

#[test]
fn a_concept_word_finds_the_model_it_is_linked_to() {
    let models = loaded(true);
    // A contract-level link reaches every model of that contract; a schema-level link only its own.
    for query in ["recurring revenue", "MRR", "subscription income", "subscription", "higher"] {
        let page = search(&models, query, &["finance"]);
        let mut found = names(&page);
        found.sort_unstable();
        assert_eq!(found, ["orders", "payments"], "{query:?}");
    }
    for query in ["paying", "Invoice"] {
        assert_eq!(names(&search(&models, query, &["finance"])), ["orders"], "{query:?}");
    }
    assert_eq!(names(&search(&models, "settled", &["finance"])), ["payments"]);
}

#[test]
fn without_the_read_a_concept_word_finds_nothing() {
    let models = loaded(false);
    assert_eq!(search(&models, "recurring revenue", &["finance"]).hits().len(), 0);
}

#[test]
fn a_concept_never_reveals_a_model_the_caller_cannot_see() {
    let models = loaded(true);
    for query in ["recurring revenue", "MRR", "paying", "Invoice", "orders"] {
        let page = search(&models, query, &[]);
        assert!(page.hits().is_empty(), "{query:?}: {:?}", names(&page));
        assert!(page.facets().subtypes().is_empty(), "{query:?} leaked a count");
        assert!(page.facets().platforms().is_empty(), "{query:?} leaked a platform count");
        assert!(page.facets().has().is_empty(), "{query:?} leaked a presence count");
        assert!(page.complete());
    }
}

#[test]
fn a_concept_reveals_only_the_visible_model_of_two() {
    let everything = loaded(true);
    let open_payments = |models: Vec<Model>| -> Vec<Model> {
        models
            .into_iter()
            .map(|model| {
                if model.name().as_str() == "payments" {
                    model.with_audience(Audience::Open)
                } else {
                    model
                }
            })
            .collect()
    };
    let mixed = open_payments(everything);
    let visible_only: Vec<Model> = mixed
        .iter()
        .filter(|model| model.name().as_str() == "payments")
        .cloned()
        .collect();
    // The contract-level concept is linked to both models, so only the audience can tell them apart.
    for query in ["recurring revenue", "MRR"] {
        let page = search(&mixed, query, &[]);
        assert_eq!(names(&page), ["payments"], "{query:?}");
        assert_eq!(page.facets(), search(&visible_only, query, &[]).facets(), "{query:?}");
        assert_eq!(names(&search(&mixed, query, &["finance"])).len(), 2, "{query:?}");
    }
    // The schema-level concept is linked to the hidden model alone: no hit and no count.
    for query in ["paying", "Invoice"] {
        let page = search(&mixed, query, &[]);
        assert!(page.hits().is_empty(), "{query:?}: {:?}", names(&page));
        assert_eq!(
            page.facets(),
            search(&visible_only, "nothing_matches_this", &[]).facets(),
            "{query:?}"
        );
    }
}

#[test]
fn the_formula_and_classification_are_not_searchable() {
    let models = loaded(true);
    for query in ["never_compiled_formula", "SUM", "restricted", "classification", "formula"] {
        assert!(search(&models, query, &["finance"]).hits().is_empty(), "{query:?}");
    }
}
