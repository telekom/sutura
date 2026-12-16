//! A queried queryable model's own description, tags and glossary terms on the wire.

use sutura_app::catalog_budget::MAX_CATALOG_LISTING_BYTES;
use sutura_domain::catalog::Model;

/// What a queryable model says about itself, carried next to its metrics on `?model=`. A metadata-only
/// model carries the same three fields inside `DiscoveryModelBody`, which a queryable model has no
/// dataset or physical columns to fill.
///
/// Descriptive only: nothing here selects, widens or parameterizes what executes.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub(super) struct ModelMetadataBody {
    /// The author's own prose, absent where the operator omitted it or the model has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// Catalog tags, served whatever the prose setting says - the same rule as a metadata-only model.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    /// Glossary terms, prose, so withheld unless quoted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    terms: Vec<String>,
}

/// `model`'s tags as served, without the catalog's own `urn:li:tag:` prefix.
pub(super) fn display_tags(model: &Model) -> Vec<String> {
    model
        .tags()
        .map(|tag| tag.strip_prefix("urn:li:tag:").unwrap_or(tag))
        .map(str::to_owned)
        .collect()
}

/// `None` for a metadata-only model, whose own text already travels in its discovery body, and for a
/// model with nothing to say once the prose setting has been applied.
pub(super) fn model_metadata_body(model: &Model, quoted: bool) -> Option<ModelMetadataBody> {
    if model.metadata_name().is_some() {
        return None;
    }
    let body = ModelMetadataBody {
        description: (quoted && !model.description().is_empty()).then(|| model.description().to_owned()),
        tags: display_tags(model),
        terms: if quoted { model.terms().to_vec() } else { Vec::new() },
    };
    (body.description.is_some() || !body.tags.is_empty() || !body.terms.is_empty()).then_some(body)
}

/// One queried model's detail held against the shared [`MAX_CATALOG_LISTING_BYTES`] bound.
pub(super) struct Bounded<T> {
    /// The detail, whole, or `None` when absent or too large - never a truncated one.
    pub(super) body: Option<T>,
    /// The detail existed and did not fit, which the body says rather than leaving a client to guess.
    pub(super) omitted: bool,
    /// What the detail, or its `*_omitted` flag, adds to the fixed part of the body.
    pub(super) cost: usize,
}

/// Keeps `body` only if it fits beside `base_cost` - the already measured fixed parts - with the same
/// 64-byte allowance for its key and separators that every detail of this body is charged.
pub(super) fn bounded<T>(body: Option<T>, base_cost: usize) -> Bounded<T>
where
    T: serde::Serialize,
{
    let measured = body
        .as_ref()
        .map(|body| serde_json::to_vec(body).map_or(0, |bytes| bytes.len()) + 64);
    match (body, measured) {
        (Some(_), Some(size)) if base_cost + size > MAX_CATALOG_LISTING_BYTES => Bounded {
            body: None,
            omitted: true,
            cost: 32,
        },
        (body, measured) => Bounded {
            body,
            omitted: false,
            cost: measured.unwrap_or(0),
        },
    }
}
