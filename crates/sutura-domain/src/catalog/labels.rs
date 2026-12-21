//! The labels a metric and its dimensions are projected under in an answer, and the rules that keep
//! them apart.
//!
//! An entry is asked for by its name and answered under its **effective label**: the declared
//! [`AnswerLabel`](super::AnswerLabel), or the name when none is declared. Every comparison here
//! folds case under [`IdentifierCase::COARSEST`](crate::model::IdentifierCase::COARSEST), for the
//! reason that type carries. The refusals are the ones `docs/adr/20261221055826-answer-labels.md`
//! lists, and `Metric::new` and `Definitions::assemble` call them.

use std::collections::BTreeMap;

use super::{Dimension, InconsistentDefinitions, Metric, TIME_BUCKET_LABEL};
use crate::model::{DimensionName, IdentifierCase, MetricName};

fn folds(left: &str, right: &str) -> bool {
    IdentifierCase::COARSEST.names_one_thing(left, right)
}

/// Whether a label would be projected beside the time bucket's under one label.
pub(super) fn shadows_time_bucket(label: &str) -> bool {
    folds(label, TIME_BUCKET_LABEL)
}

/// Whether two dimensions of one metric cannot both be asked for and answered unambiguously: their
/// names fold together, their labels do, or one's label spells the other's name.
pub(super) fn dimensions_clash(left: &Dimension, right: &Dimension) -> bool {
    spellings(left)
        .into_iter()
        .any(|one| spellings(right).into_iter().any(|other| folds(one, other)))
}

fn spellings(dimension: &Dimension) -> [&str; 2] {
    [dimension.name.as_str(), dimension.answer_label()]
}

/// A dimension's labels against the time bucket's and the measure's.
///
/// Two columns with one label is not a modelling opinion, it is a result set a caller cannot read
/// by name, so it is caught at load rather than as a query-time refusal for something the caller did
/// not choose. A dimension's label may not spell the metric's name or label, and its name may not
/// spell the label of a labelled metric. So a dimension keeps the metric's name only when the
/// dimension is labelled.
pub(super) fn check_dimension(metric: &Metric, dimension: &Dimension) -> Result<(), InconsistentDefinitions> {
    if shadows_time_bucket(dimension.answer_label()) {
        return Err(InconsistentDefinitions::DimensionShadowsTimeBucket {
            metric: metric.name.clone(),
            dimension: dimension.name.clone(),
        });
    }
    let label = dimension.answer_label();
    let spells_labelled_metric = metric.answer_label.is_some() && folds(dimension.name.as_str(), metric.answer_label());
    if folds(label, metric.answer_label()) || folds(label, metric.name.as_str()) || spells_labelled_metric {
        return Err(InconsistentDefinitions::DimensionShadowsMeasure {
            metric: metric.name.clone(),
            dimension: dimension.name.clone(),
        });
    }
    Ok(())
}

/// The first group of two or more metrics whose paired spellings are one once ASCII case is folded,
/// in name order.
fn first_folded_group<'a>(entries: impl Iterator<Item = (&'a str, &'a MetricName)>) -> Option<Vec<MetricName>> {
    let mut folded: BTreeMap<String, Vec<&MetricName>> = BTreeMap::new();
    for (spelling, name) in entries {
        folded.entry(spelling.to_ascii_lowercase()).or_default().push(name);
    }
    folded
        .into_values()
        .find(|group| group.len() > 1)
        .map(|group| group.into_iter().cloned().collect())
}

/// No two metrics share an effective label once case is folded, and no two metrics have names that
/// fold together whatever their labels are. The map's exact keys see neither.
///
/// The second half stays because a question over two metrics whose names fold is refused at query
/// time (`DrillAcrossPlanError::DuplicateMetric`), and a label does not change that: a pair a
/// caller can never ask for together is refused at load instead. The first refusal is checked first,
/// so a catalog that declares no label is refused as it always was. Agreement with
/// [`IdentifierCase::COARSEST`] rests on a name being identifier text, and a test spot-checks five
/// pairs against it rather than proving it.
pub(super) fn check_metrics_fold_apart(metrics: &BTreeMap<MetricName, Metric>) -> Result<(), InconsistentDefinitions> {
    if let Some(group) = first_folded_group(metrics.values().map(|metric| (metric.answer_label(), &metric.name))) {
        return Err(InconsistentDefinitions::MetricsOneLabel { metrics: group });
    }
    first_folded_group(metrics.keys().map(|name| (name.as_str(), name))).map_or(Ok(()), |group| {
        Err(InconsistentDefinitions::MetricsOneName { metrics: group })
    })
}

/// A declared label does not spell the name of another metric.
///
/// The dimension rule has the same shape: a label that spells a neighbour's name is a second spelling
/// of that neighbour, so a reader of the answer cannot tell which entry a column belongs to. An
/// unlabelled metric cannot reach this, because its label is its name and a folding pair of names is
/// refused by [`check_metrics_fold_apart`]. A metric's own name is allowed: it is not a neighbour.
pub(super) fn check_metric_labels_spell_no_name(metrics: &BTreeMap<MetricName, Metric>) -> Result<(), InconsistentDefinitions> {
    let by_folded_name: BTreeMap<String, &MetricName> = metrics
        .keys()
        .map(|name| (name.as_str().to_ascii_lowercase(), name))
        .collect();
    for metric in metrics.values().filter(|metric| metric.answer_label.is_some()) {
        let spelled = by_folded_name.get(&metric.answer_label().to_ascii_lowercase());
        if let Some(other) = spelled.filter(|other| ***other != metric.name) {
            return Err(InconsistentDefinitions::MetricLabelSpellsName {
                metric: metric.name.clone(),
                other: (*other).clone(),
            });
        }
    }
    Ok(())
}

/// The first metric to project a dimension, and the label it used.
type FirstProjection<'a> = (&'a MetricName, &'a str);

/// One dimension name has one effective label across the catalog.
///
/// A question over several metrics groups their legs by the dimension's label, and plans stacked on
/// two labels refuse at query time for a key the caller did not choose. The comparison is exact: a
/// label that differs only in case is still a second column name to a reader of the answer.
pub(super) fn check_dimension_labels_agree(metrics: &BTreeMap<MetricName, Metric>) -> Result<(), InconsistentDefinitions> {
    let mut seen: BTreeMap<&DimensionName, FirstProjection> = BTreeMap::new();
    for metric in metrics.values() {
        for dimension in metric.dimensions.values() {
            let label = dimension.answer_label();
            let (first, first_label) = *seen.entry(&dimension.name).or_insert((&metric.name, label));
            if first_label != label {
                return Err(InconsistentDefinitions::DimensionLabelsDisagree {
                    dimension: dimension.name.clone(),
                    first: first.clone(),
                    second: metric.name.clone(),
                });
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::catalog::{AnswerLabel, Audience, Definitions, Description, MetricIdentity, Model};
    use crate::definitions::DefinitionDigest;
    use crate::measure::{AggregatedColumn, Measure, Term};
    use crate::model::{Aggregate, ColumnName, Grain, ModelName, QualifiedTable, SourceName, TableName};

    fn label(raw: &str) -> AnswerLabel {
        AnswerLabel::parse(raw).expect("a test label is a label")
    }

    fn metric_name(raw: &str) -> MetricName {
        MetricName::parse(raw).expect("a test metric is a metric")
    }

    fn dimension_name(raw: &str) -> DimensionName {
        DimensionName::parse(raw).expect("a test dimension is a dimension")
    }

    fn column(raw: &str) -> ColumnName {
        ColumnName::parse(raw).expect("a test column is a column")
    }

    /// A dimension on `region_code`, answered under `answer` when one is given.
    fn dimension_as(name: &str, answer: Option<&str>) -> Dimension {
        let dimension = Dimension::new(
            dimension_name(name),
            column("region_code"),
            None,
            None,
            Description::default(),
        );
        match answer {
            Some(raw) => dimension.with_answer_label(label(raw)),
            None => dimension,
        }
    }

    /// A `sum(amount_cents)` metric on `orders`, answered under `answer` when one is given.
    fn metric_as(name: &str, answer: Option<&str>, dimensions: Vec<Dimension>) -> Result<Metric, InconsistentDefinitions> {
        let identity = MetricIdentity::from(metric_name(name));
        let identity = match answer {
            Some(raw) => identity.answered_as(label(raw)),
            None => identity,
        };
        Metric::new(
            identity,
            orders_name(),
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount_cents")))),
            Vec::new(),
            column("order_date"),
            BTreeSet::from([Grain::Month]),
            dimensions,
            None,
            Description::default(),
            Audience::Open,
        )
    }

    fn orders_name() -> ModelName {
        ModelName::parse("orders").expect("a test model is a model")
    }

    fn metric_of(name: &str, answer: Option<&str>, dimensions: Vec<Dimension>) -> Metric {
        metric_as(name, answer, dimensions).expect("a test metric constructs")
    }

    /// The `orders` model, reading the table `table`.
    fn orders_over(table: &str) -> Model {
        Model::new(
            orders_name(),
            SourceName::parse("local").expect("a test source is a source"),
            QualifiedTable::parse(table).expect("a test table path is a path"),
            ["amount_cents", "order_date", "region_code"].map(column),
            Description::default(),
        )
    }

    fn assemble_over(table: &str, metrics: Vec<Metric>) -> Result<Definitions, InconsistentDefinitions> {
        Definitions::assemble(vec![orders_over(table)], Vec::new(), metrics)
    }

    fn assemble(metrics: Vec<Metric>) -> Result<Definitions, InconsistentDefinitions> {
        assemble_over("orders_table", metrics)
    }

    fn loads(assembled: Result<Definitions, InconsistentDefinitions>) {
        drop(assembled.expect("the catalog loads"));
    }

    fn only_dimension(metric: &Metric) -> &Dimension {
        metric.dimensions().values().next().expect("one dimension")
    }

    #[test]
    fn a_metric_named_period_loads_only_under_another_label() {
        let refused = metric_as("period", None, Vec::new()).expect_err("an unlabelled metric named period is refused");
        assert_eq!(
            refused,
            InconsistentDefinitions::MetricShadowsTimeBucket {
                metric: metric_name("period")
            }
        );
        let labelled = metric_of("period", Some("period_value"), Vec::new());
        assert_eq!(labelled.answer_label(), "period_value");
        assert_eq!(labelled.name().as_str(), "period");
    }

    #[test]
    fn an_entry_with_no_label_is_answered_under_its_name_and_one_with_a_label_under_it() {
        let metric = metric_of("revenue", None, vec![dimension_as("region", None)]);
        assert_eq!(metric.answer_label(), "revenue");
        assert_eq!(only_dimension(&metric).answer_label(), "region");
        let labelled = metric_of("revenue", Some("total"), vec![dimension_as("region", Some("area"))]);
        assert_eq!(labelled.answer_label(), "total");
        assert_eq!(only_dimension(&labelled).answer_label(), "area");
        assert_eq!(only_dimension(&labelled).name().as_str(), "region");
    }

    fn clash(first: Dimension, second: Dimension) -> InconsistentDefinitions {
        metric_as("revenue", None, vec![first, second]).expect_err("the pair must not construct")
    }

    fn two_one_label(first: &str, second: &str) -> InconsistentDefinitions {
        InconsistentDefinitions::TwoDimensionsOneLabel {
            metric: metric_name("revenue"),
            first: dimension_name(first),
            second: dimension_name(second),
        }
    }

    #[test]
    fn two_dimensions_with_one_label_are_refused() {
        assert_eq!(
            clash(dimension_as("region", Some("area")), dimension_as("zone", Some("AREA"))),
            two_one_label("region", "zone")
        );
    }

    #[test]
    fn two_labelled_dimensions_whose_names_fold_are_refused() {
        assert_eq!(
            clash(dimension_as("Region", Some("area")), dimension_as("region", Some("zone"))),
            two_one_label("Region", "region")
        );
    }

    #[test]
    fn a_label_that_spells_another_dimensions_name_is_refused_from_either_side() {
        assert_eq!(
            clash(dimension_as("region", Some("zone")), dimension_as("zone", None)),
            two_one_label("region", "zone")
        );
        assert_eq!(
            clash(dimension_as("zone", None), dimension_as("region", Some("ZONE"))),
            two_one_label("zone", "region")
        );
    }

    #[test]
    fn a_label_that_spells_the_name_of_a_labelled_dimension_is_refused() {
        assert_eq!(
            clash(dimension_as("region", Some("zone")), dimension_as("zone", Some("belt"))),
            two_one_label("region", "zone")
        );
        assert_eq!(
            clash(dimension_as("zone", Some("belt")), dimension_as("region", Some("zone"))),
            two_one_label("zone", "region")
        );
    }

    #[test]
    fn dimensions_with_distinct_names_and_labels_load_and_a_name_the_label_replaced_is_free() {
        let two = metric_of(
            "revenue",
            None,
            vec![dimension_as("region", Some("area")), dimension_as("zone", Some("belt"))],
        );
        assert_eq!(two.dimensions().len(), 2);
        let freed = metric_of(
            "revenue",
            None,
            vec![dimension_as("region", Some("area")), dimension_as("area_code", None)],
        );
        assert_eq!(freed.dimensions().len(), 2);
    }

    #[test]
    fn a_dimension_named_period_loads_only_under_another_label() {
        let refused = assemble(vec![metric_of("revenue", None, vec![dimension_as("period", None)])]).unwrap_err();
        assert_eq!(
            refused,
            InconsistentDefinitions::DimensionShadowsTimeBucket {
                metric: metric_name("revenue"),
                dimension: dimension_name("period"),
            }
        );
        let labelled = metric_of("revenue", None, vec![dimension_as("period", Some("period_value"))]);
        loads(assemble(vec![labelled]));
    }

    #[test]
    fn a_dimension_label_that_spells_the_measure_is_refused() {
        let shadows = |metric: &str, dimension: &str| InconsistentDefinitions::DimensionShadowsMeasure {
            metric: metric_name(metric),
            dimension: dimension_name(dimension),
        };
        let by_label = metric_of("revenue", None, vec![dimension_as("region", Some("Revenue"))]);
        assert_eq!(assemble(vec![by_label]).unwrap_err(), shadows("revenue", "region"));
        let by_name = metric_of("revenue", Some("total"), vec![dimension_as("region", Some("revenue"))]);
        let refused = assemble(vec![by_name]).unwrap_err();
        assert_eq!(refused, shadows("revenue", "region"));
        assert_eq!(
            refused.to_string(),
            "dimension region of metric revenue clashes with the metric: its label (its name when it declares none) spells the metric's name or label, or its name spells the metric's label",
            "the message holds for a labelled metric"
        );
        let by_metric_label = metric_of("revenue", Some("total"), vec![dimension_as("total", None)]);
        assert_eq!(assemble(vec![by_metric_label]).unwrap_err(), shadows("revenue", "total"));
        let name_spells_metric_label = metric_of("revenue", Some("total"), vec![dimension_as("total", Some("bucket"))]);
        assert_eq!(
            assemble(vec![name_spells_metric_label]).unwrap_err(),
            shadows("revenue", "total")
        );
        let both_labelled = metric_of(
            "period",
            Some("period_value"),
            vec![dimension_as("region", Some("period_value"))],
        );
        assert_eq!(assemble(vec![both_labelled]).unwrap_err(), shadows("period", "region"));
    }

    #[test]
    fn a_dimension_may_keep_the_name_of_the_metric_only_when_it_is_answered_elsewhere() {
        let labelled = metric_of("revenue", None, vec![dimension_as("revenue", Some("revenue_bucket"))]);
        loads(assemble(vec![labelled]));
        let unlabelled = metric_of("revenue", None, vec![dimension_as("revenue", None)]);
        let refused = assemble(vec![unlabelled]).unwrap_err();
        assert_eq!(
            refused,
            InconsistentDefinitions::DimensionShadowsMeasure {
                metric: metric_name("revenue"),
                dimension: dimension_name("revenue"),
            }
        );
        assert!(
            refused.to_string().contains("its label (its name when it declares none)"),
            "the message is right for a dimension that declares no label: {refused}"
        );
    }

    fn group(names: &[&str]) -> Vec<MetricName> {
        names.iter().map(|name| metric_name(name)).collect()
    }

    #[test]
    fn two_metrics_with_one_effective_label_are_refused() {
        let one_label = |names: &[&str]| InconsistentDefinitions::MetricsOneLabel { metrics: group(names) };
        let both_labelled = vec![
            metric_of("alpha", Some("total"), vec![]),
            metric_of("beta", Some("TOTAL"), vec![]),
        ];
        assert_eq!(assemble(both_labelled).unwrap_err(), one_label(&["alpha", "beta"]));
        let label_spells_name = vec![metric_of("alpha", Some("beta"), vec![]), metric_of("beta", None, vec![])];
        assert_eq!(assemble(label_spells_name).unwrap_err(), one_label(&["alpha", "beta"]));
        let distinct = vec![
            metric_of("alpha", Some("total"), vec![]),
            metric_of("beta", Some("net"), vec![]),
        ];
        loads(assemble(distinct));
    }

    /// A question over two metrics whose names fold is refused at query time whatever either is
    /// answered as, so the catalog that holds both is refused at load.
    #[test]
    fn two_metrics_whose_names_fold_are_refused_whatever_their_labels() {
        let one_name = |names: &[&str]| InconsistentDefinitions::MetricsOneName { metrics: group(names) };
        let labelled_apart = vec![
            metric_of("Revenue", Some("total"), vec![]),
            metric_of("revenue", Some("net"), vec![]),
        ];
        assert_eq!(assemble(labelled_apart).unwrap_err(), one_name(&["Revenue", "revenue"]));
        let one_labelled = vec![metric_of("Revenue", None, vec![]), metric_of("revenue", Some("net"), vec![])];
        assert_eq!(assemble(one_labelled).unwrap_err(), one_name(&["Revenue", "revenue"]));
        let unlabelled = vec![metric_of("Revenue", None, vec![]), metric_of("revenue", None, vec![])];
        assert_eq!(
            assemble(unlabelled).unwrap_err(),
            InconsistentDefinitions::MetricsOneLabel {
                metrics: group(&["Revenue", "revenue"])
            },
            "a catalog that declares no label is refused as it always was"
        );
    }

    #[test]
    fn a_metric_label_that_spells_another_metrics_name_is_refused_from_either_side() {
        let spells = |metric: &str, other: &str| InconsistentDefinitions::MetricLabelSpellsName {
            metric: metric_name(metric),
            other: metric_name(other),
        };
        let chained = vec![
            metric_of("alpha", Some("beta"), vec![]),
            metric_of("beta", Some("gamma"), vec![]),
        ];
        assert_eq!(assemble(chained).unwrap_err(), spells("alpha", "beta"));
        let folded_names = vec![
            metric_of("alpha", Some("beta"), vec![]),
            metric_of("Beta", Some("gamma"), vec![]),
        ];
        assert_eq!(assemble(folded_names).unwrap_err(), spells("alpha", "Beta"));
        let reversed = vec![
            metric_of("alpha", Some("gamma"), vec![]),
            metric_of("beta", Some("ALPHA"), vec![]),
        ];
        assert_eq!(assemble(reversed).unwrap_err(), spells("beta", "alpha"));
        let own_name = vec![
            metric_of("alpha", Some("Alpha"), vec![]),
            metric_of("beta", Some("gamma"), vec![]),
        ];
        loads(assemble(own_name));
    }

    #[test]
    fn one_dimension_name_has_one_label_across_the_catalog() {
        let disagree = InconsistentDefinitions::DimensionLabelsDisagree {
            dimension: dimension_name("region"),
            first: metric_name("alpha"),
            second: metric_name("beta"),
        };
        let pair = |first: Option<&str>, second: Option<&str>| {
            assemble(vec![
                metric_of("alpha", None, vec![dimension_as("region", first)]),
                metric_of("beta", None, vec![dimension_as("region", second)]),
            ])
        };
        assert_eq!(pair(None, Some("area")).unwrap_err(), disagree);
        assert_eq!(pair(Some("area"), None).unwrap_err(), disagree);
        assert_eq!(pair(Some("area"), Some("Area")).unwrap_err(), disagree);
        loads(pair(Some("area"), Some("area")));
        loads(pair(None, None));
    }

    #[test]
    fn a_label_is_held_against_the_tables_a_statement_reads() {
        let shadowed = |label: &str| InconsistentDefinitions::LabelShadowsTable {
            metric: metric_name("revenue"),
            label: String::from(label),
            table: TableName::parse("orders").expect("a test table is a table"),
        };
        let labelled = metric_of("revenue", Some("Orders"), vec![]);
        assert_eq!(assemble_over("orders", vec![labelled]).unwrap_err(), shadowed("Orders"));
        let dimension = metric_of("revenue", None, vec![dimension_as("region", Some("orders"))]);
        assert_eq!(assemble_over("orders", vec![dimension]).unwrap_err(), shadowed("orders"));
        let renamed = metric_of("orders", Some("order_total"), vec![dimension_as("region", Some("area"))]);
        loads(assemble_over("orders", vec![renamed]));
    }

    /// The serialised form of a metric with one dimension as it was before the field existed.
    const UNLABELLED_METRIC_JSON: &str = r#"{"name":"revenue","model":"orders","measure":{"simple":{"aggregate":"sum","column":"amount_cents"}},"required_filters":[],"time_column":"order_date","grains":["month"],"dimensions":{"region":{"name":"region","column":"region_code","via":null,"allowed_values":null,"description":""}},"anchor":null,"description":"","audience":"Open"}"#;

    fn revenue(answer: Option<&str>) -> Metric {
        metric_of("revenue", answer, vec![dimension_as("region", None)])
    }

    #[test]
    fn an_unlabelled_definition_serialises_as_it_did_before_labels_and_keeps_its_digest() {
        assert_eq!(
            serde_json::to_string(&revenue(None)).expect("serializes"),
            UNLABELLED_METRIC_JSON
        );
        assert_eq!(
            DefinitionDigest::of_one(&revenue(None)).expect("digests").as_str(),
            "3f86f7cbadbaebf63197685a04471d2cbadcc1251eda4416d350a6c3a7caef0b"
        );
    }

    #[test]
    fn a_declared_label_is_serialised_and_moves_the_digest() {
        let json = serde_json::to_string(&revenue(Some("total"))).expect("serializes");
        assert!(json.contains(r#""answer_label":"total""#), "{json}");
        let dimension = serde_json::to_string(&dimension_as("region", Some("area"))).expect("serializes");
        assert!(dimension.ends_with(r#""answer_label":"area"}"#), "{dimension}");
        let labelled = DefinitionDigest::of_one(&revenue(Some("total"))).expect("digests");
        assert_ne!(labelled, DefinitionDigest::of_one(&revenue(None)).expect("digests"));
    }
}
