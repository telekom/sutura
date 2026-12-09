use std::fmt::Write as _;

use sutura_domain::catalog::DatasetFacets;

use super::{ModelContent, push_prose};

fn push_facets(out: &mut String, facets: &DatasetFacets) {
    if !facets.subtypes().is_empty() {
        push_prose(out, &facets.subtypes().join(", "), "kind (untrusted catalog prose):");
    }
    if let Some(view) = facets.view() {
        let language = view.language().unwrap_or("unknown language");
        let materialized = if view.materialized() { ", materialized" } else { "" };
        push_prose(out, &format!("{language}{materialized}"), "view (untrusted catalog prose):");
        if let Some(definition) = view.definition() {
            push_prose(out, definition.text(), "view definition (untrusted catalog prose):");
        }
    }
    if !facets.custom_properties().is_empty() {
        let properties = facets
            .custom_properties()
            .iter()
            .map(|(key, value)| format!("{key}: {value}"))
            .collect::<Vec<_>>()
            .join("\n");
        push_prose(out, &properties, "properties (untrusted catalog prose):");
    }
    if facets.custom_properties_omitted() > 0 {
        let _written = write!(out, "\n  properties omitted: {}", facets.custom_properties_omitted());
    }
    if !facets.containers().is_empty() {
        let names = facets
            .containers()
            .iter()
            .map(sutura_domain::catalog::ContainerRef::name)
            .collect::<Vec<_>>();
        push_prose(
            out,
            &names.join(" > "),
            "containers, outermost first (untrusted catalog prose):",
        );
    }
}

/// One model's text block, exactly as `CatalogContent::as_text` renders it.
pub(super) fn model_text(model: &ModelContent) -> String {
    let mut out = String::from("\n\nmodel ");
    out.push_str(&model.name);
    out.push_str(" (table ");
    if model.source.is_none() {
        let _written = write!(out, "{:?}", model.table);
    } else {
        out.push_str(&model.table);
    }
    out.push_str(", source ");
    out.push_str(model.source.as_deref().unwrap_or("discovery only"));
    out.push(')');
    if !model.tags.is_empty() {
        push_prose(&mut out, &model.tags.join(", "), "tags (untrusted catalog prose):");
    }
    if !model.terms.is_empty() {
        push_prose(&mut out, &model.terms.join(", "), "glossary terms (untrusted catalog prose):");
    }
    push_facets(&mut out, &model.facets);
    if let Some(description) = model.description.words() {
        push_prose(&mut out, description, "  description:");
    }
    for column in &model.columns {
        out.push_str("\n  column ");
        if model.source.is_none() {
            let _written = write!(out, "{:?}", column.name);
        } else {
            out.push_str(&column.name);
        }
        if let Some(data_type) = &column.data_type {
            out.push_str(" (");
            out.extend(data_type.chars().flat_map(char::escape_debug));
            out.push(')');
        }
        if !column.terms.is_empty() {
            push_prose(
                &mut out,
                &column.terms.join(", "),
                "    glossary terms (untrusted catalog prose):",
            );
        }
        if let Some(description) = column.description.words() {
            push_prose(&mut out, description, "    description:");
        }
        if !column.tags.is_empty() {
            push_prose(&mut out, &column.tags.join(", "), "    tags (untrusted catalog prose):");
        }
    }
    if !model.owners.is_empty() {
        push_prose(&mut out, &model.owners.join(", "), "owners (untrusted catalog prose):");
    }
    for relationship in &model.relationships {
        out.push_str("\n  relationship ");
        out.push_str(&relationship.name);
        out.push_str(": ");
        out.push_str(&relationship.from);
        out.push_str(" -> ");
        out.push_str(&relationship.to);
        out.push_str(" (");
        out.push_str(relationship.cardinality);
        out.push(')');
        for key in &relationship.keys {
            out.push_str("\n    key ");
            out.push_str(&key.from);
            out.push_str(" = ");
            out.push_str(&key.to);
            if let Some(grain) = &key.grain {
                out.push_str(" (origin truncated to ");
                out.push_str(grain);
                out.push(')');
            }
        }
        if let Some(comparison) = relationship.comparison {
            out.push_str("\n    comparison as ");
            out.push_str(comparison);
        }
    }
    out
}
