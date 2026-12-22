//! Apache Ossie semantic models compiled into certified metrics.
//!
//! The marketplace lists Ossie documents next to its contracts. A metric is read only when it is one
//! aggregate over one field of a dataset that resolves to a loaded, executable model. Anything else
//! is skipped and counted; a document about no loaded model is skipped and counted.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sutura_domain::catalog::{AnswerLabel, Audience, Metric, MetricIdentity};
use sutura_domain::model::{Grain, IdentifierDialect, MetricName, ModelName};

use crate::catalog::CatalogError;
use crate::report::{Report, SkipReason};

pub mod expression;

use expression::{AggregateRef, ExpressionError, FieldRef};

const VENDOR: &str = "ENTROPY_DATA";
const DIALECT: &str = "OSSIE_SQL_2026";
/// Grains offered when a metric's extension names none: every calendar grain the time column can be
/// bucketed to.
const DEFAULT_GRAINS: [Grain; 5] = [Grain::Day, Grain::Week, Grain::Month, Grain::Quarter, Grain::Year];

/// A loaded, executable model a dataset can resolve to, keyed by `(contract id, schema name)`.
#[derive(Debug)]
pub(crate) struct Executable {
    pub(crate) model: ModelName,
    pub(crate) dialect: IdentifierDialect,
    pub(crate) columns: BTreeSet<String>,
}

/// A document's datasets by name, each with the model it resolved to.
type Datasets<'a> = BTreeMap<&'a str, (&'a Dataset, &'a Executable)>;
type Compiled<'a> = (MetricName, Definition<'a>);

pub(crate) type Executables = BTreeMap<(String, String), Executable>;

/// Why one Ossie metric is not compiled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MetricRefusal {
    #[error("the metric expression is not compiled")]
    Expression(#[source] ExpressionError),
    #[error("the metric has no {DIALECT} expression")]
    NoDialect,
    #[error("the metric has more than one {DIALECT} expression")]
    RepeatedDialect,
    #[error("the metric has no readable vendor extension")]
    Extension,
    #[error("the metric names no time field, which a certified metric needs")]
    NoTime,
    #[error("the metric time field is not a dataset field reference")]
    TimeReference(#[source] ExpressionError),
    #[error("the metric time field is on another dataset than its aggregate")]
    TimeDataset,
    #[error("the metric names a dataset its model does not declare")]
    UnknownDataset,
    #[error("the metric names a field its dataset does not declare")]
    UnknownField,
    #[error("the dataset declares the field the metric names more than once")]
    RepeatedField,
    #[error("the dataset field is not a plain column of its contract schema")]
    NotAColumn,
    #[error("the metric name is not a valid metric name")]
    Name,
    #[error("the metric declares an answer label that is not usable")]
    AnswerLabel,
    #[error("the compiled definition is refused by the certified metric checks")]
    Definition,
}

impl MetricRefusal {
    /// The label a refusal carries in the catalog load status.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Expression(cause) => cause.reason(),
            Self::NoDialect => "ossie_metric_no_dialect",
            Self::RepeatedDialect => "ossie_metric_repeated_dialect",
            Self::Extension => "ossie_metric_extension",
            Self::NoTime => "ossie_metric_no_time",
            Self::TimeReference(_) => "ossie_metric_time_reference",
            Self::TimeDataset => "ossie_metric_time_dataset",
            Self::UnknownDataset => "ossie_metric_unknown_dataset",
            Self::UnknownField => "ossie_metric_unknown_field",
            Self::RepeatedField => "ossie_metric_repeated_field",
            Self::NotAColumn => "ossie_metric_not_a_column",
            Self::Name => "ossie_metric_name",
            Self::AnswerLabel => "ossie_metric_answer_label",
            Self::Definition => "ossie_metric_definition",
        }
    }
}

#[derive(Deserialize)]
struct Extension {
    vendor_name: String,
    data: String,
}

#[derive(Deserialize)]
struct Peek {
    #[serde(default)]
    datasets: Vec<PeekDataset>,
}

#[derive(Deserialize)]
struct PeekDataset {
    #[serde(default)]
    custom_extensions: Vec<Extension>,
}

#[derive(Deserialize)]
struct DatasetData {
    data_contract: String,
    schema: String,
}

#[derive(Deserialize)]
struct Document {
    datasets: Vec<Dataset>,
    #[serde(default)]
    metrics: Vec<OssieMetric>,
}

#[derive(Deserialize)]
struct Dataset {
    name: String,
    #[serde(default)]
    fields: Vec<Field>,
}

#[derive(Deserialize)]
struct Field {
    name: String,
    expression: Expression,
}

#[derive(Deserialize)]
struct Expression {
    dialects: Vec<Dialect>,
}

#[derive(Deserialize)]
struct Dialect {
    dialect: String,
    expression: String,
}

#[derive(Deserialize)]
struct OssieMetric {
    name: String,
    description: Option<String>,
    expression: Expression,
    #[serde(default)]
    custom_extensions: Vec<Extension>,
}

#[derive(Deserialize)]
struct MetricData {
    #[serde(default)]
    time: Vec<String>,
    grains: Option<Vec<String>>,
    /// The label an answer carries this metric under. Read as text and parsed in [`definition`], so
    /// a text that is not a label is [`MetricRefusal::AnswerLabel`]. A value that is not text fails
    /// the parse of this struct and is [`MetricRefusal::Extension`].
    answer_label: Option<String>,
}

impl Expression {
    /// The one `OSSIE_SQL_2026` expression; two are a document that does not say which it means.
    fn sql(&self) -> Result<&str, MetricRefusal> {
        let mut entries = self.dialects.iter().filter(|entry| entry.dialect == DIALECT);
        let first = entries.next().ok_or(MetricRefusal::NoDialect)?;
        if entries.next().is_some() {
            return Err(MetricRefusal::RepeatedDialect);
        }
        Ok(first.expression.as_str())
    }
}

fn entropy_data(extensions: &[Extension]) -> Option<&str> {
    let mut found = extensions.iter().filter(|extension| extension.vendor_name == VENDOR);
    let first = found.next()?;
    found.next().is_none().then_some(first.data.as_str())
}

/// What a dataset says about the model it reads.
enum Target {
    Bound(String, String),
    /// Names no model, for example a dataset with no vendor extension.
    Unbound,
    /// A vendor extension whose data is not JSON or names no contract and schema.
    Malformed,
}

fn target(dataset: &PeekDataset) -> Target {
    entropy_data(&dataset.custom_extensions).map_or(Target::Unbound, |raw| {
        serde_json::from_str(raw).map_or(Target::Malformed, |data: DatasetData| {
            Target::Bound(data.data_contract, data.schema)
        })
    })
}

/// What an Ossie document is listed under in a skip: it has no owner identifier of its own.
const DOCUMENT_SUBJECT: &str = "semantic_model";

/// The metrics of every document whose datasets all resolve to an executable model.
///
/// A document that does not resolve - the marketplace's own built-in model among them - is skipped and
/// counted, and so is one that is malformed. A metric that does not compile is counted and left out. A
/// metric whose name or answer label a contract metric already holds (`claimed`), or that two
/// documents both define, is skipped, so the contract's metric wins and an Ossie name can never
/// replace another. So is a metric whose answer label folds to another Ossie metric's label or name.
/// Every comparison ignores ASCII case, because the definitions check refuses names that differ only
/// in case; a name the final consistency check refused (`excluded`) is skipped too. A label that
/// spells a table is left to that check. Only the metric entity budget refuses: `limit` bounds the
/// metrics compiled as well as the metrics kept, so a flood of colliding names or labels cannot grow
/// the working set or spend assemblies.
pub(crate) fn metrics(
    documents: &[Value],
    executables: &Executables,
    audience: &Audience,
    models: &BTreeMap<String, IdentifierDialect>,
    claimed: &BTreeSet<MetricName>,
    excluded: &BTreeSet<MetricName>,
    report: &mut Report,
    limit: usize,
) -> Result<Vec<Metric>, CatalogError> {
    let mut compiled = Vec::new();
    for (position, value) in documents.iter().enumerate() {
        let position = position.to_string();
        let Ok(peek) = Peek::deserialize(value) else {
            report.skip(SkipReason::OssieDocument, DOCUMENT_SUBJECT, Some(&position));
            continue;
        };
        let targets: Vec<Target> = peek.datasets.iter().map(target).collect();
        if targets.iter().any(|target| matches!(target, Target::Malformed)) {
            report.skip(SkipReason::OssieDocument, DOCUMENT_SUBJECT, Some(&position));
            continue;
        }
        let resolved = if targets.is_empty() {
            None
        } else {
            targets
                .into_iter()
                .map(|target| match target {
                    Target::Bound(contract, schema) => executables.get(&(contract, schema)),
                    Target::Unbound | Target::Malformed => None,
                })
                .collect::<Option<Vec<_>>>()
        };
        let Some(resolved) = resolved else {
            report.skip(SkipReason::OssieModelNotLoaded, DOCUMENT_SUBJECT, Some(&position));
            continue;
        };
        let Ok(document) = Document::deserialize(value) else {
            report.skip(SkipReason::OssieDocument, DOCUMENT_SUBJECT, Some(&position));
            continue;
        };
        let by_name: Datasets<'_> = document
            .datasets
            .iter()
            .zip(resolved)
            .map(|(dataset, executable)| (dataset.name.as_str(), (dataset, executable)))
            .collect();
        if by_name.len() != document.datasets.len() {
            report.skip(SkipReason::OssieDocument, DOCUMENT_SUBJECT, Some(&position));
            continue;
        }
        for metric in &document.metrics {
            match compile(metric, &by_name, audience, models) {
                Ok(_) if compiled.len() >= limit => return Err(CatalogError::OssieMetricBudget),
                Ok(metric) => compiled.push(metric),
                Err(refusal) => report.count(refusal.reason()),
            }
        }
    }
    let folded_claims: BTreeSet<String> = claimed.iter().map(|name| name.as_str().to_ascii_lowercase()).collect();
    let names: BTreeSet<String> = compiled.iter().map(folded_name).collect();
    let repeated_names = repeated(&compiled, folded_name);
    let repeated_labels = repeated(&compiled, folded_label);
    let mut kept = Vec::with_capacity(compiled.len());
    for metric in compiled {
        let (name, label) = (folded_name(&metric), folded_label(&metric));
        let shown = metric.name().as_str().to_owned();
        if excluded.contains(metric.name()) {
            report.skip(SkipReason::InconsistentMetric, DOCUMENT_SUBJECT, Some(&shown));
        } else if folded_claims.contains(&name)
            || folded_claims.contains(&label)
            || repeated_names.contains(&name)
            || repeated_labels.contains(&label)
            || (label != name && names.contains(&label))
        {
            report.skip(SkipReason::OssieMetricCollision, DOCUMENT_SUBJECT, Some(&shown));
        } else if kept.len() >= limit {
            return Err(CatalogError::OssieMetricBudget);
        } else {
            kept.push(metric);
        }
    }
    Ok(kept)
}

fn folded_name(metric: &Metric) -> String {
    metric.name().as_str().to_ascii_lowercase()
}

fn folded_label(metric: &Metric) -> String {
    metric.answer_label().to_ascii_lowercase()
}

/// The folded keys that more than one metric holds.
fn repeated(metrics: &[Metric], key: fn(&Metric) -> String) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    metrics
        .iter()
        .map(key)
        .filter(|folded| !seen.insert(folded.clone()))
        .collect()
}

/// The definition document `metric_document::decode` reads, in the field order it is snapshotted in.
#[derive(Debug, Serialize)]
pub(crate) struct Definition<'a> {
    model: &'a str,
    measure: MeasureDocument<'a>,
    time_column: &'a str,
    grains: Vec<String>,
    description: &'a str,
    /// The metric's identity, not a field of the document `decode` reads, so it is not serialised:
    /// [`compile`] hands it to `Metric::new` beside the name.
    #[serde(skip)]
    answer_label: Option<AnswerLabel>,
}

#[derive(Debug, Serialize)]
struct MeasureDocument<'a> {
    simple: SimpleDocument<'a>,
}

#[derive(Debug, Serialize)]
struct SimpleDocument<'a> {
    aggregate: &'static str,
    column: &'a str,
}

fn compile(
    metric: &OssieMetric,
    datasets: &Datasets<'_>,
    audience: &Audience,
    models: &BTreeMap<String, IdentifierDialect>,
) -> Result<Metric, MetricRefusal> {
    let (name, mut definition) = definition(metric, datasets)?;
    let identity = MetricIdentity::from(name);
    let identity = match definition.answer_label.take() {
        Some(label) => identity.answered_as(label),
        None => identity,
    };
    let definition = serde_json::to_value(&definition).map_err(|_cause| MetricRefusal::Definition)?;
    crate::metrics::from_definition(identity, &definition, audience, models).map_err(|_cause| MetricRefusal::Definition)
}

fn definition<'a>(metric: &'a OssieMetric, datasets: &Datasets<'a>) -> Result<Compiled<'a>, MetricRefusal> {
    let name = MetricName::parse(&metric.name).map_err(|_cause| MetricRefusal::Name)?;
    let aggregate = AggregateRef::parse(metric.expression.sql()?).map_err(MetricRefusal::Expression)?;
    let data: MetricData = entropy_data(&metric.custom_extensions)
        .and_then(|raw| serde_json::from_str(raw).ok())
        .ok_or(MetricRefusal::Extension)?;
    let answer_label = data
        .answer_label
        .as_deref()
        .map(AnswerLabel::parse)
        .transpose()
        .map_err(|_cause| MetricRefusal::AnswerLabel)?;
    let time = FieldRef::parse(data.time.first().ok_or(MetricRefusal::NoTime)?).map_err(MetricRefusal::TimeReference)?;
    if time.dataset() != aggregate.target().dataset() {
        return Err(MetricRefusal::TimeDataset);
    }
    let &(dataset, executable) = datasets
        .get(aggregate.target().dataset())
        .ok_or(MetricRefusal::UnknownDataset)?;
    Ok((
        name,
        Definition {
            model: executable.model.as_str(),
            measure: MeasureDocument {
                simple: SimpleDocument {
                    aggregate: aggregate.aggregate().as_str(),
                    column: column_of(dataset, executable, aggregate.target().field())?,
                },
            },
            time_column: column_of(dataset, executable, time.field())?,
            grains: data
                .grains
                .unwrap_or_else(|| DEFAULT_GRAINS.iter().map(|grain| grain.as_str().to_owned()).collect()),
            description: metric.description.as_deref().unwrap_or_default(),
            answer_label,
        },
    ))
}

/// The contract column a dataset field reads: its expression must be exactly one column name.
fn column_of<'a>(dataset: &'a Dataset, executable: &Executable, field: &str) -> Result<&'a str, MetricRefusal> {
    let mut named = dataset.fields.iter().filter(|candidate| candidate.name == field);
    let field = named.next().ok_or(MetricRefusal::UnknownField)?;
    if named.next().is_some() {
        return Err(MetricRefusal::RepeatedField);
    }
    let column = field.expression.sql().map_err(|_cause| MetricRefusal::NotAColumn)?.trim();
    executable
        .columns
        .contains(column)
        .then_some(column)
        .ok_or(MetricRefusal::NotAColumn)
}

#[cfg(test)]
mod tests;
