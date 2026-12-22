//! What `Exclusions::absorb` decides for each cause the consistency check can name. The causes a
//! `DataHub` document cannot reach are held here and nowhere else.

use sutura_domain::plan::federated::LinkKind;

use super::*;
use crate::settle::Exclusions;

type Cause = InconsistentDefinitions;

fn metric() -> MetricName {
    MetricName::parse("defective").expect("a test name is a name")
}

fn model() -> ModelName {
    ModelName::parse("bigquery__fct_order").expect("a test model is a model")
}

fn relationship() -> RelationshipName {
    RelationshipName::parse("orders_to_customer").expect("a test relationship is a name")
}

fn dimension() -> DimensionName {
    DimensionName::parse("segment").expect("a test dimension name is a name")
}

fn column() -> ColumnName {
    ColumnName::parse("order_id").expect("a test column is a column")
}

fn source() -> SourceName {
    SourceName::parse("warehouse").expect("a test name is a name")
}

/// Shared calendars exist only on a metric a `DataHub` document cannot declare: `Metric::new` carries
/// none, so no load reaches these three causes and only a direct call does.
#[test]
fn a_shared_calendar_refusal_that_names_a_metric_excludes_it() {
    let causes = [
        Cause::SharedCalendarsShareASource {
            metric: metric(),
            data_system: source(),
            first: model(),
            second: model(),
        },
        Cause::NoSharedCalendarOnSource {
            metric: metric(),
            model: model(),
            data_system: source(),
        },
        Cause::SharedCalendarsDisagreeOnTimeType {
            metric: metric(),
            column: column(),
            first: model(),
            other: model(),
        },
    ];
    for cause in causes {
        let mut excluded = Exclusions::default();
        assert!(excluded.absorb(&cause), "{cause:?}");
        assert_eq!(
            excluded.element(&metric()).map(crate::ElementPath::as_str),
            Some("metric"),
            "{cause:?}"
        );
    }
}

/// A cause about a model or a relationship, a reference to something the catalog does not declare, or
/// the byte bound is not one metric's own declaration, so no metric is left out for it.
#[test]
fn a_refusal_that_is_not_one_metrics_own_declaration_is_not_absorbed() {
    let causes = [
        Cause::DuplicateModel { model: model() },
        Cause::DuplicateRelationship {
            relationship: relationship(),
        },
        Cause::UnknownPrimaryKeyColumn {
            model: model(),
            column: column(),
        },
        Cause::UnknownModel {
            metric: metric(),
            model: model(),
        },
        Cause::UnknownTermModel {
            metric: metric(),
            model: model(),
        },
        Cause::UnknownRelationship {
            metric: metric(),
            dimension: dimension(),
            relationship: relationship(),
        },
        Cause::RelationshipFromUnknownModel {
            relationship: relationship(),
            model: model(),
        },
        Cause::RelationshipToUnknownModel {
            relationship: relationship(),
            model: model(),
        },
        Cause::RelationshipUnknownColumn {
            relationship: relationship(),
            model: model(),
            column: column(),
        },
        Cause::RelationshipComparisonContradicted {
            relationship: relationship(),
            declared: LinkKind::Text,
        },
        Cause::RelationshipObjectStoreModel {
            relationship: relationship(),
            model: model(),
        },
        Cause::DefinitionsTooLarge {
            bytes: 2,
            limit: 1,
            columns: 1,
            descriptions: 1,
            metric_prose: 0,
        },
        Cause::SharedCalendarNotReachable {
            metric: metric(),
            calendar: model(),
            model: model(),
        },
        Cause::DuplicateDimension {
            metric: metric(),
            dimension: dimension(),
        },
        Cause::TwoDimensionsOneLabel {
            metric: metric(),
            first: dimension(),
            second: dimension(),
        },
        Cause::MetricShadowsTimeBucket { metric: metric() },
    ];
    let mut control = Exclusions::default();
    assert!(
        control.absorb(&Cause::NoGrains { metric: metric() }),
        "a metric's own declaration is absorbed, which is what the causes below are held against"
    );
    for cause in causes {
        let mut excluded = Exclusions::default();
        assert!(!excluded.absorb(&cause), "{cause:?}");
        assert_eq!(excluded.element(&metric()), None, "{cause:?}");
    }
}
