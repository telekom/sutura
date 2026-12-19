//! The catalog tool's handler, split off `server.rs` for the 1000-line cap `cargo xtask max-lines`
//! enforces - the same reason `crate::wire::catalog` is its own file. Everything here is reached
//! from exactly one match arm each, `Capability::DescribeCatalog` and `Capability::DescribeCatalogStatus`
//! in [`super::AgentSurface`]'s `ServerHandler::call_tool`.

use std::sync::Arc;

use rmcp::ErrorData;
use rmcp::model::{CallToolRequestParams, CallToolResult, ErrorCode};

use sutura_app::surface::Surface;

use super::{MalformedQuestion, RenderedCause, invalid};
use crate::wire::{CatalogStatusContent, DescribeCatalogArgs, DescribeCatalogStatusArgs};

/// The catalog tool's arguments: at most one of `model` or `metric`, never both.
///
/// **Parsed rather than ignored**, and the parse IS the check: `DescribeCatalogArgs` carries
/// `deny_unknown_fields`, so an arguments object naming `sql` or anything else this type does not
/// declare is a named parse error. A handler that skipped this would accept any object and quietly
/// answer, which is the shape that lets a caller believe it narrowed a listing it did not.
pub(super) fn catalog(request: CallToolRequestParams) -> Result<DescribeCatalogArgs, ErrorData> {
    let arguments = serde_json::Value::Object(request.arguments.unwrap_or_default());
    serde_json::from_value(arguments).map_err(|cause| invalid(&MalformedQuestion::NotAnObject { cause }))
}

/// The served bundle, as THIS caller's view, rendered as a tool result.
///
/// **No data system and no slot**: it reads the validated bundle being served, taken once for this
/// call, so a refresh that lands while it renders does not change what it renders. The same judgement
/// `sutura_http::routes::v1::catalog` makes, for the same reason. It is `async` only for
/// [`super::catalog::hidden_for`], which dials a source that narrows the catalog per caller and nothing else.
///
/// **The view is the caller's at this door - `docs/adr/0028`.** A caller sees only the metrics its
/// mapped audiences name, mirrored from `sutura_http::routes::v1::catalog`'s `CatalogBody::of(&view, …)`.
/// `scoped_for` reads an absent or process-owner caller as `Subject::TheDeploymentItself`, which
/// maps to the whole bundle, so an operator in stdio mode still sees exactly what they always saw;
/// a verified caller sees the bundle cut to their grant. That the renderer CANNOT skip the scope is
/// the point of taking `&ScopedView` rather than a bare `&PinnedDefinitions`.
///
/// **The `initialize.instructions` prompt goes through the same view.** `initialize` renders it
/// per caller with `sutura_app::prompt::render`, which takes a `&ScopedView` too, so its
/// metric list and knowledge sections withhold what this listing withholds. What neither scopes is
/// the operator's own text, which is deployment-wide by design.
///
/// **No audit record either, and that is deliberate rather than an omission.**
/// `sutura_domain::audit::CallRecord` records the outcome of a *question*, and this is not one - there
/// is no `ToolOutcome` to derive a record from and `Surface::definitions` writes none. So the
/// invariant *every outcome is recorded before it is returned* is untouched: this produces no outcome.
/// Whether reading the catalog is itself worth a record is a real question and the answer would be a
/// third `RecordedOutcome` variant, which is a change to what a record means rather than a field added
/// to one. A `model` that fails to parse or names nothing this caller may see is refused the same
/// way - a JSON-RPC error with no record - as [`super::no_established_caller`] and
/// [`super::not_granted`] already are: every refusal this handler can make before a `Surface` call is
/// reached shares that absence.
/// `names`'s own narrowing and paging knobs, bundled into one argument rather than four of
/// [`super::catalog::describe`]'s own parameters - `clippy.toml`'s `too-many-arguments-threshold` is 10, and
/// `describe` already spends seven on `service`/`context`/`prose`/`operator_instructions`/
/// `list_physical_schema`/`model`/`metric`; a fifth and sixth standalone parameter for the metrics
/// cursor would cross it for real, not by a stale `#[expect]` that never fired.
pub(super) struct NamesQuery<'a> {
    pub(super) model_prefix: Option<&'a str>,
    pub(super) names: bool,
    pub(super) after: Option<&'a str>,
}

/// A raw discovery dataset name that is shared by multiple visible models.
pub(super) fn ambiguous_model_identifier(identifier: &str) -> ErrorData {
    ErrorData::new(
        ErrorCode::INVALID_PARAMS,
        format!("the discovery dataset identifier `{identifier}` matches multiple visible models; use a model name"),
        None,
    )
}

/// A `model` argument that parses but names no model this caller may see - whether it does not exist
/// at all or exists outside this caller's granted audiences is not distinguished here, for the same
/// reason [`sutura_domain::pinned::view::ScopedView::model`] folds both into one `None`: a message
/// that told the two apart would disclose a restricted model's existence to a caller who was never
/// granted it.
pub(super) fn unknown_model(name: &sutura_domain::model::ModelName) -> ErrorData {
    ErrorData::new(
        ErrorCode::INVALID_PARAMS,
        format!("this catalog defines no model called `{name}`"),
        None,
    )
}

/// A `metric` argument that parses but names no metric this caller may see - the same
/// non-disclosing fold [`unknown_model`] does, for the same reason: a message that told "does not
/// exist" apart from "exists outside your grant" would disclose a restricted metric's existence to
/// a caller who was never granted it.
pub(super) fn unknown_metric(name: &sutura_domain::model::MetricName) -> ErrorData {
    ErrorData::new(
        ErrorCode::INVALID_PARAMS,
        format!("this catalog defines no metric called `{name}`"),
        None,
    )
}

/// `model` and `metric` given together - refused rather than one silently winning, since a caller
/// that sent both likely expected the narrower of the two and silently picking one would answer a
/// question nobody asked.
pub(super) fn model_and_metric_together() -> ErrorData {
    ErrorData::new(
        ErrorCode::INVALID_PARAMS,
        "give at most one of `model` and `metric`, not both",
        None,
    )
}

/// `names: true` given alongside `model` or `metric` - a different mode from either narrowing, not a
/// third narrowing stacked on top of them.
pub(super) fn names_incompatible_with_model_or_metric() -> ErrorData {
    ErrorData::new(
        ErrorCode::INVALID_PARAMS,
        "`names` is mutually exclusive with `model` and `metric`",
        None,
    )
}

/// `model_prefix` given alongside `model` or `metric` - both already narrow to one name or one
/// metric, so a prefix on top of either names nothing new.
pub(super) fn model_prefix_incompatible_with_model_or_metric() -> ErrorData {
    ErrorData::new(
        ErrorCode::INVALID_PARAMS,
        "`model_prefix` is mutually exclusive with `model` and `metric`",
        None,
    )
}

/// `after` given without `names: true` - a cursor into an index that was never asked for.
pub(super) fn after_requires_names() -> ErrorData {
    ErrorData::new(
        ErrorCode::INVALID_PARAMS,
        "`after` is only meaningful with `names: true`",
        None,
    )
}

/// `after` did not parse as a [`sutura_app::catalog_budget::NamesCursor`] - refused rather than read
/// as "start from the beginning", so a hand-typed or truncated value cannot silently restart a walk.
pub(super) fn malformed_names_cursor(error: &sutura_app::catalog_budget::MalformedNamesCursor) -> ErrorData {
    ErrorData::new(ErrorCode::INVALID_PARAMS, error.to_string(), None)
}

/// `model_prefix` given as the empty string - matches every name, which is already what omitting it
/// does, so an empty prefix is refused rather than silently accepted as a no-op a caller likely did
/// not intend.
pub(super) fn empty_model_prefix() -> ErrorData {
    ErrorData::new(ErrorCode::INVALID_PARAMS, "`model_prefix` must not be empty", None)
}

/// `describe_catalog_status` was given an argument. It names none: the caller's own key is text this
/// crate does not send back.
#[derive(Debug, thiserror::Error)]
#[error("this tool takes no arguments")]
struct TakesNoArguments;

/// `describe_catalog_status`'s whole handler - `github.com/telekom/sutura#2138` part d.
///
/// **No argument fields, no `Surface::definitions` call, no caller-scoped view.** The counts this answers
/// are a fact about the deployment's last load or refresh, not about any one caller's grant, so
/// unlike [`super::catalog::describe`] this never consults `context` - a count of what was dropped does not vary by
/// who is asking, and `Capability::DescribeCatalogStatus`'s own scope is what decides whether this
/// caller may ask for it at all.
///
/// The one argument shape is the empty object: anything else is refused, as [`catalog`] refuses an
/// undeclared field, with [`TakesNoArguments`] and not the parser's own text, which would echo the
/// caller's key. Serialization errors return a typed tool failure.
pub(super) fn status<S>(service: &Arc<S>, request: CallToolRequestParams) -> Result<CallToolResult, ErrorData>
where
    S: Surface,
{
    let arguments = serde_json::Value::Object(request.arguments.unwrap_or_default());
    let DescribeCatalogStatusArgs {} =
        serde_json::from_value(arguments).map_err(|_refused| RenderedCause::outer_only(&TakesNoArguments).into_error_data())?;
    let content = CatalogStatusContent::with_per_catalog(&service.catalog_status(), &service.per_catalog_status());
    Ok(super::outcome::success(&content, content.as_text()))
}
