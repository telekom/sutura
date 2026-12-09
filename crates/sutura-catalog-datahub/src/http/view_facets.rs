//! A dataset's facets beyond its columns: subtypes, view properties, custom properties and the
//! container chain. A container is its own entity, so it is resolved through `batchGet`, a level
//! at a time up the parent links; a lookup that fails leaves the urn as the label.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use sutura_domain::catalog::{ContainerRef, ViewDefinition, ViewFacet, ViewFacetPolicy, ViewFacets};

use super::{Budget, HttpAspectReader};

const CONTAINER_PREFIX: &str = "urn:li:container:";
const MAX_URN_BATCH: usize = 100;
const MAX_CONTAINERS: usize = 1_000;
const MAX_CONTAINER_DEPTH: usize = 8;
const MAX_SUBTYPE_BYTES: usize = 128;
const VIEW_DEFINITION_KEY: &str = "view_definition";

fn aspect_value<'a>(entity: &'a Value, aspect: &str) -> Option<&'a Value> {
    entity.get(aspect)?.get("value")
}

fn is_label(text: &str) -> bool {
    !text.trim().is_empty() && !text.chars().any(char::is_control)
}

fn is_prose(text: &str) -> bool {
    !text.trim().is_empty() && !text.chars().any(|c| c.is_control() && !c.is_whitespace())
}

fn is_container_urn(urn: &str) -> bool {
    urn.strip_prefix(CONTAINER_PREFIX).is_some_and(|key| !key.is_empty()) && !urn.chars().any(char::is_control)
}

/// The urn of the container a dataset sits in directly.
pub(super) fn container_urn(entity: &Value) -> Option<&str> {
    aspect_value(entity, "container")?
        .get("container")?
        .as_str()
        .filter(|urn| is_container_urn(urn))
}

#[derive(Default)]
struct Node {
    name: Option<String>,
    description: Option<String>,
    parent: Option<String>,
}

#[derive(Clone, Copy)]
enum Part {
    Properties,
    Parent,
}

impl Part {
    const fn aspect(self) -> &'static str {
        match self {
            Self::Properties => "containerProperties",
            Self::Parent => "container",
        }
    }
}

/// Every container resolved so far, kept across pages so a shared schema is asked for once.
#[derive(Default)]
pub(super) struct Containers {
    nodes: BTreeMap<String, Node>,
    requested: BTreeSet<String>,
}

impl Containers {
    /// Resolves `leaves` and their ancestors, at most [`MAX_CONTAINER_DEPTH`] levels and
    /// [`MAX_CONTAINERS`] containers in all.
    pub(super) fn resolve<'a>(&mut self, reader: &HttpAspectReader, budget: Budget, leaves: impl IntoIterator<Item = &'a str>) {
        let mut level = self.unrequested(leaves.into_iter().map(str::to_owned));
        for _ in 0..MAX_CONTAINER_DEPTH {
            if level.is_empty() {
                return;
            }
            self.fetch(reader, budget, &level);
            let parents = level
                .iter()
                .filter_map(|urn| self.nodes.get(urn)?.parent.clone())
                .collect::<Vec<_>>();
            level = self.unrequested(parents);
        }
    }

    fn unrequested(&mut self, urns: impl IntoIterator<Item = String>) -> Vec<String> {
        urns.into_iter()
            .filter(|urn| self.requested.len() < MAX_CONTAINERS && self.requested.insert(urn.clone()))
            .collect()
    }

    fn fetch(&mut self, reader: &HttpAspectReader, budget: Budget, urns: &[String]) {
        for batch in urns.chunks(MAX_URN_BATCH) {
            let batch = batch.iter().collect::<Vec<_>>();
            for part in [Part::Properties, Part::Parent] {
                let profiles = match reader.fetch_profiles(budget, "container", part.aspect(), &batch) {
                    Ok(profiles) => profiles,
                    Err(cause) => {
                        tracing::warn!(aspect = part.aspect(), %cause, "container lookup failed; retaining URN labels");
                        continue;
                    }
                };
                for profile in &profiles {
                    let Some(urn) = profile
                        .get("urn")
                        .and_then(Value::as_str)
                        .filter(|urn| batch.iter().any(|requested| requested.as_str() == *urn))
                    else {
                        continue;
                    };
                    let Some(value) = aspect_value(profile, part.aspect()) else {
                        continue;
                    };
                    let node = self.nodes.entry(urn.to_owned()).or_default();
                    match part {
                        Part::Properties => {
                            node.name = text_field(value, "name", is_label);
                            node.description = text_field(value, "description", is_prose);
                        }
                        Part::Parent => {
                            node.parent = text_field(value, "container", is_container_urn);
                        }
                    }
                }
            }
        }
    }

    /// `leaf` and its ancestors, outermost first.
    fn chain(&self, leaf: &str) -> Vec<ContainerRef> {
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        let mut at = Some(leaf);
        while let Some(urn) = at.filter(|urn| chain.len() < MAX_CONTAINER_DEPTH && seen.insert(*urn)) {
            let node = self.nodes.get(urn);
            chain.push(ContainerRef::new(
                urn.to_owned(),
                node.and_then(|node| node.name.clone()),
                node.and_then(|node| node.description.as_deref()),
            ));
            at = node.and_then(|node| node.parent.as_deref());
        }
        chain.reverse();
        chain
    }
}

fn text_field(value: &Value, field: &str, accepts: fn(&str) -> bool) -> Option<String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .filter(|text| accepts(text))
        .map(str::to_owned)
}

fn subtypes(entity: &Value) -> Vec<String> {
    aspect_value(entity, "subTypes")
        .and_then(|value| value.get("typeNames"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|name| is_label(name) && name.len() <= MAX_SUBTYPE_BYTES)
        .map(str::to_owned)
        .collect()
}

fn view(entity: &Value, policy: &ViewFacetPolicy) -> Option<ViewFacet> {
    let properties = aspect_value(entity, "viewProperties").filter(|value| value.is_object())?;
    let definition = policy
        .view_definition()
        .and_then(|cap| text_field(properties, "viewLogic", is_prose).map(|logic| ViewDefinition::bounded(&logic, cap)));
    Some(ViewFacet::new(
        text_field(properties, "viewLanguage", is_label),
        properties.get("materialized").and_then(Value::as_bool).unwrap_or(false),
        definition,
    ))
}

/// With the view text switched off, the `view_definition` property some ingestion recipes copy
/// into `customProperties` is dropped too, or it would carry the text the switch withheld. A
/// recipe that names the text differently is not recognised: switch `custom_properties` off there.
fn custom_properties<'a>(entity: &'a Value, policy: &ViewFacetPolicy) -> impl Iterator<Item = (String, String)> + 'a {
    let keeps_text = policy.view_definition().is_some();
    aspect_value(entity, "datasetProperties")
        .and_then(|value| value.get("customProperties"))
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(move |(key, _)| keeps_text || !key.eq_ignore_ascii_case(VIEW_DEFINITION_KEY))
        .filter(|(key, _)| is_label(key))
        .filter_map(|(key, value)| Some((key.clone(), value.as_str().filter(|text| is_prose(text))?.to_owned())))
}

pub(super) fn harvest(entity: &Value, policy: &ViewFacetPolicy, containers: &Containers) -> ViewFacets {
    let mut facets = ViewFacets::default().with_subtypes(subtypes(entity));
    if let Some(view) = view(entity, policy) {
        facets = facets.with_view(view);
    }
    if policy.custom_properties() {
        facets = facets.with_custom_properties(custom_properties(entity, policy));
    }
    if policy.containers()
        && let Some(leaf) = container_urn(entity)
    {
        facets = facets.with_containers(containers.chain(leaf));
    }
    facets
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the view facets are a concern of their own, split out to keep http.rs under the line cap"
)]
impl HttpAspectReader {
    /// Which dataset facets (view definition, custom properties, containers) the reader requests
    /// and serves. Subtypes and the view's kind are always served.
    #[must_use]
    pub const fn with_view_facets(mut self, policy: ViewFacetPolicy) -> Self {
        self.view_facet_policy = policy;
        self
    }
}
