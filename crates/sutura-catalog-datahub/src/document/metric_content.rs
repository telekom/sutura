use std::collections::BTreeMap;

use serde::Deserialize;

use sutura_domain::catalog::{Description, DimensionValue};
use sutura_domain::measure::{AggregatedColumn, Measure, RequiredFilter, Term, ZeroDenominator};
use sutura_domain::model::{Aggregate, ColumnName, DimensionName, Grain, IdentifierDialect, ModelName, RelationshipName};

use super::{SuturaAnchor, SuturaContent, SuturaDimension, ViaDoc};

/// `DataHub`'s view of the deployment-defined metric content: ONE structured property, whose single
/// scalar value is the JSON document below.
///
/// **This is what makes the scalar-only constraint literal rather than prose.** `DataHub`'s
/// `structuredProperty` has no nested or record value type, so a deployment cannot define a nested
/// object at all; what it can define is one string-valued property, and [`SuturaProperty::assemble`] is the
/// step that turns that scalar into the nested [`SuturaContent`] - the issue #202 mechanism,
/// implemented here and exercised by a fixture recorded in this flat form rather than left to a
/// sentence.
///
/// **The property's NAME is the deployment's and does not appear here.** `sutura` is the field
/// [`super::MetricAspect`] carries this under on the adapter's own canonical shape; which structured
/// property a reader maps onto it is `docs/adr/0016` decision 7's *not ours to say*, and
/// `tests/provisioned.rs` registers one whose name shares nothing with this field precisely so the
/// independence is measured.
///
/// The scalar payload is bounded by the value-type limits a deployment's `DataHub` enforces - the
/// platform names its own as `structuredProperties.keywordMaxLength`, because the value is indexed
/// as an Elasticsearch keyword, so the bound is an index setting rather than a constant here.
/// What is measured is that the refusal NAMES that setting; nothing has raised it and retried,
/// so whether a deployment can move it is `DataHub`'s documentation and not this repository's
/// measurement. This crate adds no bound of its own.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuturaProperty {
    /// The scalar value of the deployment's structured property: the metric content as JSON text.
    string_value: String,
}

impl SuturaProperty {
    /// A structured property whose string value is `json`.
    pub const fn new(string_value: String) -> Self {
        Self { string_value }
    }

    /// The deployment-defined metric content, decoded from the scalar.
    ///
    /// The one place `DataHub`'s scalar store becomes this adapter's nested statement of what the
    /// deployment meant. A malformed value - which cannot arise from `with_sutura`, but can from
    /// any wire - is a refusal naming nothing, which is why the conversion maps it into a typed
    /// `DataHubError` rather than letting it fall through as a serde string.
    pub fn assemble(&self) -> Result<SuturaContent, serde_json::Error> {
        self.assemble_for_dialect(IdentifierDialect::Conservative)
    }

    /// Decodes metric content using the physical identifier limits of its resolved data source.
    pub fn assemble_for_dialect(&self, dialect: IdentifierDialect) -> Result<SuturaContent, serde_json::Error> {
        self.assemble_for_source_dialects(dialect, &BTreeMap::new(), &BTreeMap::new())
    }

    /// Resolves physical column limits from the model that owns each reference.
    pub fn assemble_for_source_dialects(
        &self,
        metric_dialect: IdentifierDialect,
        model_dialects: &BTreeMap<String, IdentifierDialect>,
        via_target_dialects: &BTreeMap<RelationshipName, IdentifierDialect>,
    ) -> Result<SuturaContent, serde_json::Error> {
        decode(&self.string_value, metric_dialect, model_dialects, via_target_dialects)
    }

    /// Reads the model selector needed to resolve the source before decoding its columns.
    pub fn model_name(&self) -> Result<String, serde_json::Error> {
        #[derive(Deserialize)]
        struct ModelSelector {
            model: String,
        }
        serde_json::from_str::<ModelSelector>(&self.string_value).map(|selector| selector.model)
    }

    #[inline]
    pub fn string_value(&self) -> &str {
        &self.string_value
    }
}

pub(super) fn decode(
    raw: &str,
    dialect: IdentifierDialect,
    model_dialects: &BTreeMap<String, IdentifierDialect>,
    via_target_dialects: &BTreeMap<RelationshipName, IdentifierDialect>,
) -> Result<SuturaContent, serde_json::Error> {
    let raw: RawSuturaContent = serde_json::from_str(raw)?;
    raw.into_content(dialect, model_dialects, via_target_dialects)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSuturaContent {
    model: String,
    measure: RawMeasure,
    time_column: String,
    grains: Vec<Grain>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    required_filters: Vec<RawRequiredFilter>,
    #[serde(default)]
    dimensions: Vec<RawSuturaDimension>,
    #[serde(default)]
    anchor: Option<SuturaAnchor>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RawMeasure {
    Simple(RawTerm),
    Ratio {
        numerator: RawTerm,
        denominator: RawTerm,
        zero_denominator: ZeroDenominator,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTerm {
    #[serde(default)]
    aggregate: Option<Aggregate>,
    #[serde(default)]
    column: Option<String>,
    #[serde(default)]
    count_if: Option<String>,
    #[serde(default)]
    model: Option<ModelName>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum RawRequiredFilter {
    Equals { column: String, value: DimensionValue },
    NotEquals { column: String, value: DimensionValue },
    IsTrue { column: String },
    IsNotNull { column: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSuturaDimension {
    name: DimensionName,
    column: String,
    #[serde(default)]
    via: Option<ViaDoc>,
    #[serde(default)]
    allowed_values: Option<std::collections::BTreeSet<DimensionValue>>,
    #[serde(default)]
    description: Description,
}

impl RawSuturaContent {
    fn into_content(
        self,
        dialect: IdentifierDialect,
        model_dialects: &BTreeMap<String, IdentifierDialect>,
        via_target_dialects: &BTreeMap<RelationshipName, IdentifierDialect>,
    ) -> Result<SuturaContent, serde_json::Error> {
        let parse_column = |raw: String, dialect| {
            ColumnName::parse_for_dialect(&raw, dialect).map_err(<serde_json::Error as serde::de::Error>::custom)
        };
        let measure = self.measure.into_measure(dialect, model_dialects, &parse_column)?;
        let required_filters = self
            .required_filters
            .into_iter()
            .map(|filter| filter.into_filter(dialect, &parse_column))
            .collect::<Result<_, _>>()?;
        let dimensions = self
            .dimensions
            .into_iter()
            .map(|dimension| {
                let column_dialect = dimension
                    .via
                    .as_ref()
                    .and_then(ViaDoc::last_relationship)
                    .and_then(|name| via_target_dialects.get(name))
                    .copied()
                    .unwrap_or(dialect);
                let column = parse_column(dimension.column, column_dialect)?;
                Ok(SuturaDimension {
                    name: dimension.name,
                    column,
                    via: dimension.via,
                    allowed_values: dimension.allowed_values,
                    description: dimension.description,
                })
            })
            .collect::<Result<_, serde_json::Error>>()?;
        Ok(SuturaContent::full(
            self.model,
            measure,
            self.time_column,
            self.grains,
            self.description,
            required_filters,
            dimensions,
            self.anchor,
        ))
    }
}

impl RawMeasure {
    fn into_measure(
        self,
        dialect: IdentifierDialect,
        model_dialects: &BTreeMap<String, IdentifierDialect>,
        parse_column: &impl Fn(String, IdentifierDialect) -> Result<ColumnName, serde_json::Error>,
    ) -> Result<Measure, serde_json::Error> {
        let convert = |term: RawTerm| term.into_term(dialect, model_dialects, parse_column);
        match self {
            Self::Simple(term) => Ok(Measure::Simple(convert(term)?)),
            Self::Ratio {
                numerator,
                denominator,
                zero_denominator,
            } => Ok(Measure::Ratio {
                numerator: convert(numerator)?,
                denominator: convert(denominator)?,
                zero_denominator,
            }),
        }
    }
}

impl RawTerm {
    fn into_term(
        self,
        default_dialect: IdentifierDialect,
        model_dialects: &BTreeMap<String, IdentifierDialect>,
        parse_column: &impl Fn(String, IdentifierDialect) -> Result<ColumnName, serde_json::Error>,
    ) -> Result<Term, serde_json::Error> {
        let invalid = || <serde_json::Error as serde::de::Error>::custom("invalid measure term");
        let dialect = self
            .model
            .as_ref()
            .and_then(|model| model_dialects.get(model.as_str()))
            .copied()
            .unwrap_or(default_dialect);
        match (self.aggregate, self.column, self.count_if, self.model) {
            (Some(aggregate), Some(column), None, model) => {
                let column = parse_column(column, dialect)?;
                Ok(Term::Aggregate(match model {
                    Some(model) => AggregatedColumn::on_model(aggregate, column, model),
                    None => AggregatedColumn::new(aggregate, column),
                }))
            }
            (None, None, Some(column), model) => Ok(Term::CountIf {
                column: parse_column(column, dialect)?,
                model,
            }),
            _ => Err(invalid()),
        }
    }
}

impl RawRequiredFilter {
    fn into_filter(
        self,
        dialect: IdentifierDialect,
        parse_column: &impl Fn(String, IdentifierDialect) -> Result<ColumnName, serde_json::Error>,
    ) -> Result<RequiredFilter, serde_json::Error> {
        Ok(match self {
            Self::Equals { column, value } => RequiredFilter::Equals {
                column: parse_column(column, dialect)?,
                value,
            },
            Self::NotEquals { column, value } => RequiredFilter::NotEquals {
                column: parse_column(column, dialect)?,
                value,
            },
            Self::IsTrue { column } => RequiredFilter::IsTrue {
                column: parse_column(column, dialect)?,
            },
            Self::IsNotNull { column } => RequiredFilter::IsNotNull {
                column: parse_column(column, dialect)?,
            },
        })
    }
}
