//! What a source's catalog says about a dataset beyond its columns: what kind of object it is, the
//! SQL behind a view, free-form properties and the containers it sits in.
//!
//! Everything here is catalog prose a person wrote, so it is bounded where it is built and every
//! cut carries a marker - a truncated definition is never indistinguishable from a short one.

use std::collections::BTreeMap;

/// What a view definition is cut to unless a catalog declares `max_view_definition_bytes`.
pub const DEFAULT_VIEW_DEFINITION_BYTES: usize = 16 * 1024;

/// The most a deployment may raise the view definition cap to.
pub const VIEW_DEFINITION_BYTES_CEILING: usize = 1024 * 1024;

/// The most custom properties one dataset carries; the rest are counted, not served.
pub const MAX_CUSTOM_PROPERTIES: usize = 64;

/// The longest custom property key kept; a longer one is counted as omitted.
pub const MAX_CUSTOM_PROPERTY_KEY_BYTES: usize = 256;

/// What a custom property value, a container description or a container name is cut to.
pub const MAX_FACET_TEXT_BYTES: usize = 1024;

/// A declared `catalogs[].max_view_definition_bytes`, parsed once so every later read is infallible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewDefinitionCap(usize);

impl ViewDefinitionCap {
    pub const DEFAULT: Self = Self(DEFAULT_VIEW_DEFINITION_BYTES);

    /// # Errors
    ///
    /// [`InvalidViewDefinitionCap`] for `0`, which would serve no text yet claim to, and for any
    /// value above [`VIEW_DEFINITION_BYTES_CEILING`].
    pub const fn parse(bytes: usize) -> Result<Self, InvalidViewDefinitionCap> {
        if bytes == 0 {
            return Err(InvalidViewDefinitionCap::Zero);
        }
        if bytes > VIEW_DEFINITION_BYTES_CEILING {
            return Err(InvalidViewDefinitionCap::AboveCeiling {
                bytes,
                ceiling: VIEW_DEFINITION_BYTES_CEILING,
            });
        }
        Ok(Self(bytes))
    }

    #[inline]
    pub const fn get(self) -> usize {
        self.0
    }
}

impl Default for ViewDefinitionCap {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Why a declared `max_view_definition_bytes` is not usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidViewDefinitionCap {
    #[error("max_view_definition_bytes is 0; switch the text off with view_definitions: false instead")]
    Zero,
    #[error("max_view_definition_bytes is {bytes}, and {ceiling} is the most a deployment may declare")]
    AboveCeiling { bytes: usize, ceiling: usize },
}

/// Which facets a deployment serves. A switched-off facet is never requested from the source where
/// the source lets it be left out, and never reaches a [`Model`](super::Model) where it cannot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewFacetPolicy {
    view_definition: Option<ViewDefinitionCap>,
    custom_properties: bool,
    containers: bool,
}

impl ViewFacetPolicy {
    /// Everything on, the view definition at its default cap.
    pub const ALL: Self = Self {
        view_definition: Some(ViewDefinitionCap::DEFAULT),
        custom_properties: true,
        containers: true,
    };

    /// `view_definition` is `None` to keep a view's language and materialization but not its text.
    #[must_use]
    pub const fn new(view_definition: Option<ViewDefinitionCap>, custom_properties: bool, containers: bool) -> Self {
        Self {
            view_definition,
            custom_properties,
            containers,
        }
    }

    #[inline]
    pub const fn view_definition(&self) -> Option<ViewDefinitionCap> {
        self.view_definition
    }

    #[inline]
    pub const fn custom_properties(&self) -> bool {
        self.custom_properties
    }

    #[inline]
    pub const fn containers(&self) -> bool {
        self.containers
    }
}

impl Default for ViewFacetPolicy {
    fn default() -> Self {
        Self::ALL
    }
}

/// Text cut at a character boundary to `cap` bytes, and how many bytes the cut removed. The marker
/// is appended to the text itself, so a reader of only the text still sees the cut.
fn bounded(text: &str, cap: usize) -> (String, usize) {
    if text.len() <= cap {
        return (text.to_owned(), 0);
    }
    let end = (0..=cap).rev().find(|&at| text.is_char_boundary(at)).unwrap_or(0);
    let omitted = text.len() - end;
    let kept = text.get(..end).unwrap_or_default();
    (format!("{kept}... [truncated: {omitted} bytes omitted]"), omitted)
}

/// A view's SQL text, cut to a cap with the cut marked.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ViewDefinition {
    text: String,
    #[serde(skip_serializing_if = "is_zero")]
    omitted_bytes: usize,
}

impl ViewDefinition {
    #[must_use]
    pub fn bounded(text: &str, cap: ViewDefinitionCap) -> Self {
        let (text, omitted_bytes) = bounded(text, cap.get());
        Self { text, omitted_bytes }
    }

    #[inline]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[inline]
    pub const fn omitted_bytes(&self) -> usize {
        self.omitted_bytes
    }
}

/// What makes a dataset a view: its language, whether it is materialized and, when the deployment
/// serves it, the definition.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ViewFacet {
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    materialized: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    definition: Option<ViewDefinition>,
}

impl ViewFacet {
    #[must_use]
    pub const fn new(language: Option<String>, materialized: bool, definition: Option<ViewDefinition>) -> Self {
        Self {
            language,
            materialized,
            definition,
        }
    }

    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }

    pub const fn materialized(&self) -> bool {
        self.materialized
    }

    pub const fn definition(&self) -> Option<&ViewDefinition> {
        self.definition.as_ref()
    }
}

/// One container a dataset sits in (project, database, schema). `name` is the resolved display
/// name, or the urn when the source could not resolve it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ContainerRef {
    urn: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

impl ContainerRef {
    #[must_use]
    pub fn new(urn: String, name: Option<String>, description: Option<&str>) -> Self {
        let name = bounded(&name.unwrap_or_else(|| urn.clone()), MAX_FACET_TEXT_BYTES).0;
        let description = description.map(|text| bounded(text, MAX_FACET_TEXT_BYTES).0);
        Self { urn, name, description }
    }

    #[inline]
    pub fn urn(&self) -> &str {
        &self.urn
    }

    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
}

/// The dataset facets one [`Model`](super::Model) carries.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct ViewFacets {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    subtypes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    view: Option<ViewFacet>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    custom_properties: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "is_zero")]
    custom_properties_omitted: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    containers: Vec<ContainerRef>,
}

impl ViewFacets {
    #[must_use]
    pub fn with_subtypes(mut self, subtypes: impl IntoIterator<Item = String>) -> Self {
        self.subtypes = subtypes.into_iter().collect();
        self
    }

    #[must_use]
    pub fn with_view(mut self, view: ViewFacet) -> Self {
        self.view = Some(view);
        self
    }

    /// Keeps at most [`MAX_CUSTOM_PROPERTIES`] entries, with keys no longer than
    /// [`MAX_CUSTOM_PROPERTY_KEY_BYTES`] and values cut to [`MAX_FACET_TEXT_BYTES`]; entries not
    /// kept are counted in [`Self::custom_properties_omitted`].
    #[must_use]
    pub fn with_custom_properties(mut self, properties: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut omitted = 0;
        for (key, value) in properties {
            if key.len() > MAX_CUSTOM_PROPERTY_KEY_BYTES || self.custom_properties.len() >= MAX_CUSTOM_PROPERTIES {
                omitted += 1;
                continue;
            }
            self.custom_properties.insert(key, bounded(&value, MAX_FACET_TEXT_BYTES).0);
        }
        self.custom_properties_omitted = omitted;
        self
    }

    /// Outermost container first.
    #[must_use]
    pub fn with_containers(mut self, containers: Vec<ContainerRef>) -> Self {
        self.containers = containers;
        self
    }

    pub fn subtypes(&self) -> &[String] {
        &self.subtypes
    }

    pub const fn view(&self) -> Option<&ViewFacet> {
        self.view.as_ref()
    }

    pub const fn custom_properties(&self) -> &BTreeMap<String, String> {
        &self.custom_properties
    }

    pub const fn custom_properties_omitted(&self) -> usize {
        self.custom_properties_omitted
    }

    pub fn containers(&self) -> &[ContainerRef] {
        &self.containers
    }

    /// What a caller not shown catalog prose may still see: what kind of object this is and where
    /// it sits, never SQL text, property values, container descriptions or container display names -
    /// a container is named by its urn, the same as one the source could not resolve.
    #[must_use]
    pub fn without_prose(&self) -> Self {
        Self {
            subtypes: self.subtypes.clone(),
            view: self
                .view
                .as_ref()
                .map(|view| ViewFacet::new(view.language.clone(), view.materialized, None)),
            custom_properties: BTreeMap::new(),
            custom_properties_omitted: 0,
            containers: self
                .containers
                .iter()
                .map(|container| ContainerRef {
                    urn: container.urn.clone(),
                    name: container.urn.clone(),
                    description: None,
                })
                .collect(),
        }
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "signature is fixed by serde's skip_serializing_if contract"
)]
const fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[cfg(test)]
mod tests {
    use super::{
        ContainerRef, InvalidViewDefinitionCap, MAX_CUSTOM_PROPERTIES, MAX_FACET_TEXT_BYTES, ViewDefinition, ViewDefinitionCap,
        ViewFacet, ViewFacets,
    };

    fn cap(bytes: usize) -> ViewDefinitionCap {
        ViewDefinitionCap::parse(bytes).expect("cap parses")
    }

    #[test]
    fn a_cap_of_zero_or_past_the_ceiling_is_refused() {
        assert_eq!(ViewDefinitionCap::parse(0), Err(InvalidViewDefinitionCap::Zero));
        assert!(matches!(
            ViewDefinitionCap::parse(usize::MAX),
            Err(InvalidViewDefinitionCap::AboveCeiling { .. })
        ));
    }

    #[test]
    fn a_definition_within_the_cap_is_kept_whole() {
        let definition = ViewDefinition::bounded("select 1", cap(8));
        assert_eq!(definition.text(), "select 1");
        assert_eq!(definition.omitted_bytes(), 0);
    }

    #[test]
    fn a_definition_over_the_cap_is_cut_at_a_character_boundary_and_marked() {
        let definition = ViewDefinition::bounded("select '\u{e9}' from t", cap(9));
        assert_eq!(definition.text(), "select '... [truncated: 10 bytes omitted]");
        assert_eq!(definition.omitted_bytes(), 10);
    }

    #[test]
    fn custom_properties_over_the_count_are_counted_not_dropped_silently() {
        let facets = ViewFacets::default().with_custom_properties(
            (0..=MAX_CUSTOM_PROPERTIES)
                .map(|index| (format!("key{index:03}"), String::from("v")))
                .chain([(String::from("k").repeat(300), String::from("v"))]),
        );
        assert_eq!(facets.custom_properties().len(), MAX_CUSTOM_PROPERTIES);
        assert_eq!(facets.custom_properties_omitted(), 2);
    }

    #[test]
    fn a_long_custom_property_value_and_container_description_carry_the_marker() {
        let long = "x".repeat(MAX_FACET_TEXT_BYTES + 5);
        let facets = ViewFacets::default()
            .with_custom_properties([(String::from("note"), long.clone())])
            .with_containers(vec![ContainerRef::new(String::from("urn:li:container:a"), None, Some(&long))]);
        assert!(facets.custom_properties()["note"].ends_with("[truncated: 5 bytes omitted]"));
        let described = facets.containers()[0].description().expect("description kept");
        assert!(described.ends_with("[truncated: 5 bytes omitted]"));
    }

    #[test]
    fn an_unresolved_container_is_named_by_its_urn() {
        let container = ContainerRef::new(String::from("urn:li:container:a"), None, None);
        assert_eq!(container.name(), "urn:li:container:a");
    }

    #[test]
    fn without_prose_keeps_the_kind_and_the_place_but_not_the_text() {
        let facets = ViewFacets::default()
            .with_subtypes([String::from("View")])
            .with_view(ViewFacet::new(
                Some(String::from("SQL")),
                true,
                Some(ViewDefinition::bounded("select 1", cap(8))),
            ))
            .with_custom_properties([(String::from("owner_team"), String::from("x"))])
            .with_containers(vec![ContainerRef::new(
                String::from("urn:li:container:a"),
                Some(String::from("sales")),
                Some("the sales schema"),
            )]);
        let shown = facets.without_prose();
        assert_eq!(shown.subtypes(), ["View"]);
        let view = shown.view().expect("view kept");
        assert_eq!(
            (view.language(), view.materialized(), view.definition()),
            (Some("SQL"), true, None)
        );
        assert!(shown.custom_properties().is_empty());
        assert_eq!(shown.containers()[0].name(), "urn:li:container:a");
        assert_eq!(shown.containers()[0].description(), None);
    }

    #[test]
    fn a_container_name_over_the_cap_is_cut_and_marked() {
        let long = "c".repeat(MAX_FACET_TEXT_BYTES * 2);
        let container = ContainerRef::new(String::from("urn:li:container:a"), Some(long.clone()), None);
        assert!(container.name().len() < long.len(), "{}", container.name());
        assert!(container.name().contains("[truncated:"), "{}", container.name());
    }
}
