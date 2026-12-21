//! Two contributors whose metrics differ only in case are one metric to the composer, so precedence
//! applies as it does for an exact twin instead of both reaching `Definitions::assemble_bounded`,
//! which refuses the pair without naming a source.

use std::collections::BTreeSet;

use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use sutura_domain::catalog::{Audience, CatalogPrecedence, Definitions, DefinitionsByteBound, Description, Metric, Model};
use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
use sutura_domain::measure::{AggregatedColumn, Measure, Term};
use sutura_domain::model::{Aggregate, ColumnName, Grain, MetricName, ModelName, SourceName, TableName};
use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

use crate::assemble::{CompositionError, assemble_weighted_bounded};

#[cfg(test)]
mod logged;

fn column(raw: &str) -> ColumnName {
    ColumnName::parse(raw).expect("a test column is a name")
}

/// One metric named `metric` over the model every contributor shares, owned by `contributor`.
fn declaring(contributor: &str, metric: &str) -> PinnedDefinitions {
    let model = Model::new(
        ModelName::parse("subscriptions").expect("a test model is a model"),
        SourceName::parse("local").expect("a test source is a name"),
        TableName::parse("subscriptions").expect("a test table is a table"),
        BTreeSet::from([column("mrr_cents"), column("month")]),
        Description::default(),
    );
    let metric = Metric::new(
        MetricName::parse(metric).expect("a test metric is a name"),
        ModelName::parse("subscriptions").expect("a test model is a model"),
        Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("mrr_cents")))),
        Vec::new(),
        column("month"),
        BTreeSet::from([Grain::Month]),
        Vec::new(),
        None,
        Description::parse(format!("owned by {contributor}")).expect("a test description is a description"),
        Audience::Open,
    )
    .expect("no dimensions to duplicate");
    let definitions = Definitions::assemble(vec![model], vec![], vec![metric]).expect("one metric holds together");
    let declared = MetadataCapabilities::of(
        DefinitionCapabilities::of([
            DefinitionKind::Structure,
            DefinitionKind::Metrics,
            DefinitionKind::Grains,
            DefinitionKind::Descriptions,
        ]),
        KnowledgeCapabilities::none(),
    );
    PinnedDefinitions::pin(
        DefinitionVersion::parse("test-1").expect("a test version is a version"),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(
            SourceName::parse(contributor).expect("a test source is a name"),
            Contribution::of(declared),
        ),
    )
    .expect("a single metric pins")
}

#[test]
fn a_higher_precedence_metric_wins_over_a_twin_that_differs_only_in_case() {
    for (alpha, beta) in [(10, 1), (1, 10)] {
        let composed = assemble_weighted_bounded(
            &[
                (declaring("alpha", "recurring_revenue"), CatalogPrecedence::new(alpha)),
                (declaring("beta", "Recurring_Revenue"), CatalogPrecedence::new(beta)),
            ],
            &[],
            DefinitionsByteBound::default(),
        )
        .expect("unequal precedence resolves a folded twin silently");
        let metrics: Vec<(&str, &str)> = composed
            .definitions()
            .metrics()
            .values()
            .map(|metric| (metric.name().as_str(), metric.description()))
            .collect();
        let winner = if alpha > beta {
            ("recurring_revenue", "owned by alpha")
        } else {
            ("Recurring_Revenue", "owned by beta")
        };
        assert_eq!(metrics, [winner], "alpha {alpha}, beta {beta}");
    }
}

#[test]
fn equal_precedence_refuses_a_twin_that_differs_only_in_case_naming_both_sources() {
    let err = assemble_weighted_bounded(
        &[
            (declaring("alpha", "recurring_revenue"), CatalogPrecedence::new(7)),
            (declaring("beta", "Recurring_Revenue"), CatalogPrecedence::new(7)),
        ],
        &[],
        DefinitionsByteBound::default(),
    )
    .expect_err("equal precedence on a folded twin must refuse");
    match err {
        CompositionError::MetricCollision { metric, first, second } => {
            assert_eq!(metric.as_str(), "Recurring_Revenue");
            assert_eq!(first.as_str(), "alpha");
            assert_eq!(second.as_str(), "beta");
        }
        other => panic!("expected a metric collision naming both sources, got {other:?}"),
    }
}
