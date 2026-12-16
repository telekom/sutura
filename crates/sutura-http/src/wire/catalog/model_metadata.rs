//! A queried model's own description, tags and glossary terms on the wire.

use sutura_app::catalog_budget::MAX_CATALOG_LISTING_BYTES;
use sutura_domain::catalog::Model;

/// What a model that is not metadata-only says about itself, carried next to its metrics on `?model=`.
/// A metadata-only model carries the same three fields inside `DiscoveryModelBody`, which a model with
/// no dataset or physical columns of that kind has nothing to fill.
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

/// What a model that is not metadata-only says about itself, `None` when the prose setting leaves
/// nothing to say. A metadata-only model's own text travels in its discovery body instead.
pub(super) fn model_metadata_body(model: &Model, quoted: bool) -> Option<ModelMetadataBody> {
    let body = ModelMetadataBody {
        description: (quoted && !model.description().is_empty()).then(|| model.description().to_owned()),
        tags: display_tags(model),
        terms: if quoted { model.terms().to_vec() } else { Vec::new() },
    };
    (body.description.is_some() || !body.tags.is_empty() || !body.terms.is_empty()).then_some(body)
}

/// Bytes charged to a detail beyond its own serialization: its key, separators and the comma before
/// it.
const KEY_ALLOWANCE: usize = 64;

/// Bytes the `model_metadata_omitted` flag adds to a body. Held back from the metrics' share whenever
/// a model has metadata to carry, so the flag can always be written whichever way the metadata falls.
pub(super) const OMITTED_FLAG_BYTES: usize = 32;

/// One queried model's detail held against the shared [`MAX_CATALOG_LISTING_BYTES`] bound.
pub(super) struct Bounded<T> {
    /// The detail, whole, or `None` when absent or too large - never a truncated one.
    pub(super) body: Option<T>,
    /// The detail existed and did not fit, which the body says rather than leaving a client to guess.
    pub(super) omitted: bool,
    /// What the detail, or its `*_omitted` flag, adds to the fixed part of the body.
    pub(super) cost: usize,
}

/// Keeps `body` only if it fits beside `base_cost` - the already measured fixed parts. Spent BEFORE
/// the metrics, so the detail it keeps comes out of the metrics' share: only a discovery model's
/// physical columns are charged this way.
pub(super) fn bounded<T>(body: Option<T>, base_cost: usize) -> Bounded<T>
where
    T: serde::Serialize,
{
    let measured = body
        .as_ref()
        .map(|body| serde_json::to_vec(body).map_or(0, |bytes| bytes.len()) + KEY_ALLOWANCE);
    match (body, measured) {
        (Some(_), Some(size)) if base_cost + size > MAX_CATALOG_LISTING_BYTES => Bounded {
            body: None,
            omitted: true,
            cost: OMITTED_FLAG_BYTES,
        },
        (body, measured) => Bounded {
            body,
            omitted: false,
            cost: measured.unwrap_or(0),
        },
    }
}

/// Keeps `body` only if it fits in what `committed` leaves of [`MAX_CATALOG_LISTING_BYTES`], where
/// `committed` is everything already spent or set aside: the fixed parts, the metrics that were
/// kept, and the omission list's reserve.
///
/// Spent AFTER the metrics, in the order `sutura_app::catalog_budget` documents, so a model's own text
/// never costs its metrics a place in the listing. The metadata is carried whole or not at all, and
/// the `bool` says it was left out.
pub(super) fn admit(body: Option<ModelMetadataBody>, committed: usize) -> (Option<ModelMetadataBody>, bool) {
    let Some(body) = body else {
        return (None, false);
    };
    let size = serde_json::to_vec(&body).map_or(0, |bytes| bytes.len()) + KEY_ALLOWANCE;
    if committed.saturating_add(size) > MAX_CATALOG_LISTING_BYTES {
        (None, true)
    } else {
        (Some(body), false)
    }
}
