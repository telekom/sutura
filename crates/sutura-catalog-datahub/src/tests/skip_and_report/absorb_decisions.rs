//! What `Exclusions::absorb` decides for the causes a `DataHub` document cannot reach, and for the
//! refusals no record's defect explains. The causes a load reaches are held in `never_refuse` and
//! `metric_local_defects`.

use sutura_domain::plan::federated::LinkKind;

use super::*;
use crate::ElementPath;
use crate::settle::{Absorbed, Exclusions};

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
/// none, so no load reaches these four causes and only a direct call does.
#[test]
fn a_shared_calendar_refusal_leaves_out_the_metric_it_names() {
    let causes = [
        (
            Cause::SharedCalendarsShareASource {
                metric: metric(),
                data_system: source(),
                first: model(),
                second: model(),
            },
            "metric",
        ),
        (
            Cause::NoSharedCalendarOnSource {
                metric: metric(),
                model: model(),
                data_system: source(),
            },
            "metric",
        ),
        (
            Cause::SharedCalendarsDisagreeOnTimeType {
                metric: metric(),
                column: column(),
                first: model(),
                other: model(),
            },
            "metric",
        ),
        (
            Cause::SharedCalendarNotReachable {
                metric: metric(),
                calendar: model(),
                model: model(),
            },
            "bigquery__fct_order",
        ),
    ];
    for (cause, element) in causes {
        let mut excluded = Exclusions::default();
        assert_eq!(excluded.absorb(&cause), Absorbed::Excluded, "{cause:?}");
        assert_eq!(
            excluded.metric(&metric()).map(ElementPath::as_str),
            Some(element),
            "{cause:?}"
        );
    }
}

/// `RelationshipComparisonContradicted` needs a declared comparison, which `convert_relationship`
/// never sets, so a load does not reach it either.
#[test]
fn a_relationship_refusal_leaves_out_the_relationship_it_names() {
    let causes = [
        (
            Cause::RelationshipFromUnknownModel {
                relationship: relationship(),
                model: model(),
            },
            "bigquery__fct_order",
        ),
        (
            Cause::RelationshipToUnknownModel {
                relationship: relationship(),
                model: model(),
            },
            "bigquery__fct_order",
        ),
        (
            Cause::RelationshipObjectStoreModel {
                relationship: relationship(),
                model: model(),
            },
            "bigquery__fct_order",
        ),
        (
            Cause::RelationshipUnknownColumn {
                relationship: relationship(),
                model: model(),
                column: column(),
            },
            "order_id",
        ),
        (
            Cause::RelationshipComparisonContradicted {
                relationship: relationship(),
                declared: LinkKind::Text,
            },
            "relationship",
        ),
        (
            Cause::DuplicateRelationship {
                relationship: relationship(),
            },
            "relationship",
        ),
    ];
    for (cause, element) in causes {
        let mut excluded = Exclusions::default();
        assert_eq!(excluded.absorb(&cause), Absorbed::Excluded, "{cause:?}");
        assert_eq!(
            excluded.relationship(&relationship()).map(ElementPath::as_str),
            Some(element),
            "{cause:?}"
        );
        assert_eq!(excluded.metric(&metric()), None, "{cause:?}");
    }
}

/// A cause that names what is already left out would repeat on the next assembly.
#[test]
fn a_cause_that_names_what_is_already_left_out_has_stalled() {
    let metric_cause = Cause::NoGrains { metric: metric() };
    let relationship_cause = Cause::DuplicateRelationship {
        relationship: relationship(),
    };
    let mut excluded = Exclusions::default();
    for cause in [metric_cause, relationship_cause] {
        assert_eq!(excluded.absorb(&cause), Absorbed::Excluded, "{cause:?}");
        assert_eq!(excluded.absorb(&cause), Absorbed::Stalled, "{cause:?}");
    }
}

/// The byte cap bounds the whole set, so no one record is the one to leave out. The other five
/// are raised by no load: `convert_model` skips every dataset of a colliding model name,
/// `Model::with_primary_key` alone raises `UnknownPrimaryKeyColumn`, and `Metric::new` alone raises the
/// last three.
#[test]
fn a_byte_cap_and_the_causes_no_load_reaches_are_refused() {
    let causes = [
        Cause::DefinitionsTooLarge {
            bytes: 2,
            limit: 1,
            columns: 1,
            descriptions: 1,
            metric_prose: 0,
        },
        Cause::DuplicateModel { model: model() },
        Cause::UnknownPrimaryKeyColumn {
            model: model(),
            column: column(),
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
    for cause in causes {
        let mut excluded = Exclusions::default();
        assert_eq!(excluded.absorb(&cause), Absorbed::Refused, "{cause:?}");
        assert_eq!(excluded.metric(&metric()), None, "{cause:?}");
        assert_eq!(excluded.relationship(&relationship()), None, "{cause:?}");
    }
}
