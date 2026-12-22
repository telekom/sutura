//! Deployment-authored certified metric documents shared by catalog adapters.

use std::collections::BTreeMap;

use serde::ser::SerializeMap as _;
use serde::{Deserialize, Serialize, ser};

use crate::calendar::TimeRange;
use crate::catalog::{Anchor, AnchorValue, AnswerLabel, Description, Dimension, DimensionValue, InvalidViaChain, ViaChain};
use crate::measure::{AggregatedColumn, Measure, RequiredFilter, Term, ZeroDenominator};
use crate::model::{Aggregate, ColumnName, DimensionName, Grain, IdentifierDialect, ModelName, RelationshipName};

/// The number a metric is expected to produce, spelled exactly as a markdown metric's anchor is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct SuturaAnchor {
    range: TimeRange,
    /// The certified value, read as text whatever the deployment wrote - the anchor comparison is
    /// over text.
    ///
    /// An [`AnchorValue`] rather than a `String`, so the deployment-defined property is held to the
    /// domain's character rule where it is deserialized rather than after conversion. A property
    /// carrying an unparseable value therefore fails as a `DataHubError::Sutura` naming the metric,
    /// which is the same refusal an unparseable `DimensionValue` in the same property already gives.
    value: AnchorValue,
}

impl SuturaAnchor {
    /// An anchor.
    pub const fn new(range: TimeRange, value: AnchorValue) -> Self {
        Self { range, value }
    }

    #[inline]
    pub const fn range(&self) -> TimeRange {
        self.range
    }

    #[inline]
    pub fn value(&self) -> &str {
        self.value.as_str()
    }

    /// Into the domain type `Definitions::assemble` holds.
    pub fn into_domain(self) -> Anchor {
        Anchor::new(self.range, self.value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct SuturaContent {
    /// The model the metric measures - a `model` this snapshot also carries, so a metric naming a
    /// model that is absent is refused by `Definitions::assemble` as `UnknownModel`.
    model: String,
    /// The closed-vocabulary measure. This is what a certified metric is built from; `expression`
    /// is the promotion candidate's other half.
    measure: Measure,
    /// The column the metric is asked along.
    time_column: String,
    /// The grains the metric may be asked at. Non-empty, enforced by `Definitions::assemble`.
    grains: Vec<Grain>,
    /// Prose about the metric, exactly as a markdown metric carries it.
    #[serde(default)]
    description: String,
    /// Predicates that are part of what the metric MEANS, applied to every question about it.
    #[serde(default)]
    required_filters: Vec<RequiredFilter>,
    /// The dimensions the metric may be grouped by, named the way a markdown metric names them.
    ///
    /// A sequence rather than a map, and for the same reason the markdown document's is: a map made
    /// of two entries under one name would silently keep the last, where a sequence survives to
    /// `Definitions::assemble` to be refused.
    #[serde(default)]
    dimensions: Vec<SuturaDimension>,
    /// The number this metric is expected to produce, so the anchor mechanism can re-run it.
    #[serde(default)]
    anchor: Option<SuturaAnchor>,
}

impl SuturaContent {
    /// The certified content of a metric, with the optional shapes defaulted to absent.
    pub const fn new(model: String, measure: Measure, time_column: String, grains: Vec<Grain>) -> Self {
        Self {
            model,
            measure,
            time_column,
            grains,
            description: String::new(),
            required_filters: Vec::new(),
            dimensions: Vec::new(),
            anchor: None,
        }
    }

    /// The certified content of a metric in full, optional shapes included.
    pub const fn full(
        model: String,
        measure: Measure,
        time_column: String,
        grains: Vec<Grain>,
        description: String,
        required_filters: Vec<RequiredFilter>,
        dimensions: Vec<SuturaDimension>,
        anchor: Option<SuturaAnchor>,
    ) -> Self {
        Self {
            model,
            measure,
            time_column,
            grains,
            description,
            required_filters,
            dimensions,
            anchor,
        }
    }

    #[inline]
    pub fn model(&self) -> &str {
        &self.model
    }

    #[inline]
    pub const fn measure(&self) -> &Measure {
        &self.measure
    }

    #[inline]
    pub fn time_column(&self) -> &str {
        &self.time_column
    }

    #[inline]
    pub fn grains(&self) -> &[Grain] {
        &self.grains
    }

    #[inline]
    pub fn description(&self) -> &str {
        &self.description
    }

    #[inline]
    pub fn required_filters(&self) -> &[RequiredFilter] {
        &self.required_filters
    }

    #[inline]
    pub fn dimensions(&self) -> &[SuturaDimension] {
        &self.dimensions
    }

    /// The certified number, when the deployment declared one.
    #[inline]
    pub const fn anchor(&self) -> Option<&SuturaAnchor> {
        self.anchor.as_ref()
    }
}

/// One dimension, spelled exactly as a markdown metric's dimension is.
///
/// A list entry with its own `name`, so a deployment declaring one name twice survives to
/// `Definitions::assemble` to be refused rather than silently collapsing.
///
/// **`via` is the same scalar-or-seq shape the markdown document spells, in and out.** The custom
/// `Serialize` writes a scalar when the chain has one hop and a sequence otherwise, and the input
/// side accepts both, so a stored chain reads the same as a stored hop.
///
/// **The byte-stability that buys holds in ONE direction.** A deployment that stored a scalar gets a
/// scalar back, which is the case that matters because it is what every document in the field already
/// holds. A deployment that stored a one-element SEQUENCE gets a scalar back instead - same meaning,
/// different bytes - because the writer is keyed on the chain's length rather than on what was read.
/// Round-tripping is therefore idempotent but not byte-preserving, and nothing here records the
/// original spelling to make it so. A stored `"answer_label":null` is written back without the key
/// for the same reason.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuturaDimension {
    name: DimensionName,
    column: ColumnName,
    #[serde(default)]
    via: Option<ViaDoc>,
    /// The values a filter may use. Absent means "group by this, do not filter on it".
    #[serde(default)]
    allowed_values: Option<std::collections::BTreeSet<DimensionValue>>,
    #[serde(default)]
    description: Description,
    /// The label an answer carries this dimension under. Absent means the name. `AnswerLabel`
    /// deserializes through `AnswerLabel::parse`, so a text that is not a label fails the decode of
    /// the whole document, as any other bad field of it does.
    #[serde(default)]
    answer_label: Option<AnswerLabel>,
}

impl Serialize for SuturaDimension {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        // `serialize_with` takes `&Option<&T>` by serde's contract, and that shape makes
        // `ref_option_ref` fire on any derive that carries the field - the lint reads macro
        // output, so no attribute can reach it. The map is therefore written by hand: field order
        // and the scalar-or-seq `via` shape are what the recorded fixtures hold byte-stable, and
        // `serialize_via` writes the one field whose shape serde cannot be told.
        let via = self.via.as_ref().map(|doc| match doc {
            ViaDoc::Chain(hops) => hops.as_slice(),
            ViaDoc::One(name) => std::slice::from_ref(name),
        });
        let len = 4 + usize::from(via.is_some()) + usize::from(self.answer_label.is_some());
        let mut map = serializer.serialize_map(Some(len))?;
        map.serialize_entry(&"name", &self.name)?;
        map.serialize_entry(&"column", &self.column)?;
        if let Some(hops) = via {
            map.serialize_key(&"via")?;
            serialize_via(hops, &mut map)?;
        }
        map.serialize_entry(&"allowed_values", &self.allowed_values)?;
        map.serialize_entry(&"description", &Some(&self.description))?;
        if let Some(label) = &self.answer_label {
            map.serialize_entry(&"answer_label", label)?;
        }
        map.end()
    }
}

/// The wire shape for a chain: one name, or the sequence of them.
///
/// An empty slice means `via` was absent on the value being written, and serializes as nothing -
/// the same `skip_serializing_if` outcome the other borrowed fields get from serde.
fn serialize_via<M>(hops: &[RelationshipName], map: &mut M) -> Result<(), M::Error>
where
    M: ser::SerializeMap,
{
    match hops {
        [only] => map.serialize_value(only),
        hops => map.serialize_value(hops),
    }
}

/// The hops a dimension is reached through, as the property spells them.
///
/// One name, or a sequence of them. The same untagged shape the markdown adapter's `via:` takes, so
/// the two adapters agree on what a stored chain means - #266's one-content-one-meaning rule, at
/// this field.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(untagged)]
pub enum ViaDoc {
    One(RelationshipName),
    Chain(Vec<RelationshipName>),
}

impl ViaDoc {
    fn last_relationship(&self) -> Option<&RelationshipName> {
        match self {
            Self::One(name) => Some(name),
            Self::Chain(names) => names.last(),
        }
    }
}

impl TryFrom<ViaDoc> for ViaChain {
    type Error = InvalidViaChain;

    /// One name is a one-hop chain; the sequence is the chain as spelled.
    ///
    /// The match arms name the enum explicitly rather than `Self`: `Self` here is `ViaChain`, the
    /// target, and the lint that asks for it cannot see past the impl's target type.
    #[expect(
        clippy::use_self,
        reason = "Self in this impl is ViaChain, the conversion's target, not the ViaDoc the arms \
                  match on; the suggested rewrite does not compile"
    )]
    fn try_from(doc: ViaDoc) -> Result<Self, Self::Error> {
        match doc {
            ViaDoc::One(name) => ViaChain::of(vec![name]),
            ViaDoc::Chain(hops) => ViaChain::of(hops),
        }
    }
}

impl SuturaDimension {
    /// A dimension, in the order `Definitions::assemble` wants it.
    pub fn new(
        name: DimensionName,
        column: ColumnName,
        via: Option<ViaChain>,
        allowed_values: Option<std::collections::BTreeSet<DimensionValue>>,
        description: Description,
    ) -> Self {
        Self {
            name,
            column,
            via: via.map(|chain| ViaDoc::Chain(chain.as_slice().to_vec())),
            allowed_values,
            description,
            answer_label: None,
        }
    }

    /// The dimension's name.
    pub const fn name(&self) -> &DimensionName {
        &self.name
    }

    /// Into the domain type `Definitions::assemble` holds.
    ///
    /// `via` is decoded from the string `DataHub` returns, and an empty `ViaDoc::Chain` survives
    /// that decode, so the refusal of `ViaChain::try_from` is returned rather than panicked on.
    pub fn into_domain(self) -> Result<Dimension, InvalidViaChain> {
        let via = self.via.map(ViaChain::try_from).transpose()?;
        let dimension = Dimension::new(self.name, self.column, via, self.allowed_values, self.description);
        Ok(match self.answer_label {
            Some(label) => dimension.with_answer_label(label),
            None => dimension,
        })
    }
}

pub fn decode(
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
    #[serde(default)]
    answer_label: Option<AnswerLabel>,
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
                    answer_label: dimension.answer_label,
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

#[cfg(test)]
mod field_census {
    use super::*;
    use crate as sutura_domain;

    #[test]
    fn sutura_content_fields_are_accounted_for() {
        let content = SuturaContent::new(
            String::new(),
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(
                Aggregate::Sum,
                ColumnName::parse("c").expect("a test column is a column"),
            ))),
            String::new(),
            vec![Grain::Day],
        );
        let SuturaContent {
            model: _model,                       // a model name, not security-relevant
            measure: _measure,                   // the closed measure vocabulary, not security-relevant
            time_column: _time_column,           // a column name, not security-relevant
            grains: _grains,                     // the closed grain vocabulary, not security-relevant
            description: _description,           // prose, not security-relevant
            required_filters: _required_filters, // definitional filters, not audience -
            // `Audience` is a separate declaration `Metric::new` takes with no default
            dimensions: _dimensions, // dimension allowlists, not security-relevant
            anchor: _anchor,         // an expected value, not security-relevant
        } = content;
    }

    /// [`SuturaDimension`] is one entry of [`SuturaContent::dimensions`] - already covered as a
    /// whole field above, but destructured exhaustively here in its own right because
    /// `allowed_values` is the one place a metric's dimension carries a value-level restriction;
    /// it narrows what a question may filter to, not who may ask it, so it stays non-security the
    /// same way `required_filters` does.
    #[test]
    fn sutura_dimension_fields_are_accounted_for() {
        use sutura_domain::catalog::Description;
        use sutura_domain::model::{ColumnName as DomainColumnName, DimensionName};

        let dimension = SuturaDimension::new(
            DimensionName::parse("d").expect("a test dimension name is a dimension name"),
            DomainColumnName::parse("c").expect("a test column is a column"),
            None,
            None,
            Description::default(),
        );
        let SuturaDimension {
            name: _name,                     // a dimension name, not security-relevant
            column: _column,                 // a column name, not security-relevant
            via: _via,                       // a relationship chain, not security-relevant
            allowed_values: _allowed_values, // a value-level filter restriction, not an audience
            description: _description,       // prose, not security-relevant
            answer_label: _answer_label,     // the output column's name; reads no other column, widens no audience
        } = dimension;
    }
}

#[cfg(test)]
mod decoder_coverage;
