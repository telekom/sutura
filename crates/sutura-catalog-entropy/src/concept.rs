//! Entropy semantic concepts: the documents the experimental semantics API lists, and the contract
//! links that resolve to them.
//!
//! **Metadata only.** A concept is read for its prose, tags and glossary names. Its `formula` and
//! `classification` are not declared here and so never deserialized: nothing in this crate can
//! compile the one or let the other change who sees a model.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::Value;
use sutura_domain::source::host_is_loopback;
use ureq::http::Uri;

/// The most namespaces one load reads.
pub const MAX_NAMESPACES: usize = 256;
/// The most concepts one load reads across every namespace.
pub const MAX_CONCEPTS: usize = 20_000;
/// The most links read from one level - the contract root and a schema's own links together for a
/// model, a property's own for a field; the rest are counted and ignored.
pub const MAX_LINKS_PER_LEVEL: usize = 8;

const LINK_TYPE: &str = "semantics";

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
}

/// Why a `concept_link_base` cannot anchor concept links.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidLinkBase {
    #[error("the concept link base is not an https URL (http only on a loopback host)")]
    Scheme,
    #[error("the concept link base carries credentials, a query or a fragment")]
    Parts,
    #[error("the concept link base must end in `/semantics/`")]
    Path,
}

/// The marketplace's own concept link prefix, `https://<host>/<organization>/semantics/`.
///
/// A link resolves by namespace and ID only beneath it, so another organisation's or host's link
/// naming the same namespace and ID resolves nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConceptLinkBase(String);

impl ConceptLinkBase {
    pub fn parse(raw: &str) -> Result<Self, InvalidLinkBase> {
        let raw = raw.trim();
        let uri: Uri = raw
            .parse()
            .map_err(|_cause: ureq::http::uri::InvalidUri| InvalidLinkBase::Scheme)?;
        let host = uri.host().unwrap_or_default();
        match uri.scheme_str() {
            Some("https") => {}
            Some("http") if host_is_loopback(host.trim_start_matches('[').trim_end_matches(']')) => {}
            _ => return Err(InvalidLinkBase::Scheme),
        }
        let authority = uri.authority().map_or("", |authority| authority.as_str());
        if raw.contains(['#', '?']) || authority.contains('@') {
            return Err(InvalidLinkBase::Parts);
        }
        let path = uri.path();
        let dotted = path.split('/').any(|segment| matches!(segment, "." | ".."));
        if !path.ends_with("/semantics/") || dotted {
            return Err(InvalidLinkBase::Path);
        }
        Ok(Self(raw.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The namespace and concept ID of `url` when it sits beneath this base: exactly two non-empty
    /// segments, each percent-decoded once, neither `.` nor `..`. A query, a fragment and one trailing
    /// slash are ignored.
    pub fn locate<'a>(&self, url: &'a str) -> Option<Located<'a>> {
        let rest = url.strip_prefix(self.0.as_str())?;
        let rest = rest.split(['?', '#']).next()?;
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let (namespace, id) = rest.split_once('/')?;
        let (namespace, id) = (segment(namespace)?, segment(id)?);
        Some((namespace, id))
    }
}

/// A concept's namespace and ID, as a link spells them.
pub type Located<'a> = (Cow<'a, str>, Cow<'a, str>);

fn segment(raw: &str) -> Option<Cow<'_, str>> {
    let decoded = percent_decode(raw)?;
    (!decoded.is_empty() && !matches!(&*decoded, "." | "..") && !decoded.contains('/')).then_some(decoded)
}

/// One pass of `%XX` decoding. `None` for a malformed escape or bytes that are not UTF-8.
fn percent_decode(raw: &str) -> Option<Cow<'_, str>> {
    if !raw.contains('%') {
        return Some(Cow::Borrowed(raw));
    }
    let mut out = Vec::with_capacity(raw.len());
    let mut bytes = raw.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = hex(bytes.next()?)?;
            let low = hex(bytes.next()?)?;
            out.push((high << 4) | low);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok().map(Cow::Owned)
}

const fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

type ConceptKey = (String, String);
type ByNamespace = BTreeMap<String, BTreeMap<String, Concept>>;

/// An IRI that names one concept, or several: an IRI two concepts share resolves neither.
#[derive(Debug)]
enum IriOwner {
    One(ConceptKey),
    Ambiguous,
}

/// Every concept the load read, by namespace and ID, and by IRI.
#[derive(Debug)]
pub struct Concepts {
    base: ConceptLinkBase,
    by_key: ByNamespace,
    by_iri: BTreeMap<String, IriOwner>,
    ambiguous: usize,
    total: usize,
    /// Keys listed more than once. A repeated key resolves to none of its copies.
    withdrawn: BTreeSet<ConceptKey>,
}

impl Concepts {
    pub const fn new(base: ConceptLinkBase) -> Self {
        Self {
            base,
            by_key: BTreeMap::new(),
            by_iri: BTreeMap::new(),
            ambiguous: 0,
            total: 0,
            withdrawn: BTreeSet::new(),
        }
    }

    pub const fn len(&self) -> usize {
        self.total
    }

    pub const fn is_empty(&self) -> bool {
        self.total == 0
    }

    /// How many IRIs name more than one concept. None of them resolves.
    pub const fn ambiguous_iris(&self) -> usize {
        self.ambiguous
    }

    pub fn insert(&mut self, namespace: &str, concept: Concept) -> Result<(), ConceptError> {
        if concept.id.is_empty() || concept.id.chars().any(char::is_control) {
            return Err(ConceptError::Id);
        }
        let key = (namespace.to_owned(), concept.id.clone());
        if self.withdrawn.contains(&key) {
            return Err(ConceptError::Repeated);
        }
        if self
            .by_key
            .get(namespace)
            .is_some_and(|in_namespace| in_namespace.contains_key(&concept.id))
        {
            self.withdraw(key);
            return Err(ConceptError::Repeated);
        }
        if let Some(iri) = concept.iri.as_deref().filter(|iri| !iri.is_empty()) {
            match self.by_iri.get_mut(iri) {
                Some(owner @ IriOwner::One(_)) => {
                    *owner = IriOwner::Ambiguous;
                    self.ambiguous += 1;
                }
                Some(IriOwner::Ambiguous) => {}
                None => {
                    self.by_iri
                        .insert(iri.to_owned(), IriOwner::One((namespace.to_owned(), concept.id.clone())));
                }
            }
        }
        match self.by_key.get_mut(namespace) {
            Some(in_namespace) => {
                in_namespace.insert(concept.id.clone(), concept);
            }
            None => {
                self.by_key
                    .insert(namespace.to_owned(), BTreeMap::from([(concept.id.clone(), concept)]));
            }
        }
        self.total += 1;
        Ok(())
    }

    /// Removes a concept listed twice, with the IRI it alone owned, so that no copy resolves.
    fn withdraw(&mut self, key: ConceptKey) {
        let (namespace, id) = &key;
        if let Some(in_namespace) = self.by_key.get_mut(namespace)
            && let Some(removed) = in_namespace.remove(id)
        {
            self.total -= 1;
            if let Some(iri) = removed.iri.as_deref()
                && matches!(self.by_iri.get(iri), Some(IriOwner::One(owner)) if *owner == key)
            {
                self.by_iri.remove(iri);
            }
        }
        self.withdrawn.insert(key);
    }

    /// The concept a link URL names: a listed concept's exact IRI, else a URL beneath the link base
    /// holding `<namespace>/<id>`. Nothing else resolves, whatever its tail says.
    pub fn resolve(&self, url: &str) -> Option<(&str, &Concept)> {
        let (namespace, concepts, id) = match self.by_iri.get(url) {
            Some(IriOwner::One((namespace, id))) => (namespace.as_str(), self.by_key.get(namespace)?, Cow::Borrowed(id.as_str())),
            Some(IriOwner::Ambiguous) => return None,
            None => {
                let (namespace, id) = self.base.locate(url)?;
                let (namespace, concepts) = self.by_key.get_key_value(&*namespace)?;
                (namespace.as_str(), concepts, id)
            }
        };
        Some((namespace, concepts.get(&*id)?))
    }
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
