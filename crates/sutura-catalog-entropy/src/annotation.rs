//! The metadata a model and its fields carry from the concepts their contract links.
//!
//! Metadata only: the result is prose, tags and glossary names. It reaches no audience, plan or
//! metric, and `formula` and `classification` are never read.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde_json::Value;
use sutura_domain::catalog::Description;

use crate::concept::{Concept, Concepts, Definition, MAX_LINKS_PER_LEVEL};
use crate::document::{Contract, Schema};
use crate::report;

const MAX_LINE_BYTES: usize = 1024;
const MAX_TAGS: usize = 16;
const MAX_TAG_BYTES: usize = 64;
const MAX_CONTEXT_STRINGS: usize = 16;
const MAX_CONTEXT_DEPTH: usize = 4;

/// What one field gains from its property links.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FieldAnnotation {
    description: Option<String>,
    tags: Vec<String>,
    terms: Vec<String>,
}

impl FieldAnnotation {
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
    pub fn tags(&self) -> &[String] {
        &self.tags
    }
    pub fn terms(&self) -> &[String] {
        &self.terms
    }
}

/// What a model and its fields gain from the concepts linked at contract, schema and property level.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Annotation {
    model: FieldAnnotation,
    fields: Vec<FieldAnnotation>,
}

impl Annotation {
    /// Whether the annotation adds nothing to the model.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub const fn model(&self) -> &FieldAnnotation {
        &self.model
    }

    /// The annotation of the schema's `index`th property.
    pub fn field(&self, index: usize) -> Option<&FieldAnnotation> {
        self.fields.get(index)
    }

    /// Resolve the links of one schema. A root link applies to every schema of its contract. With no
    /// concepts read, nothing is resolved and nothing is counted.
    pub fn resolve(
        concepts: Option<&Concepts>,
        contract: &Contract,
        schema: &Schema,
        count: &mut impl FnMut(&'static str),
    ) -> Self {
        let Some(concepts) = concepts else {
            return Self::default();
        };
        let model = level(
            concepts,
            schema
                .authoritative_definitions()
                .iter()
                .chain(contract.authoritative_definitions()),
            schema.description(),
            count,
        );
        let fields = schema
            .properties()
            .iter()
            .map(|property| {
                level(
                    concepts,
                    property.authoritative_definitions().iter(),
                    property.description(),
                    count,
                )
            })
            .collect();
        Self { model, fields }
    }
}

fn level<'a>(
    concepts: &Concepts,
    definitions: impl Iterator<Item = &'a Definition>,
    existing: Option<&str>,
    count: &mut impl FnMut(&'static str),
) -> FieldAnnotation {
    let mut seen = BTreeSet::new();
    let mut resolved = Vec::new();
    let mut read = 0usize;
    for url in definitions.filter_map(Definition::concept_url) {
        read += 1;
        if read > MAX_LINKS_PER_LEVEL {
            count("concept_link_over_cap");
            continue;
        }
        match concepts.resolve(url) {
            Some((namespace, concept)) => {
                if seen.insert((namespace, concept.id())) {
                    resolved.push(concept);
                }
            }
            None => count("unresolved_concept_link"),
        }
    }
    let mut annotation = FieldAnnotation::default();
    let mut lines = Vec::new();
    let mut tags = BTreeSet::new();
    for concept in resolved {
        lines.extend(line(concept, count));
        tags.extend(concept.tags().iter().take(MAX_TAGS).filter_map(|tag| word(tag, count)));
        for term in [Some(concept.id()), concept.name(), concept.business_name()]
            .into_iter()
            .flatten()
        {
            if let Some(term) = word(term, count)
                && !annotation.terms.contains(&term)
            {
                annotation.terms.push(term);
            }
        }
    }
    annotation.tags = tags.into_iter().collect();
    if !lines.is_empty() {
        annotation.description = compose(existing, &lines, count);
    }
    annotation
}

/// The contract's own prose comes first and is never replaced. A combination that no description
/// can hold is dropped whole and counted.
fn compose(existing: Option<&str>, lines: &[String], count: &mut impl FnMut(&'static str)) -> Option<String> {
    let addition = lines.join("\n");
    let combined = match existing.map(str::trim).filter(|text| !text.is_empty()) {
        Some(existing) => format!("{existing}\n\n{addition}"),
        None => addition,
    };
    if Description::parse(&combined).is_err() {
        count("concept_text_dropped");
        return None;
    }
    Some(combined)
}

fn line(concept: &Concept, count: &mut impl FnMut(&'static str)) -> Option<String> {
    let label = concept
        .business_name()
        .map(str::to_owned)
        .or_else(|| concept.name().map(|name| name.replace('_', " ")))
        .unwrap_or_else(|| concept.id().replace('_', " "));
    let mut clean = |raw: Option<&str>| {
        let value = raw?;
        single_line(value, count)
    };
    let mut out = format!("Concept {}", clean(Some(&label))?);
    if let Some(kind) = clean(concept.kind()) {
        write!(out, " ({kind})").ok()?;
    }
    if let Some(description) = clean(concept.description()) {
        write!(out, ": {description}").ok()?;
    }
    if let Some(unit) = clean(concept.unit()) {
        write!(out, ". Unit: {unit}").ok()?;
    }
    if let Some(better) = clean(concept.better_when()) {
        write!(out, ". Better when: {better}").ok()?;
    }
    let mut context = Vec::new();
    if let Some(value) = concept.ai_context() {
        strings(value, 0, &mut context);
    }
    let context: Vec<String> = context.into_iter().filter_map(|value| clean(Some(value))).collect();
    if !context.is_empty() {
        write!(out, ". Context: {}", context.join(", ")).ok()?;
    }
    Some(truncate(out, MAX_LINE_BYTES))
}

/// Single-line display text, or `None` and a count when it is empty or refused as a description is.
fn single_line(raw: &str, count: &mut impl FnMut(&'static str)) -> Option<String> {
    let single = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.is_empty() {
        return None;
    }
    if Description::parse(&single).is_err() {
        count("invalid_concept_text");
        return None;
    }
    Some(single)
}

/// A tag or a glossary term: a description's screen, plus every invisible character [`report`] names.
///
/// A description may carry the Arabic letter mark, and a tag or a term is a key two spellings of
/// which must not both be kept, so this screen refuses it.
fn word(raw: &str, count: &mut impl FnMut(&'static str)) -> Option<String> {
    let value = single_line(raw, count).filter(|value| value.len() <= MAX_TAG_BYTES)?;
    if value.chars().any(report::is_invisible) {
        count("invalid_concept_text");
        return None;
    }
    Some(value)
}

fn strings<'a>(value: &'a Value, depth: usize, out: &mut Vec<&'a str>) {
    if depth > MAX_CONTEXT_DEPTH || out.len() >= MAX_CONTEXT_STRINGS {
        return;
    }
    match value {
        Value::String(text) => out.push(text),
        Value::Array(items) => items.iter().for_each(|item| strings(item, depth + 1, out)),
        Value::Object(map) => map.values().for_each(|item| strings(item, depth + 1, out)),
        _ => {}
    }
}

fn truncate(mut text: String, limit: usize) -> String {
    if text.len() > limit {
        let mut end = limit;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}
