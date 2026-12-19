use std::collections::BTreeMap;

use sutura_app::catalog_budget::{MalformedNamesCursor, names_index_page};
use sutura_app::prompt::CatalogProse;
use sutura_domain::model::ModelName;
use sutura_domain::pinned::view::ScopedView;

use super::facets::FacetsContent;
use super::{ColumnContent, JoinKeyContent, ModelContent, RelationshipContent};
use crate::wire::prose::Carried;
use crate::wire::{ProvenanceContent, bundle_content};

/// One model's name and table, as a `names: true` index entry - nothing else, since this index
/// exists only to make a name reachable, not to describe what it holds.
#[derive(Debug, serde::Serialize)]
pub(super) struct ModelNameEntry {
    name: String,
    table: String,
    #[serde(skip)]
    discovery: bool,
}

impl ModelNameEntry {
    fn of(model: &sutura_domain::catalog::Model) -> Self {
        Self {
            name: String::from(model.name().as_str()),
            table: model.table().to_string(),
            discovery: model.metadata_name().is_some(),
        }
    }

    fn table_text(&self) -> std::borrow::Cow<'_, str> {
        if self.discovery {
            std::borrow::Cow::Owned(format!("{:?}", self.table))
        } else {
            std::borrow::Cow::Borrowed(&self.table)
        }
    }
}

/// One metric's name and owning model, as a `names: true` index entry - the metrics-side sibling of
/// [`ModelNameEntry`], carrying `model` for the same reason [`OmittedMetric`](super::OmittedMetric)
/// does: `describe_catalog(metric: ...)` is this metric's own read-back, and `model` is the only
/// value that narrows the full listing to this metric's physical schema.
#[derive(Debug, serde::Serialize)]
pub(super) struct MetricNameEntry {
    name: String,
    model: String,
}

/// A names-only, paged index of every model and metric this caller may see - `describe_catalog(names: true)`'s
/// answer, `github.com/telekom/sutura#2083`'s first ask.
///
/// **Why this exists beside [`CatalogContent::omitted_models`](super::CatalogContent::omitted_models)**: that field is itself capped at
/// [`MAX_OMITTED_NAMES`](sutura_app::catalog_budget::MAX_OMITTED_NAMES), so a catalog with more omissions than that cap left the rest of them with
/// no argument that could ever name them. This index has no such cap on how many PAGES it takes to
/// walk it - only [`Self::next`] decides whether another page remains, via the shared page builder,
/// so every
/// visible model is reachable, eventually, by repeating the call with `after` set to the cursor each
/// page returns.
#[derive(Debug, serde::Serialize)]
pub struct NamesIndexContent {
    /// Which snapshot this index describes - see [`CatalogContent::provenance`](super::CatalogContent::provenance).
    provenance: ProvenanceContent,
    /// This page's model names, in the same order the full listing's models would appear in - a
    /// `BTreeMap` walk, so repeating `after` from one page always means the same resume point.
    model_names: Vec<ModelNameEntry>,
    /// This page's metric names, paged and cursored the same way `model_names` is - the metrics-side
    /// sibling closing the same gap [`CatalogContent::omitted_metrics`](super::CatalogContent::omitted_metrics) leaves once it crosses
    /// `MAX_OMITTED_NAMES`.
    metric_names: Vec<MetricNameEntry>,
    /// The cursor to pass as `after` to continue this index - ONE sequential walk, models then
    /// metrics: absent only once every visible model AND every visible metric has been returned.
    /// Format it exactly as received here - it round-trips through [`sutura_app::catalog_budget::NamesCursor`]'s own
    /// `Display`/`parse`, never a value this caller constructs itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<String>,
}

impl NamesIndexContent {
    /// `after` and the page boundary are parsed and computed by `sutura_app`'s shared names-index
    /// builder. The builder is the single policy used by the HTTP and agent surfaces, so equivalent
    /// scoped views return the same entries and cursor.
    pub fn of(view: &ScopedView<'_>, after: Option<&str>, model_prefix: Option<&str>) -> Result<Self, MalformedNamesCursor> {
        let provenance = bundle_content(view.pinned());
        let (model_page, metric_page, next) = names_index_page(view.models(), view.metrics(), after, model_prefix)?;
        let model_names = model_page.into_iter().map(ModelNameEntry::of).collect();
        let metric_names = metric_page
            .into_iter()
            .map(|metric| MetricNameEntry {
                name: String::from(metric.name().as_str()),
                model: metric.model().as_str().to_owned(),
            })
            .collect();
        let next = next.map(|cursor| cursor.to_string());
        Ok(Self {
            provenance,
            model_names,
            metric_names,
            next,
        })
    }

    /// The same index as text, for the content block beside the structured one - see
    /// [`CatalogContent::as_text`](super::CatalogContent::as_text) for why both are sent.
    pub(crate) fn as_text(&self) -> String {
        let mut out = String::from("model names (paged index; names only, nothing else):");
        if self.model_names.is_empty() {
            out.push_str("\n  no visible models matched");
        }
        for entry in &self.model_names {
            out.push_str("\n  ");
            out.push_str(&entry.name);
            out.push_str(" (table ");
            out.push_str(&entry.table_text());
            out.push(')');
        }
        out.push_str("\n\nmetric names (paged index; names only, nothing else):");
        if self.metric_names.is_empty() {
            out.push_str("\n  no visible metrics matched");
        }
        for entry in &self.metric_names {
            out.push_str("\n  ");
            out.push_str(&entry.name);
            out.push_str(" (model ");
            out.push_str(&entry.model);
            out.push(')');
        }
        match &self.next {
            Some(cursor) => {
                out.push_str("\n\nmore names remain - call describe_catalog(names: true, after: \"");
                out.push_str(cursor);
                out.push_str("\") to continue.");
            }
            None => out.push_str("\n\nindex complete - every visible model and metric name has been returned."),
        }
        out.push_str("\ndefinitions: ");
        out.push_str(&self.provenance.definition_version);
        out.push_str(" (digest ");
        out.push_str(&self.provenance.definition_digest);
        out.push(')');
        out
    }
}

/// Every model this listing may include, filtered to the caller's `view`, narrowed to one `model`
/// when given, or to names starting with `model_prefix` when given - factored out of
/// [`CatalogContent::of_with_physical_schema`](super::CatalogContent::of_with_physical_schema) so that function stays under `cargo xtask`'s line cap.
pub(super) fn physical_schema_candidates(
    view: &ScopedView<'_>,
    prose: CatalogProse,
    model: Option<&ModelName>,
    model_prefix: Option<&str>,
) -> Vec<ModelContent> {
    fn content_of(
        model: &sutura_domain::catalog::Model,
        relationships: &mut BTreeMap<&ModelName, Vec<RelationshipContent>>,
        prose: CatalogProse,
        view: &ScopedView<'_>,
    ) -> ModelContent {
        ModelContent {
            name: String::from(model.name().as_str()),
            table: model
                .metadata_name()
                .map_or_else(|| model.table().to_string(), ToString::to_string),
            source: model.source().map(|source| String::from(source.as_str())),
            tags: model
                .tags()
                .map(|tag| tag.strip_prefix("urn:li:tag:").unwrap_or(tag))
                .map(str::to_owned)
                .collect(),
            terms: if prose.is_quoted() {
                model.terms().to_vec()
            } else {
                Vec::new()
            },
            owners: if prose.is_quoted() {
                model.owners().to_vec()
            } else {
                Vec::new()
            },
            lineage: model.lineage().visible_in(view),
            siblings: model.siblings().visible_in(view),
            structured_properties: if prose.is_quoted() {
                model.structured_properties().to_vec()
            } else {
                Vec::new()
            },
            view_facets: if prose.is_quoted() {
                model.view_facets().clone()
            } else {
                model.view_facets().without_prose()
            },
            relationships: relationships.remove(model.name()).unwrap_or_default(),
            facets: FacetsContent::of(&model.facets().visible_in(view), prose.is_quoted()),
            description: Carried::under(prose, model.description()),
            columns: model
                .columns()
                .map(|column| ColumnContent {
                    name: String::from(column.name().as_str()),
                    data_type: None,
                    nullable: None,
                    primary_key: false,
                    terms: Vec::new(),
                    description: Carried::under(prose, column.description()),
                    tags: Vec::new(),
                })
                .chain(model.metadata_columns().iter().map(|column| ColumnContent {
                    name: String::from(column.name().as_str()),
                    data_type: column.data_type().map(str::to_owned),
                    nullable: column.nullable(),
                    primary_key: column.is_primary_key(),
                    terms: if prose.is_quoted() {
                        column.terms().map(str::to_owned).collect()
                    } else {
                        Vec::new()
                    },
                    description: Carried::under_optional(prose, column.description()),
                    tags: column.tags().map(str::to_owned).collect(),
                }))
                .collect(),
        }
    }
    // Unified for a `model`-filtered and an unfiltered request alike: at most one model ever flows
    // through this iterator when `model` is `Some`, so the bound a caller's fold applies downstream
    // only ever matters for the unfiltered case in practice - but both cases spend the same budget
    // rather than one path silently exempting a targeted request from a limit the other obeys.
    let selected: Vec<&sutura_domain::catalog::Model> = model.map_or_else(
        || {
            view.models()
                .filter(|model| model_prefix.is_none_or(|prefix| model.name().as_str().starts_with(prefix)))
                .collect()
        },
        |name| view.model(name).into_iter().collect(),
    );
    // Only the selected models' own relationships are built: a relationship is listed under its
    // origin, so one whose origin was filtered out is never read.
    let mut relationships: BTreeMap<&ModelName, Vec<RelationshipContent>> =
        selected.iter().map(|model| (model.name(), Vec::new())).collect();
    for relationship in view.relationships() {
        if let Some(listed) = relationships.get_mut(relationship.origin_model()) {
            listed.push(RelationshipContent {
                name: relationship.name().as_str().to_owned(),
                from: relationship.origin_model().as_str().to_owned(),
                to: relationship.target_model().as_str().to_owned(),
                cardinality: relationship.join_type().as_str(),
                keys: relationship
                    .keys()
                    .iter()
                    .map(|key| JoinKeyContent {
                        from: key.origin().as_str().to_owned(),
                        to: key.target().as_str().to_owned(),
                        grain: key.grain().map(|grain| grain.as_str().to_owned()),
                    })
                    .collect(),
                comparison: relationship.comparison().map(sutura_domain::plan::LinkKind::word),
            });
        }
    }
    selected
        .into_iter()
        .map(|model| content_of(model, &mut relationships, prose, view))
        .collect()
}
