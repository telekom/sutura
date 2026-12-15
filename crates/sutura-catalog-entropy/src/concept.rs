//! Entropy semantic concepts: the documents the experimental semantics API lists, and the contract
//! links that resolve to them.
//!
//! **Metadata only.** A concept is read for its prose, tags and glossary names. Its `formula` and
//! `classification` are not declared here and so never deserialized: nothing in this crate can
//! compile the one or let the other change who sees a model.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

/// The most namespaces one load reads.
pub const MAX_NAMESPACES: usize = 256;
/// The most concepts one load reads across every namespace.
pub const MAX_CONCEPTS: usize = 20_000;
/// The most links read from one contract, schema or property; the rest are counted and ignored.
pub const MAX_LINKS_PER_LEVEL: usize = 8;

const LINK_TYPE: &str = "semantics";
const LINK_COLLECTION: &str = "semantics";

/// One concept as the marketplace lists it.
#[derive(Debug, Deserialize)]
pub struct Concept {
    id: String,
    name: Option<String>,
    kind: Option<String>,
    description: Option<String>,
    iri: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    ai_context: Option<Value>,
    unit: Option<String>,
    better_when: Option<String>,
    business_name: Option<String>,
}

impl Concept {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
    pub fn kind(&self) -> Option<&str> {
        self.kind.as_deref()
    }
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
    pub fn tags(&self) -> &[String] {
        &self.tags
    }
    pub const fn ai_context(&self) -> Option<&Value> {
        self.ai_context.as_ref()
    }
    pub fn unit(&self) -> Option<&str> {
        self.unit.as_deref()
    }
    pub fn better_when(&self) -> Option<&str> {
        self.better_when.as_deref()
    }
    pub fn business_name(&self) -> Option<&str> {
        self.business_name.as_deref()
    }
}

/// Why a concept list cannot be taken as it is.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ConceptError {
    #[error("Entropy returned a concept with an empty or unsafe ID")]
    Id,
    #[error("Entropy returned the same concept twice")]
    Repeated,
    #[error("Entropy returned one IRI for two concepts")]
    RepeatedIri,
}

type ConceptKey = (String, String);
type ByNamespace = BTreeMap<String, BTreeMap<String, Concept>>;

/// Every concept the load read, by namespace and ID, and by IRI.
#[derive(Debug, Default)]
pub struct Concepts {
    by_key: ByNamespace,
    by_iri: BTreeMap<String, ConceptKey>,
    total: usize,
}

impl Concepts {
    pub const fn len(&self) -> usize {
        self.total
    }

    pub const fn is_empty(&self) -> bool {
        self.total == 0
    }

    pub fn insert(&mut self, namespace: &str, concept: Concept) -> Result<(), ConceptError> {
        if concept.id.is_empty() || concept.id.chars().any(char::is_control) {
            return Err(ConceptError::Id);
        }
        if let Some(iri) = concept.iri.as_deref().filter(|iri| !iri.is_empty()) {
            if self.by_iri.contains_key(iri) {
                return Err(ConceptError::RepeatedIri);
            }
            self.by_iri.insert(iri.to_owned(), (namespace.to_owned(), concept.id.clone()));
        }
        let in_namespace = self.by_key.entry(namespace.to_owned()).or_default();
        if in_namespace.contains_key(&concept.id) {
            return Err(ConceptError::Repeated);
        }
        in_namespace.insert(concept.id.clone(), concept);
        self.total += 1;
        Ok(())
    }

    /// The concept a link URL names: its concept IRI, else `.../semantics/<namespace>/<id>`.
    pub fn resolve(&self, url: &str) -> Option<(&str, &Concept)> {
        let (namespace, id) = self
            .by_iri
            .get(url)
            .map(|(namespace, id)| (namespace.as_str(), id.as_str()))
            .or_else(|| parse_link(url))?;
        let (namespace, concepts) = self.by_key.get_key_value(namespace)?;
        Some((namespace.as_str(), concepts.get(id)?))
    }
}

/// The namespace and concept ID in `<anything>/semantics/<namespace>/<id>`. A query or fragment
/// and a trailing slash are ignored. Nothing is decoded: an encoded segment names no concept.
pub fn parse_link(url: &str) -> Option<(&str, &str)> {
    let path = url.split(['?', '#']).next()?.trim_end_matches('/');
    let mut segments = path.rsplit('/');
    let (id, namespace, collection) = (segments.next()?, segments.next()?, segments.next()?);
    (collection == LINK_COLLECTION && !id.is_empty() && !namespace.is_empty()).then_some((namespace, id))
}

/// One `authoritativeDefinitions` entry on a contract, schema or property.
#[derive(Debug, Deserialize)]
pub struct Definition {
    #[serde(rename = "type")]
    kind: Option<String>,
    url: Option<String>,
}

impl Definition {
    /// The URL of a link that points at a semantic concept; other definition types are not ours.
    pub fn concept_url(&self) -> Option<&str> {
        (self.kind.as_deref() == Some(LINK_TYPE)).then_some(())?;
        self.url.as_deref()
    }
}

#[cfg(test)]
mod tests;
