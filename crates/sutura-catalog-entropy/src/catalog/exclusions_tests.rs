//! The consistency refusals an answer label can cause each name the metrics to leave out, so the
//! load assembles again without them instead of failing whole.

use std::collections::BTreeSet;

use sutura_domain::catalog::InconsistentDefinitions as Cause;
use sutura_domain::model::{DimensionName, MetricName};

use super::Exclusions;

fn metric(name: &str) -> MetricName {
    MetricName::parse(name).expect("a metric name")
}

#[test]
fn a_label_refusal_excludes_the_metrics_it_names() {
    let cases = [
        (
            Cause::MetricLabelSpellsName {
                metric: metric("a"),
                other: metric("b"),
            },
            ["a"].as_slice(),
        ),
        (
            Cause::MetricsOneName {
                metrics: vec![metric("a"), metric("b")],
            },
            ["a", "b"].as_slice(),
        ),
        (
            Cause::DimensionLabelsDisagree {
                dimension: DimensionName::parse("region").expect("a dimension name"),
                first: metric("a"),
                second: metric("b"),
            },
            ["a", "b"].as_slice(),
        ),
    ];
    for (cause, named) in cases {
        let mut exclusions = Exclusions::default();
        assert!(exclusions.absorb(&cause), "{cause}");
        let expected: BTreeSet<MetricName> = named.iter().map(|name| metric(name)).collect();
        assert_eq!(exclusions.metrics, expected, "{cause}");
        assert!(!exclusions.absorb(&cause), "{cause}: naming them again adds nothing");
    }
}
