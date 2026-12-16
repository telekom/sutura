//! Bounded reads of products and contracts over the Entropy Data REST API.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use sutura_http_client::token::{BorrowedBearer, TokenSource, TokenUnavailable, UnusableToken};
use sutura_http_client::{Budget, Endpoint, ReadBounds, RotatingAgent};

use crate::concept::{Concept, ConceptError, ConceptLinkBase, Concepts, MAX_CONCEPTS, MAX_NAMESPACES};
use crate::document::{Contract, Product, SpecificationError};

type ContractMap = BTreeMap<String, Contract>;
type ProductIndex = BTreeMap<String, Product>;

/// A marketplace reader pinned to one origin.
#[derive(Debug)]
pub struct Reader {
    endpoint: Endpoint,
    agent: RotatingAgent,
    credential: TokenSource,
    bounds: ReadBounds,
    semantic_models: bool,
    semantic_concepts: Option<ConceptLinkBase>,
}

/// A product and contract snapshot. Contracts shared by ports are fetched once.
#[cfg_attr(test, derive(Debug))]
pub struct Snapshot {
    products: Vec<Product>,
    contracts: BTreeMap<String, Contract>,
    unreferenced_contracts: BTreeMap<String, Contract>,
    semantic_models: Vec<serde_json::Value>,
    concepts: Option<Concepts>,
}

impl Snapshot {
    pub fn products(&self) -> &[Product] {
        &self.products
    }
    pub const fn contracts(&self) -> &BTreeMap<String, Contract> {
        &self.contracts
    }

    pub const fn unreferenced_contracts(&self) -> &BTreeMap<String, Contract> {
        &self.unreferenced_contracts
    }

    /// The Ossie documents the marketplace listed, unread beyond being JSON. Empty unless the reader
    /// was asked for them.
    pub fn semantic_models(&self) -> &[serde_json::Value] {
        &self.semantic_models
    }

    /// The semantic concepts the marketplace listed. `None` unless the reader was asked for them,
    /// which is different from an empty set: only `Some` makes a contract link count as unresolved.
    pub const fn concepts(&self) -> Option<&Concepts> {
        self.concepts.as_ref()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("Entropy client credentials were refused")]
    Credentials(#[source] TokenUnavailable),
    #[error("Entropy credential is not usable as a bearer token")]
    Bearer(#[from] UnusableToken),
    #[error("Entropy catalog read exceeded its deadline")]
    Deadline,
    #[error("Entropy catalog read exceeded its response byte budget")]
    Bytes,
    #[error("Entropy catalog read exceeded its entity budget")]
    Entities,
    #[error("Entropy returned a repeated product ID")]
    RepeatedProduct,
    #[error("Entropy advertised another page of semantic models, which this reader does not follow")]
    SemanticModelsPaged,
    #[error("Entropy advertised another page of semantic concepts, which this reader does not follow")]
    SemanticConceptsPaged,
    #[error("Entropy semantic concepts exceed the namespace or concept budget")]
    ConceptBudget,
    #[error("Entropy returned the same semantic namespace twice")]
    RepeatedNamespace,
    #[error("Entropy returned an invalid semantic concept")]
    Concept(#[from] ConceptError),
    #[error("Entropy returned an invalid resource ID")]
    InvalidId,
    #[error("Entropy request could not be completed")]
    Request,
    #[error("Entropy refused the request (HTTP {0})")]
    Status(u16),
    #[error(transparent)]
    Specification(#[from] SpecificationError),
    #[error("Entropy returned an invalid {0} document")]
    Document(&'static str),
}

#[derive(Deserialize)]
struct Namespace {
    namespace: String,
}

struct Read<'a> {
    reader: &'a Reader,
    budget: Budget,
    remaining_bytes: u64,
    bearer: BorrowedBearer<'a>,
}

type Response<T> = Result<(T, bool), ReadError>;

impl Reader {
    pub const fn new(endpoint: Endpoint, agent: RotatingAgent, credential: TokenSource, bounds: ReadBounds) -> Self {
        Self {
            endpoint,
            agent,
            credential,
            bounds,
            semantic_models: false,
            semantic_concepts: None,
        }
    }

    /// Also reads the Ossie semantic models. A non-success answer then refuses the snapshot.
    #[must_use]
    pub const fn with_semantic_models(mut self, read: bool) -> Self {
        self.semantic_models = read;
        self
    }

    /// Also reads the semantic namespaces and their concepts, as descriptive metadata only. A
    /// non-success answer, a next page or a list over budget then refuses the snapshot. A contract
    /// link resolves to a concept only beneath `base`.
    #[must_use]
    pub fn with_semantic_concepts(mut self, base: Option<ConceptLinkBase>) -> Self {
        self.semantic_concepts = base;
        self
    }

    /// Reads the paged product index, full product details and referenced contracts.
    ///
    /// The deadline starts before token acquisition. The byte limit applies to the combined
    /// successful response bodies. Entity caps bound the number of detail lookups.
    pub fn snapshot(&self) -> Result<Snapshot, ReadError> {
        let budget = Budget::opened(self.bounds.timeout());
        let issued = self.credential.bearer(budget).map_err(ReadError::Credentials)?;
        let mut read = Read {
            reader: self,
            budget,
            remaining_bytes: self.bounds.max_response_bytes(),
            bearer: BorrowedBearer::of(issued.secret())?,
        };
        let index = read.product_index()?;
        let mut indexed = read.contract_index()?;
        let mut products = Vec::with_capacity(index.len());
        let mut contracts = BTreeMap::new();
        for (id, listed) in index {
            let product = if listed.carries_specification() {
                listed
            } else {
                let path = id_path("/api/dataproducts", &id)?;
                let (product, _): (Product, _) = read.get(&path, "product")?;
                product
            };
            product.check_specification()?;
            if product.id() != id {
                return Err(ReadError::Document("product ID"));
            }
            for contract_id in product.output_ports().iter().filter_map(|port| port.contract_id()) {
                if !contracts.contains_key(contract_id) {
                    if contracts.len() >= sutura_http_client::DEFAULT_MAX_ENTITIES {
                        return Err(ReadError::Entities);
                    }
                    let contract = match indexed.remove(contract_id) {
                        Some(listed) if listed.carries_specification() => listed,
                        _ => {
                            let path = id_path("/api/datacontracts", contract_id)?;
                            let (contract, _): (Contract, _) = read.get(&path, "contract")?;
                            contract
                        }
                    };
                    contract.check_specification()?;
                    if contract.id() != Some(contract_id) {
                        return Err(ReadError::Document("contract ID"));
                    }
                    contracts.insert(contract_id.to_owned(), contract);
                }
            }
            products.push(product);
        }
        for contract in indexed.values() {
            contract.check_specification()?;
        }
        let unreferenced_contracts = indexed;
        let semantic_models = if self.semantic_models {
            read.semantic_models()?
        } else {
            Vec::new()
        };
        let concepts = match &self.semantic_concepts {
            Some(base) => Some(read.concepts(base.clone())?),
            None => None,
        };
        Ok(Snapshot {
            products,
            contracts,
            unreferenced_contracts,
            semantic_models,
            concepts,
        })
    }
}

impl Read<'_> {
    /// Every listed product, by ID. The list is read once and its entries stand in for a product's own
    /// document when they carry its specification; a bare entry is fetched by ID as before.
    fn product_index(&mut self) -> Result<ProductIndex, ReadError> {
        let mut index = BTreeMap::new();
        for page in 0..sutura_http_client::DEFAULT_MAX_ENTITIES {
            let (entries, next): (Vec<Product>, _) = self.get(&format!("/api/dataproducts?p={page}"), "product index")?;
            if next && entries.is_empty() {
                return Err(ReadError::Document("product pagination"));
            }
            for entry in entries {
                if index.len() >= sutura_http_client::DEFAULT_MAX_ENTITIES {
                    return Err(ReadError::Entities);
                }
                validate_id(entry.id())?;
                if index.insert(entry.id().to_owned(), entry).is_some() {
                    return Err(ReadError::RepeatedProduct);
                }
            }
            if !next {
                return Ok(index);
            }
        }
        Err(ReadError::Entities)
    }

    /// Every listed contract, by ID: the first entry of a repeated ID stands.
    fn contract_index(&mut self) -> Result<ContractMap, ReadError> {
        let mut contracts = BTreeMap::new();
        for page in 0..sutura_http_client::DEFAULT_MAX_ENTITIES {
            let (entries, next): (Vec<Contract>, _) = self.get(&format!("/api/datacontracts?p={page}"), "contract index")?;
            if next && entries.is_empty() {
                return Err(ReadError::Document("contract pagination"));
            }
            for contract in entries {
                let id = contract.id().ok_or(ReadError::Document("contract ID"))?.to_owned();
                validate_id(&id)?;
                if contracts.contains_key(&id) {
                    continue;
                }
                if contracts.len() >= sutura_http_client::DEFAULT_MAX_ENTITIES {
                    return Err(ReadError::Entities);
                }
                contracts.insert(id, contract);
            }
            if !next {
                return Ok(contracts);
            }
        }
        Err(ReadError::Entities)
    }

    fn semantic_models(&mut self) -> Result<Vec<serde_json::Value>, ReadError> {
        let (documents, next): (Vec<serde_json::Value>, _) = self.get("/api/insights/semantic-models", "semantic model list")?;
        if next {
            return Err(ReadError::SemanticModelsPaged);
        }
        if documents.len() > sutura_http_client::DEFAULT_MAX_ENTITIES {
            return Err(ReadError::Entities);
        }
        Ok(documents)
    }

    fn concepts(&mut self, base: ConceptLinkBase) -> Result<Concepts, ReadError> {
        const ROOT: &str = "/api/semantics/experimental/namespaces";
        let (namespaces, next): (Vec<Namespace>, _) = self.get(ROOT, "semantic namespace list")?;
        if next {
            return Err(ReadError::SemanticConceptsPaged);
        }
        if namespaces.len() > MAX_NAMESPACES {
            return Err(ReadError::ConceptBudget);
        }
        let mut concepts = Concepts::new(base);
        let mut seen = BTreeSet::new();
        for Namespace { namespace } in &namespaces {
            if !seen.insert(namespace.as_str()) {
                return Err(ReadError::RepeatedNamespace);
            }
            let path = format!("{}/concepts", id_path(ROOT, namespace)?);
            let (listed, next): (Vec<Concept>, _) = self.get(&path, "semantic concept list")?;
            if next {
                return Err(ReadError::SemanticConceptsPaged);
            }
            for concept in listed {
                if concepts.len() >= MAX_CONCEPTS {
                    return Err(ReadError::ConceptBudget);
                }
                concepts.insert(namespace, concept)?;
            }
        }
        Ok(concepts)
    }

    fn get<T>(&mut self, path: &str, kind: &'static str) -> Response<T>
    where
        T: DeserializeOwned,
    {
        let left = self.budget.remaining().ok_or(ReadError::Deadline)?;
        let url = format!("{}{path}", self.reader.endpoint.as_str());
        let agent = self.reader.agent.current();
        let mut response = agent
            .get(url.as_str())
            .config()
            .timeout_global(Some(left))
            .max_redirects(0)
            .build()
            .header("authorization", self.bearer.header())
            .call()
            .map_err(|cause| match cause {
                ureq::Error::StatusCode(status) => ReadError::Status(status),
                ureq::Error::Timeout(_) => ReadError::Deadline,
                _ => ReadError::Request,
            })?;
        if !response.status().is_success() {
            return Err(ReadError::Status(response.status().as_u16()));
        }
        // Use the advertised relation, and construct the next page on the configured origin.
        let next = response
            .headers()
            .get_all("link")
            .iter()
            .filter_map(|header| header.to_str().ok())
            .any(advertises_next);
        let limit = self.remaining_bytes.saturating_add(1);
        let body = response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|cause| match cause {
                ureq::Error::BodyExceedsLimit(_) => ReadError::Bytes,
                ureq::Error::Timeout(_) => ReadError::Deadline,
                _ => ReadError::Request,
            })?;
        self.remaining_bytes = self.remaining_bytes.checked_sub(body.len() as u64).ok_or(ReadError::Bytes)?;
        self.budget.remaining().ok_or(ReadError::Deadline)?;
        let document = serde_json::from_slice(&body).map_err(|_cause| ReadError::Document(kind))?;
        Ok((document, next))
    }
}

fn advertises_next(header: &str) -> bool {
    header
        .split(',')
        .filter_map(|link| link.split_once('>').map(|(_, parameters)| parameters))
        .flat_map(|parameters| parameters.split(';').map(str::trim))
        .any(|parameter| matches!(parameter, "rel=\"next\"" | "rel=next"))
}

fn id_path(collection: &str, id: &str) -> Result<String, ReadError> {
    validate_id(id)?;
    let mut path = format!("{collection}/");
    for byte in id.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            path.push(char::from(byte));
        } else {
            write!(path, "%{byte:02X}").map_err(|_cause| ReadError::InvalidId)?;
        }
    }
    Ok(path)
}

fn validate_id(id: &str) -> Result<(), ReadError> {
    if id.is_empty() || matches!(id, "." | "..") || id.contains(['/', '\\']) || id.chars().any(char::is_control) {
        return Err(ReadError::InvalidId);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
