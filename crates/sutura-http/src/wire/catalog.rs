//! What this catalog defines, as a reader's view - the wire shapes `crate::routes::v1::catalog`
//! serves.
//!
//! Its own module for `cargo xtask max-lines`'s sake: `wire.rs` had no headroom left under the
//! thousand-line limit it enforces and cannot exempt, and this is one whole tool's worth of shape
//! rather than a share of lines - the same split `sutura-mcp`'s own `wire::catalog` already made
//! for the mirror-image reason.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sutura_app::catalog_budget::{
    MAX_CATALOG_LISTING_BYTES, MAX_OMITTED_NAMES, MalformedNamesCursor, fill_to_budget, json_len, omission_reserve,
};
use sutura_app::prompt::CatalogProse;
use sutura_domain::catalog::{Lineage, Siblings};
use sutura_domain::model::{Grain, MetricName, ModelName};
use sutura_domain::pinned::view::ScopedView;

use super::{ProvenanceBody, bundle_body};

/// What this catalog defines.
///
/// # Why a structured surface reads the prose setting at all
///
/// `prompt.catalog_prose: omitted` is not a mitigation for the forgery `docs/adr/0022` is about -
/// `serde` owns the field boundary here, so a description cannot cross one whatever it spells, and
/// this body escapes nothing. It is a decision about **who may put words in front of an agent**: an
/// operator whose catalog authors are not the people who decide what their agents are told drops the
/// prose, and a description that still reached an agent through a second transport would make that
/// setting a statement about one surface rather than about the deployment. So the omission is
/// honoured wherever the prose is carried, and the escaping stays where the delimiter is.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct CatalogBody {
    provenance: ProvenanceBody,
    /// Which way the operator's `prompt.catalog_prose` setting points, so an absent description is a
    /// fact a client can read rather than one it has to infer.
    ///
    /// The operator's own spelling, echoed rather than translated, which is what keeps this body and
    /// the settings file from acquiring two vocabularies for one decision - the value is
    /// `sutura_config::CatalogProse::as_str`, so a third spelling cannot appear here without
    /// appearing in the settings parser too. It reads `quoted` on a surface that quotes nothing
    /// because the word names the SETTING and not this renderer.
    catalog_prose: &'static str,
    /// Held to [`MAX_CATALOG_LISTING_BYTES`] the same way `sutura-mcp`'s physical-schema listing is: a
    /// metric is carried whole or left out and named in [`Self::omitted_metrics`], never truncated
    /// mid-metric.
    metrics: Vec<MetricBody>,
    /// Metrics that exist and are visible, but were left out of [`Self::metrics`] to hold this
    /// listing under [`MAX_CATALOG_LISTING_BYTES`]. Each entry carries both the metric AND its model,
    /// as a structured [`OmittedMetric`] rather than a joined string, reachable with `?metric=`
    /// directly, with no need to parse out which part of a string is the model. Capped at
    /// [`MAX_OMITTED_NAMES`] entries; [`Self::omitted_metrics_more`] carries the true count past that
    /// cap.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    omitted_metrics: Vec<OmittedMetric>,
    /// How many more metrics were left out of [`Self::omitted_metrics`] than that list names. A
    /// separate field rather than a trailing `"...and N more"` string in the name list, so a client
    /// reading names does not have to recognize a sentinel entry as something other than a name.
    #[serde(skip_serializing_if = "is_zero")]
    omitted_metrics_more: usize,
    /// A queried discovery-only model's exact dataset name and physical metadata.
    #[serde(skip_serializing_if = "Option::is_none")]
    discovery_model: Option<DiscoveryModelBody>,
    /// True when the queried discovery model did not fit this body's shared byte bound.
    #[serde(skip_serializing_if = "is_false")]
    discovery_model_omitted: bool,
    /// A queried model's own description, tags and glossary terms, for a model that is not
    /// metadata-only; its metrics do not carry them. Descriptive only: it never changes which models, plans or results a caller sees.
    #[serde(skip_serializing_if = "Option::is_none")]
    model_metadata: Option<ModelMetadataBody>,
    /// True when the queried model's metadata did not fit what the metrics left of this body's shared
    /// byte bound.
    #[serde(skip_serializing_if = "is_false")]
    model_metadata_omitted: bool,
    /// The catalog's own knowledge - glossary, caveats, terms recorded as undefined and worked
    /// examples - as text, the same text the agent surface's `describe_catalog` returns for this
    /// caller.
    ///
    /// Narrowed to what this caller may see: a note about a metric outside its view is absent, and
    /// the text says the withheld part is withheld rather than empty. Note bodies follow
    /// `catalog_prose`. Descriptive only - no field of a question takes anything from it.
    knowledge: String,
}

/// One metric, as much of it as a caller needs to ask a valid question.
///
/// Descriptive content only. Nothing here selects, widens or parameterizes what executes - the
/// catalog port takes no request context and cannot - so this is a reader's view of a pinned
/// bundle rather than an input to one.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct MetricBody {
    name: String,
    /// The model this metric is defined over - the value `?model=` takes to narrow this same
    /// listing, or to read that model's own physical detail where a transport exposes one. The only
    /// place this name is carried next to a metric.
    model: String,
    /// The column the answer carries this metric under, present only when it is not `name`.
    #[serde(skip_serializing_if = "Option::is_none")]
    answer_label: Option<String>,
    /// The author's own prose, or absent where the operator omitted it.
    ///
    /// `Option` rather than an empty string, because *this deployment ships no catalog prose* and
    /// *this metric's description is empty* are different facts, and a client rendering the second
    /// for the first would report an operator's decision as a catalog defect. `catalog_prose` on the
    /// body is what says which an absence is.
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// Coarsest first, which is the order an anchor is checked at.
    grains: Vec<String>,
    dimensions: Vec<DimensionBody>,
}

/// One metric left out of [`CatalogBody::metrics`] to hold the body under its shared budget.
///
/// Both names together, so `?metric=<name>` is reachable without a client first discovering, by
/// some other means, which model this metric belongs to.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct OmittedMetric {
    metric: String,
    model: String,
}

/// One metric's name and owning model, as a `names=true` index entry - nothing else, since this
/// index exists only to make a name reachable past [`MAX_OMITTED_NAMES`], not to describe what the
/// metric holds. The metrics-side mirror of `sutura-mcp`'s `names_index::MetricNameEntry`.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct MetricNameBody {
    name: String,
    model: String,
}

/// One model's name and table in the names-only index.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct ModelNameBody {
    name: String,
    table: String,
}

/// `GET /catalog?names=true`'s answer: a names-only, paged index of every model and metric this
/// caller may see, matching `sutura-mcp`'s `describe_catalog(names: true)`.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct CatalogNamesBody {
    provenance: ProvenanceBody,
    /// Model names are emitted first, in `BTreeMap` order, and share the same cursor and byte bound
    /// with the metric names that follow.
    model_names: Vec<ModelNameBody>,
    metric_names: Vec<MetricNameBody>,
    /// The cursor to pass as `?after=` to continue this index - absent once every matching model
    /// and metric name has been returned. It uses `model:<name>` for the model half and
    /// `metric:<name>` for the metric half, matching `sutura-mcp`.
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<String>,
}

/// The real worst-case byte cost of this body's fixed envelope - the provenance plus a `next` cursor
/// at [`sutura_domain::model::MAX_IDENTIFIER_LEN`], measured by serializing an actual empty-entries
/// skeleton rather than guessed, since a guess drifts the moment this shape changes.
impl CatalogNamesBody {
    /// `after`, when given, must be a cursor this index returned. It uses the same sequential model
    /// then metric walk and [`sutura_app::catalog_budget::NamesCursor`] wire form as `sutura-mcp`.
    pub fn of(view: &ScopedView<'_>, after: Option<&str>, model_prefix: Option<&str>) -> Result<Self, MalformedNamesCursor> {
        let (model_page, metric_page, next) =
            sutura_app::catalog_budget::names_index_page(view.models(), view.metrics(), after, model_prefix)?;
        let model_names = model_page
            .into_iter()
            .map(|model| ModelNameBody {
                name: String::from(model.name().as_str()),
                table: model.table().to_string(),
            })
            .collect();
        let metric_names = metric_page
            .into_iter()
            .map(|metric| MetricNameBody {
                name: String::from(metric.name().as_str()),
                model: String::from(metric.model().as_str()),
            })
            .collect();
        Ok(Self {
            provenance: bundle_body(view.pinned()),
            model_names,
            metric_names,
            next: next.map(|cursor| cursor.to_string()),
        })
    }
}

/// One dimension of one metric.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct DimensionBody {
    name: String,
    /// The column the answer carries this dimension under, present only when it is not `name`.
    #[serde(skip_serializing_if = "Option::is_none")]
    answer_label: Option<String>,
    /// The author's own prose, or absent where the operator omitted it. See [`MetricBody`].
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// Whether this dimension can be filtered on as well as grouped by.
    filterable: bool,
    /// The values a filter may use, when the catalog declares a set. Absent means the dimension is
    /// groupable and not filterable.
    #[serde(skip_serializing_if = "Option::is_none")]
    allowed_values: Option<Vec<String>>,
}

impl CatalogBody {
    /// The reader's view of a caller-scoped catalog, under the prose setting this deployment was
    /// started with.
    ///
    /// **Takes a [`ScopedView`], never a bare `&PinnedDefinitions`** - `docs/adr/0028`. A metric
    /// outside the view is not in `metrics` below, so advertisement and invocation cannot disagree
    /// about which metrics exist; the provenance still names the whole bundle's version and digest,
    /// because that is what `docs/adr/0028` says the digest continues to identify.
    ///
    /// **The knowledge is not scoped here.** It is rendered by `sutura_app::prompt::catalog_knowledge`
    /// over the same view, the function the agent surface's catalog tool calls, so both transports
    /// apply one visibility rule and this body holds no second copy of it.
    ///
    /// **A named constructor rather than a `From`, and the argument is the reason.**
    /// `CatalogProse::default()` is `Quoted`, so a conversion reachable without the setting fails
    /// OPEN: it ships the prose of a deployment that asked for none, which is the defect this
    /// function exists to close. A second argument cannot be left out.
    ///
    /// **`model` narrows `metrics` to the ones tied to that model.** A metadata-only model also
    /// carries its exact source dataset name, tags and physical columns; a model that is not metadata-only
    /// carries its description, tags and glossary terms as `model_metadata`, spent after the metrics from what
    /// they leave. Absent, the whole view's
    /// metrics are rendered, held to [`MAX_CATALOG_LISTING_BYTES`] together with any discovery model
    /// detail. A model's physical columns appear only when that model was requested,
    /// and are carried whole or marked `discovery_model_omitted` when the shared bound cannot hold it;
    /// `model_metadata` follows the same rule under `model_metadata_omitted`.
    /// `model` naming nothing this caller may see is this function's caller's own job to refuse
    /// before reaching it - see `crate::routes::v1::catalog::catalog`.
    ///
    /// **`metric` narrows to that one metric's own entry, emitted whole regardless of
    /// [`MAX_CATALOG_LISTING_BYTES`]** - it names exactly one thing to read back, not a listing, the
    /// same choice `sutura-mcp`'s `CatalogContent::of_with_physical_schema` makes for its own
    /// `metric` argument. `model` and `metric` together is this function's caller's own job to
    /// refuse, same as an unknown name.
    ///
    /// **One shared [`MAX_CATALOG_LISTING_BYTES`] budget for the whole body**: the fixed parts
    /// (`provenance`, `catalog_prose`, `knowledge`) are measured first and subtracted, and only what
    /// remains goes to the metrics pool - see that constant's own doc.
    #[must_use]
    pub fn of(
        view: &ScopedView<'_>,
        prose: sutura_config::CatalogProse,
        model: Option<&ModelName>,
        metric: Option<&MetricName>,
        model_prefix: Option<&str>,
    ) -> Self {
        // Exhaustive rather than `is_quoted()` in an `if`: a question asked of one variant reads every
        // future spelling as the `else`, and on this setting the `else` withholds prose nobody asked
        // to withhold. The app crate's own type is what `catalog_knowledge` takes, so one mapping
        // serves the descriptions here and the knowledge below.
        let shared = match prose {
            sutura_config::CatalogProse::Quoted => CatalogProse::Quoted,
            sutura_config::CatalogProse::Omitted => CatalogProse::Omitted,
        };
        let quoted = shared.is_quoted();
        let provenance = bundle_body(view.pinned());
        let knowledge = sutura_app::prompt::catalog_knowledge(view, shared);
        let base_fixed_cost = serde_json::to_vec(&provenance).map_or(0, |bytes| bytes.len())
            + serde_json::to_string(prose.as_str()).map_or(0, |text| text.len())
            + serde_json::to_string(&knowledge).map_or(0, |text| text.len());
        let queried = model.and_then(|name| view.model(name));
        // One `map_or_else` with disjoint arms, so a model's discovery body and its metadata cannot both be emitted.
        let (discovery, candidate) = queried.map_or((None, None), |model| {
            model.metadata_name().map_or_else(
                || (None, model_metadata_body(model, quoted)),
                |dataset| (Some(discovery_model_body(model, dataset, quoted, view)), None),
            )
        });
        // A discovery model is spent before the metrics, out of their share. A model's own metadata is
        // spent after them, from what they leave - it never costs a metric its place - and only the
        // flag that says it was left out is held back up front.
        let Bounded {
            body: discovery_model,
            omitted: discovery_model_omitted,
            cost: discovery_cost,
        } = bounded(discovery, base_fixed_cost);
        let flag_reserve = candidate.as_ref().map_or(0, |_| OMITTED_FLAG_BYTES);
        let fixed_cost = base_fixed_cost + discovery_cost + flag_reserve;
        let all_metrics: Vec<MetricBody> = view
            .metrics()
            .filter(|m| model.is_none_or(|name| m.model() == name))
            .filter(|m| metric.is_none_or(|name| m.name() == name))
            .filter(|m| model_prefix.is_none_or(|prefix| m.model().as_str().starts_with(prefix)))
            .map(|m| MetricBody {
                name: String::from(m.name().as_str()),
                model: String::from(m.model().as_str()),
                answer_label: m.renamed_answer_label().map(|label| String::from(label.as_str())),
                description: quoted.then(|| String::from(m.description())),
                grains: {
                    let mut grains: Vec<Grain> = m.grains().iter().copied().collect();
                    grains.sort_unstable_by(|a, b| b.cmp(a));
                    grains.into_iter().map(|grain| String::from(grain.as_str())).collect()
                },
                dimensions: m
                    .dimensions()
                    .values()
                    .map(|dimension| DimensionBody {
                        name: String::from(dimension.name().as_str()),
                        answer_label: dimension.renamed_answer_label().map(|label| String::from(label.as_str())),
                        description: quoted.then(|| String::from(dimension.description())),
                        filterable: dimension.is_filterable(),
                        allowed_values: dimension
                            .allowed_values()
                            .map(|values| values.iter().map(|value| String::from(value.as_str())).collect()),
                    })
                    .collect(),
            })
            .collect();
        let metric_cost = |m: &MetricBody| json_len(m) + 1;
        let (metrics, omitted_metrics, omitted_metrics_more, claimed) = if metric.is_some() {
            (all_metrics, Vec::new(), 0, 0)
        } else {
            // Sized from the REAL candidates about to be weighed, not a worst-case identifier
            // length - see `omission_reserve`'s own doc. `+1` per entry for the JSON array's own
            // comma separator; `metric_cost` below gets the same "+1" so the array as a whole can
            // never cost more than the sum of what `fill_to_budget` charged for it.
            let reserve = omission_reserve(&all_metrics, |m| {
                json_len(&OmittedMetric {
                    metric: m.name.clone(),
                    model: m.model.clone(),
                }) + 1
            });
            let remaining = MAX_CATALOG_LISTING_BYTES.saturating_sub(fixed_cost).saturating_sub(reserve);
            let (included, omitted_names, omitted_count) =
                fill_to_budget(all_metrics, remaining, MAX_OMITTED_NAMES, metric_cost, |m| OmittedMetric {
                    metric: m.name.clone(),
                    model: m.model.clone(),
                });
            let more = omitted_count.saturating_sub(omitted_names.len());
            let claimed = reserve + included.iter().map(metric_cost).sum::<usize>();
            (included, omitted_names, more, claimed)
        };
        let (model_metadata, model_metadata_omitted) = admit(candidate, base_fixed_cost + discovery_cost + claimed);
        Self {
            provenance,
            catalog_prose: prose.as_str(),
            metrics,
            omitted_metrics,
            omitted_metrics_more,
            discovery_model,
            discovery_model_omitted,
            model_metadata,
            model_metadata_omitted,
            knowledge,
        }
    }
}

/// One discovery-only dataset and its decoded physical fields, included only on a matching model lookup.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct DiscoveryModelBody {
    name: String,
    dataset: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    terms: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    owners: Vec<String>,
    #[serde(skip_serializing_if = "Lineage::is_empty")]
    #[schema(value_type = Object)]
    lineage: Lineage,
    #[serde(skip_serializing_if = "Siblings::is_empty")]
    #[schema(value_type = Object)]
    siblings: Siblings,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    structured_properties: Vec<StructuredPropertyBody>,
    #[serde(flatten)]
    view_facets: ViewFacetsBody,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(flatten)]
    facets: facets::FacetsBody,
    columns: Vec<DiscoveryColumnBody>,
}

/// One structured property of a discovery-only dataset: its name and its bounded display values.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct StructuredPropertyBody {
    name: String,
    values: Vec<String>,
}

/// One decoded field path from a discovery-only dataset.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct DiscoveryColumnBody {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    nullable: Option<bool>,
    #[serde(skip_serializing_if = "core::ops::Not::not")]
    primary_key: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    terms: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

fn discovery_model_body(
    model: &sutura_domain::catalog::Model,
    dataset: &sutura_domain::model::MetadataName,
    quoted: bool,
    view: &ScopedView<'_>,
) -> DiscoveryModelBody {
    let columns = model
        .columns()
        .map(|column| DiscoveryColumnBody {
            name: column.name().as_str().to_owned(),
            data_type: None,
            nullable: None,
            primary_key: false,
            terms: Vec::new(),
            tags: Vec::new(),
            description: (quoted && !column.description().is_empty()).then(|| column.description().to_owned()),
        })
        .chain(model.metadata_columns().iter().map(|column| DiscoveryColumnBody {
            name: column.name().as_str().to_owned(),
            data_type: column.data_type().map(str::to_owned),
            nullable: column.nullable(),
            primary_key: column.is_primary_key(),
            terms: if quoted {
                column.terms().map(str::to_owned).collect()
            } else {
                Vec::new()
            },
            tags: column.tags().map(str::to_owned).collect(),
            description: if quoted {
                column.description().map(str::to_owned)
            } else {
                None
            },
        }))
        .collect();
    DiscoveryModelBody {
        name: model.name().as_str().to_owned(),
        dataset: dataset.as_str().to_owned(),
        tags: display_tags(model),
        terms: if quoted { model.terms().to_vec() } else { Vec::new() },
        owners: if quoted { model.owners().to_vec() } else { Vec::new() },
        lineage: model.lineage().visible_in(view),
        siblings: model.siblings().visible_in(view),
        structured_properties: if quoted {
            model
                .structured_properties()
                .iter()
                .map(|property| StructuredPropertyBody {
                    name: property.name().to_string(),
                    values: property.values().to_vec(),
                })
                .collect()
        } else {
            Vec::new()
        },
        view_facets: ViewFacetsBody::of(model.view_facets(), quoted),
        description: (quoted && !model.description().is_empty()).then(|| model.description().to_owned()),
        facets: facets::FacetsBody::of(&model.facets().visible_in(view), quoted),
        columns,
    }
}

/// `serde(skip_serializing_if)` for `omitted_metrics_more` - zero means every omitted metric (if
/// any) is already named, so the field is dropped rather than serialized as a bare `0`.
///
/// `serde`'s `skip_serializing_if` calls this with `&usize`, so neither the signature nor its
/// by-reference argument is this function's choice to make.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    clippy::missing_const_for_fn,
    reason = "signature is fixed by serde's skip_serializing_if contract"
)]
fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "signature is fixed by serde's skip_serializing_if contract"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// A `model` query parameter that parses but names no model this caller may see - whether it does
/// not exist at all or exists outside this caller's granted audiences is not distinguished, for the
/// same reason [`ScopedView::model`] folds both into one `None`: a message that told the two apart
/// would disclose a restricted model's existence to a caller who was never granted it.
///
/// **Neither [`crate::problem::Failure`] nor [`crate::problem::ProblemBody`], and not
/// [`super::RefusalBody`] either.** This is not a system failure - the request was fine and nothing
/// upstream is unwell - and it is not a governance refusal of a *question*: reading the catalog
/// produces no [`sutura_domain::query::ToolOutcome`], so there is no [`sutura_domain::query::RefusalReason`]
/// variant to carry it, and manufacturing one would put a listing's absence into the enum that a
/// query's own refusals are audited through. `sutura-mcp`'s `server::describe::unknown_model` makes
/// the identical call for the identical reason, as its own ad hoc `ErrorData` outside both
/// `ToolOutcome` and this crate's audited refusal path.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct UnknownCatalogNameBody {
    /// A stable code, the same shape as [`crate::problem::ProblemBody::code`] so a client already
    /// branching on one field keeps doing so here.
    code: &'static str,
    detail: String,
}

impl UnknownCatalogNameBody {
    pub(crate) fn of(name: &ModelName) -> Self {
        Self {
            code: "model_unknown",
            detail: format!("this catalog defines no model called `{name}`"),
        }
    }

    /// The identical non-disclosing fold as [`Self::of`], for a `metric` query parameter instead of
    /// `model` - still this type, rather than a second one, since the two carry the same shape and
    /// the same status.
    ///
    /// **`catalog_metric_unknown`, not `metric_unknown`.** `sutura_domain::query::RefusalReason::MetricUnknown`
    /// already renders as `metric_unknown` for a QUESTION naming a metric the catalog does not
    /// define - a different surface, reached through `/v1/query`, audited through
    /// `ToolOutcome::Refusal`. This 404 is a LISTING lookup with no such refusal behind it; the two
    /// codes must stay distinct so a client branching on `code` cannot be handed the same string for
    /// two different doors. `model_unknown` has no such collision - no `RefusalReason` variant names
    /// a model - so it keeps its plain name.
    pub(crate) fn of_metric(name: &MetricName) -> Self {
        Self {
            code: "catalog_metric_unknown",
            detail: format!("this catalog defines no metric called `{name}`"),
        }
    }
}

impl IntoResponse for UnknownCatalogNameBody {
    fn into_response(self) -> Response {
        // `private, no-store` is DEFENCE IN DEPTH, not the control that keeps the two cases
        // indistinguishable - the fold two callers above is what does that, by sending the same
        // code and the same detail shape for "does not exist" and "exists outside your grant"
        // alike. The header exists on top of that fold so a shared proxy between this deployment
        // and its callers is never the thing that lets one caller's probe read back what another
        // caller's request produced, should the fold ever regress.
        (
            StatusCode::NOT_FOUND,
            [(axum::http::header::CACHE_CONTROL, "private, no-store")],
            Json(self),
        )
            .into_response()
    }
}

/// `GET /catalog/status`'s answer: a catalog-agnostic count of what the last load or refresh
/// dropped, by reason - `github.com/telekom/sutura#2138` part d.
///
/// Its own wire type rather than a `#[derive(utoipa::ToSchema)]` on
/// [`sutura_domain::pinned::CatalogLoadStatus`] itself: `sutura-domain` may depend on `serde` and
/// `thiserror` and nothing else, this crate's own module documentation (`crate::wire`) says why,
/// and a `ToSchema` derive would be a wire-format dependency reaching into the hexagon's interior.
/// `counts`' key becomes an owned `String` here rather than the domain's `&'static str`, because
/// `utoipa::ToSchema` has no map-key-is-a-string-literal shape to derive and the wire layer is
/// already the place a field is allowed to be a plainer type than its domain counterpart.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct CatalogStatusBody {
    /// How many elements were dropped in total, across every reason, as of the last load or
    /// refresh. Zero for a catalog that dropped nothing - including one with no concept of a
    /// drop at all; see [`sutura_domain::pinned::CatalogLoadStatus`]'s own documentation for why
    /// the two are not told apart here.
    #[schema(example = 0)]
    total: usize,
    /// How many were dropped per reason, keyed by the adapter's own stable reason code (e.g. a
    /// `DataHub` `SkipReason::code`). Absent reasons are absent keys, not zero-valued ones.
    counts: std::collections::BTreeMap<String, usize>,
    /// The same skips by what each cost the catalog: `dataset_left_out`, `dataset_degraded`,
    /// `other_element_left_out` or `other_element_degraded`. Absent effects are absent keys.
    effects: std::collections::BTreeMap<String, usize>,
    /// How many models the composed bundle actually kept, as of the last load - `models: 0`
    /// alongside a nonzero `total` is exactly the degraded-but-not-refused state
    /// `github.com/telekom/sutura#2142` asked this route show, rather than leaving it only
    /// inferable from `GET /catalog` coming back empty.
    #[schema(example = 0)]
    models: usize,
    /// Each catalog's own model count and skip counts, for a `Mixed` deployment -
    /// `github.com/telekom/sutura#2147`. Empty for a single-kind deployment, where `total` and
    /// `models` above already tell the whole story; see
    /// [`sutura_domain::pinned::PerCatalogStatus`] for why only `Mixed` names its catalogs
    /// individually.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    per_catalog: Vec<PerCatalogStatusBody>,
}

impl CatalogStatusBody {
    pub(crate) fn with_per_catalog(
        status: &sutura_domain::pinned::CatalogLoadStatus,
        per_catalog: &[sutura_domain::pinned::PerCatalogStatus],
    ) -> Self {
        Self {
            total: status.total(),
            counts: status
                .counts()
                .iter()
                .map(|(&reason, &count)| (String::from(reason), count))
                .collect(),
            effects: effects_of(status),
            models: status.models(),
            per_catalog: per_catalog.iter().map(PerCatalogStatusBody::of).collect(),
        }
    }
}

/// One named catalog's own slice of [`CatalogStatusBody::per_catalog`] -
/// `github.com/telekom/sutura#2147`.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct PerCatalogStatusBody {
    /// The catalog's own configured name.
    name: String,
    /// Exact, the same value a merged [`CatalogStatusBody::total`] would report for this catalog
    /// alone.
    #[schema(example = 0)]
    total: usize,
    /// This catalog's own per-reason skip counts.
    counts: std::collections::BTreeMap<String, usize>,
    /// How many models this one catalog kept.
    #[schema(example = 0)]
    models: usize,
    /// `true` when this catalog had something to load but kept zero models - see
    /// [`sutura_domain::pinned::PerCatalogStatus::degraded`].
    degraded: bool,
}

impl PerCatalogStatusBody {
    fn of(entry: &sutura_domain::pinned::PerCatalogStatus) -> Self {
        Self {
            name: String::from(entry.name()),
            total: entry.status().total(),
            counts: entry
                .status()
                .counts()
                .iter()
                .map(|(&reason, &count)| (String::from(reason), count))
                .collect(),
            models: entry.status().models(),
            degraded: entry.degraded(),
        }
    }
}

/// One dropped element, as `GET /catalog/status/detail` names it - URN, platform, element path and
/// the typed reason's stable code, every field a plain string because this is already the wire
/// layer. See [`CatalogStatusDetailBody`] for why this is a separate route rather than a field on
/// [`CatalogStatusBody`].
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct OffenderBody {
    /// The dropped element's own identity - a dataset or metric URN, or a best-effort rendering of
    /// one this process could not parse.
    urn: String,
    /// The source platform, when the element named one.
    platform: Option<String>,
    /// The element path inside the entity (a column, a dimension, a relationship endpoint), when
    /// the drop was that specific.
    element: Option<String>,
    /// The typed [`sutura_catalog_datahub`-style `SkipReason`]'s stable code - the same string
    /// `CatalogStatusBody::counts` keys its tally by, repeated here per offender.
    reason: String,
    /// What the drop cost the catalog, as [`CatalogStatusBody::effects`] names it; `null` for a
    /// catalog kind that states none.
    effect: Option<String>,
}

/// `GET /catalog/status/detail`'s answer: the same drop [`CatalogStatusBody`] counts, named per
/// element - `github.com/telekom/sutura#2138` part d.
///
/// **A sibling route, not a field.** Both answer the identical [`sutura_domain::pinned::CatalogLoadStatus`];
/// this one additionally renders [`sutura_domain::pinned::CatalogLoadStatus::offenders`], and it is
/// reachable only under `sutura_app::Capability::DescribeCatalogStatusDetail`'s own scope. Folding
/// the two into one response gated by response-shape-varies-by-scope would mean one capability maps
/// to more than one disclosure, which is the invariant `crate::capability`'s own documentation holds
/// everywhere else - a sibling route keeps "one capability, one route" true here too.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub struct CatalogStatusDetailBody {
    /// Exact, the same value [`CatalogStatusBody::total`] reports.
    #[schema(example = 0)]
    total: usize,
    /// Exact, the same value [`CatalogStatusBody::counts`] reports.
    counts: std::collections::BTreeMap<String, usize>,
    /// Exact, the same value [`CatalogStatusBody::effects`] reports.
    effects: std::collections::BTreeMap<String, usize>,
    /// Up to [`sutura_domain::pinned::CatalogLoadStatus::offenders`]'s own bound - never a mirror of
    /// every drop. See `truncated` for whether more exist than are listed here.
    offenders: Vec<OffenderBody>,
    /// `true` when `total` exceeds `offenders.len()` - there were more drops than this bounded list
    /// retains, and which specific ones is not reconstructable from this response.
    truncated: bool,
}

impl CatalogStatusDetailBody {
    pub(crate) fn of(status: &sutura_domain::pinned::CatalogLoadStatus) -> Self {
        let offenders: Vec<OffenderBody> = status
            .offenders_by_reason()
            .into_values()
            .flatten()
            .map(|offender| OffenderBody {
                urn: offender.urn().to_owned(),
                platform: offender.platform().map(ToOwned::to_owned),
                element: offender.element().map(ToOwned::to_owned),
                reason: offender.reason().to_owned(),
                effect: offender.effect().map(|effect| effect.code().to_owned()),
            })
            .collect();
        Self {
            total: status.total(),
            counts: status
                .counts()
                .iter()
                .map(|(&reason, &count)| (String::from(reason), count))
                .collect(),
            effects: effects_of(status),
            truncated: offenders.len() < status.total(),
            offenders,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use sutura_app::catalog_budget::{MAX_CATALOG_LISTING_BYTES, MAX_OMITTED_NAMES};
    use sutura_domain::capabilities::MetadataCapabilities;
    use sutura_domain::catalog::{Audience, Definitions, Description, Metric, Model};
    use sutura_domain::knowledge::Knowledge;
    use sutura_domain::measure::{AggregatedColumn, Measure, Term};
    use sutura_domain::model::{Aggregate, Grain, MetricName, ModelName, TableName};
    use sutura_domain::pinned::view::ScopedView;
    use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

    use super::CatalogBody;
    use crate::testing::{column, description, source};

    mod budget_pin;

    /// `count` metrics over one model, each described at `description_bytes` - large enough that a
    /// handful already dwarfs the shared catalog budget, small enough that `count` of them stays
    /// under `Definitions::assemble`'s own whole-bundle size limit - the same two-knob shape
    /// `sutura-mcp`'s own budget fixture uses, built from this crate's own test helpers rather than
    /// copied from theirs.
    fn bundle_with_many_metrics(count: usize, description_bytes: usize) -> PinnedDefinitions {
        let amount = column("amount_cents");
        let model = Model::new(
            ModelName::parse("orders").expect("a test model is a model"),
            source(),
            TableName::parse("orders").expect("a test table is a table"),
            BTreeSet::from([amount.clone()]),
            description("Orders, one row per order."),
        );
        let long = Description::parse("x".repeat(description_bytes)).expect("the generated description is a description");
        let metrics = (0..count)
            .map(|index| {
                Metric::new(
                    MetricName::parse(format!("metric_{index:03}")).expect("a generated test metric name is a name"),
                    ModelName::parse("orders").expect("a test model is a model"),
                    Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, amount.clone()))),
                    Vec::new(),
                    amount.clone(),
                    BTreeSet::from([Grain::Day]),
                    Vec::new(),
                    None,
                    long.clone(),
                    Audience::Open,
                )
                .expect("no dimensions to duplicate")
            })
            .collect();
        let definitions = Definitions::assemble(vec![model], vec![], metrics).expect("the generated test bundle is consistent");
        PinnedDefinitions::pin(
            DefinitionVersion::parse("test-1").expect("a test version is a version"),
            definitions.clone(),
            Knowledge::none(),
            ContributionManifest::single(
                source(),
                Contribution::of(MetadataCapabilities::produced(&definitions, &Knowledge::none())),
            ),
        )
        .expect("the generated test definitions hash")
    }

    /// Enough metrics that the listing crosses [`MAX_CATALOG_LISTING_BYTES`]: whole metrics survive
    /// up to the bound, the rest come back as structured `{metric, model}` entries under
    /// `omitted_metrics`, and the WHOLE serialized body - the thing a caller actually receives,
    /// including every byte the omission list itself costs - stays under the same shared bound.
    #[test]
    fn an_over_bound_catalog_body_carries_structured_omissions_and_stays_under_the_shared_bound() {
        const METRIC_COUNT: usize = 40;
        let bundle = bundle_with_many_metrics(METRIC_COUNT, 4000);
        let view = ScopedView::everything(&bundle);
        let body = CatalogBody::of(&view, sutura_config::CatalogProse::Quoted, None, None, None);
        let json = serde_json::to_value(&body).expect("the catalog body serializes");
        let included = json["metrics"].as_array().expect("metrics is a list");
        let omitted = json["omitted_metrics"].as_array().expect("some metric was omitted");
        assert!(!included.is_empty(), "{json}");
        assert!(!omitted.is_empty(), "every metric fit - make the fixture bigger: {json}");
        assert_eq!(included.len() + omitted.len(), METRIC_COUNT, "{json}");
        assert!(json.get("omitted_metrics_more").is_none(), "{json}");
        for entry in omitted {
            assert!(entry["metric"].is_string(), "{entry}");
            assert_eq!(entry["model"], "orders", "an omitted metric must carry its model: {entry}");
        }
        let total_bytes = serde_json::to_vec(&body).expect("the catalog body serializes").len();
        assert!(
            total_bytes <= MAX_CATALOG_LISTING_BYTES,
            "the whole body overshot the shared bound ({total_bytes} bytes)"
        );
    }

    /// The omission-cap twin of the test above: enough metrics that the true count crosses
    /// [`MAX_OMITTED_NAMES`], so `omitted_metrics_more` must carry what the capped name list cannot
    /// - and the body stays under the shared bound even then.
    #[test]
    fn an_over_bound_catalog_body_with_more_than_the_omission_cap_carries_a_separate_count() {
        const METRIC_COUNT: usize = 400;
        let bundle = bundle_with_many_metrics(METRIC_COUNT, 1000);
        let view = ScopedView::everything(&bundle);
        let body = CatalogBody::of(&view, sutura_config::CatalogProse::Quoted, None, None, None);
        let json = serde_json::to_value(&body).expect("the catalog body serializes");
        let included = json["metrics"].as_array().expect("metrics is a list").len();
        let omitted = json["omitted_metrics"].as_array().expect("some metric was omitted");
        let truly_omitted = METRIC_COUNT - included;
        assert!(
            truly_omitted > MAX_OMITTED_NAMES,
            "make the fixture bigger - the omission list's own cap was never crossed: {included} included, {truly_omitted} omitted"
        );
        assert_eq!(
            omitted.len(),
            MAX_OMITTED_NAMES,
            "the omission list itself must stay capped: {json}"
        );
        let more = json["omitted_metrics_more"]
            .as_u64()
            .and_then(|more| usize::try_from(more).ok())
            .expect("the true omission count must be its own field once the name list is capped");
        assert_eq!(
            more,
            truly_omitted - MAX_OMITTED_NAMES,
            "the count field must carry what the name list could not: {json}"
        );
        let total_bytes = serde_json::to_vec(&body).expect("the catalog body serializes").len();
        assert!(
            total_bytes <= MAX_CATALOG_LISTING_BYTES,
            "the whole body overshot the shared bound ({total_bytes} bytes)"
        );
    }

    /// Two physical models, each owning its own metric - `model_prefix`'s own test fixture, mirroring
    /// `sutura-mcp`'s `TwoMetricOwningModelsCatalog`: the excluded model owns a metric of its own, so
    /// its absence is actually proven rather than restated because it never had anything to filter.
    fn bundle_with_two_metric_owning_models() -> PinnedDefinitions {
        let orders = Model::new(
            ModelName::parse("orders").expect("a test model is a model"),
            source(),
            TableName::parse("orders").expect("a test table is a table"),
            BTreeSet::from([column("amount_cents")]),
            description("Orders, one row per order."),
        );
        let customers = Model::new(
            ModelName::parse("customers").expect("a test model is a model"),
            source(),
            TableName::parse("customers").expect("a test table is a table"),
            BTreeSet::from([column("customer_id")]),
            description("Customers, one row per customer."),
        );
        let revenue = Metric::new(
            MetricName::parse("revenue").expect("a test metric is a metric"),
            ModelName::parse("orders").expect("a test model is a model"),
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount_cents")))),
            Vec::new(),
            column("amount_cents"),
            BTreeSet::from([Grain::Day]),
            Vec::new(),
            None,
            description("Revenue, in minor units."),
            Audience::Open,
        )
        .expect("no dimensions to duplicate");
        let customer_count = Metric::new(
            MetricName::parse("customer_count").expect("a test metric is a metric"),
            ModelName::parse("customers").expect("a test model is a model"),
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(
                Aggregate::Count,
                column("customer_id"),
            ))),
            Vec::new(),
            column("customer_id"),
            BTreeSet::from([Grain::Day]),
            Vec::new(),
            None,
            description("How many customers, counted once each."),
            Audience::Open,
        )
        .expect("no dimensions to duplicate");
        let definitions = Definitions::assemble(vec![orders, customers], vec![], vec![revenue, customer_count])
            .expect("the test bundle is consistent");
        PinnedDefinitions::pin(
            DefinitionVersion::parse("test-1").expect("a test version is a version"),
            definitions.clone(),
            Knowledge::none(),
            ContributionManifest::single(
                source(),
                Contribution::of(MetadataCapabilities::produced(&definitions, &Knowledge::none())),
            ),
        )
        .expect("the test definitions hash")
    }

    /// `model_prefix` narrows [`CatalogBody::of`]'s metrics pool to metrics whose own `model` starts
    /// with the prefix - `github.com/telekom/sutura#2083`'s HTTP-side parity for the same narrowing
    /// `sutura-mcp`'s `describe_catalog(model_prefix: ...)` already has.
    #[test]
    fn model_prefix_narrows_the_catalog_bodys_metrics() {
        let bundle = bundle_with_two_metric_owning_models();
        let view = ScopedView::everything(&bundle);
        let body = CatalogBody::of(&view, sutura_config::CatalogProse::Quoted, None, None, Some("ord"));
        let json = serde_json::to_value(&body).expect("the catalog body serializes");
        let metrics: Vec<&str> = json["metrics"]
            .as_array()
            .expect("metrics is a list")
            .iter()
            .map(|entry| entry["name"].as_str().expect("a name is a string"))
            .collect();
        assert_eq!(metrics, vec!["revenue"], "{json}");
    }

    /// `model_prefix` narrows [`super::CatalogNamesBody::of`]'s metrics pool the same way - the
    /// `names`-index twin of [`model_prefix_narrows_the_catalog_bodys_metrics`].
    #[test]
    fn model_prefix_narrows_the_catalog_names_bodys_metrics() {
        let bundle = bundle_with_two_metric_owning_models();
        let view = ScopedView::everything(&bundle);
        let body = super::CatalogNamesBody::of(&view, None, Some("ord")).expect("no after cursor was given");
        let json = serde_json::to_value(&body).expect("the names body serializes");
        let metrics: Vec<&str> = json["metric_names"]
            .as_array()
            .expect("metric_names is a list")
            .iter()
            .map(|entry| entry["name"].as_str().expect("a name is a string"))
            .collect();
        assert_eq!(metrics, vec!["revenue"], "{json}");
    }

    /// `github.com/telekom/sutura#2152` part b: [`super::CatalogStatusDetailBody::of`] groups its
    /// `offenders` by reason, so a rare reason's single offender survives alongside a common
    /// reason's own, separately-bounded group rather than being crowded out by encounter order.
    #[test]
    fn the_status_detail_bodys_offenders_are_grouped_by_reason() {
        let mut counts = std::collections::BTreeMap::new();
        counts.insert("invalid_column", 3);
        counts.insert("duplicate_model", 1);
        // Interleaved on purpose: a pass-through of encounter order would read
        // invalid_column, duplicate_model, invalid_column, invalid_column.
        let offenders = vec![
            sutura_domain::pinned::SkippedElement::new("urn:common:0", None, None, "invalid_column"),
            sutura_domain::pinned::SkippedElement::new("urn:rare:0", None, None, "duplicate_model"),
            sutura_domain::pinned::SkippedElement::new("urn:common:1", None, None, "invalid_column"),
            sutura_domain::pinned::SkippedElement::new("urn:common:2", None, None, "invalid_column"),
        ];
        let status = sutura_domain::pinned::CatalogLoadStatus::with_offenders(4, counts, offenders);

        let body = super::CatalogStatusDetailBody::of(&status);
        let json = serde_json::to_value(&body).expect("the detail body serializes");
        let reasons: Vec<&str> = json["offenders"]
            .as_array()
            .expect("offenders is a list")
            .iter()
            .map(|entry| entry["reason"].as_str().expect("reason is a string"))
            .collect();
        assert_eq!(
            reasons,
            vec!["duplicate_model", "invalid_column", "invalid_column", "invalid_column"],
            "offenders are grouped by reason code, alphabetically, not left in encounter order: {reasons:?}"
        );
        assert!(!json["truncated"].as_bool().expect("truncated is a bool"), "{json}");
    }
}

mod view_facets;
use view_facets::ViewFacetsBody;

#[cfg(test)]
#[path = "catalog/discovery_tests.rs"]
mod discovery_tests;

mod facets;

mod model_metadata;
mod status_effects;
use model_metadata::{Bounded, ModelMetadataBody, OMITTED_FLAG_BYTES, admit, bounded, display_tags, model_metadata_body};
use status_effects::effects_of;
