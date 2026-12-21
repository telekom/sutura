#![forbid(unsafe_code)]
//! `answer_label:` on a metric and on a dimension, through the public [`SemanticCatalog::load`] port
//! over a scratch directory of real documents.
//!
//! An entry keeps its name for asking and answers under its label, so a metric or a dimension named
//! `period` can load. Wrapped in `#[cfg(test)] mod tests` for the reason `tests/refusals.rs` is.

#[cfg(test)]
mod tests {
    use std::error::Error as _;
    use std::path::{Path, PathBuf};

    use sutura_catalog_local::document::InvalidMetricDocument;
    use sutura_catalog_local::{LocalCatalog, LocalCatalogError};
    use sutura_domain::catalog::{InconsistentDefinitions, InvalidAnswerLabel};
    use sutura_domain::model::{DimensionName, InvalidIdentifier, MetricName, SourceName};
    use sutura_domain::pinned::{DefinitionVersion, PinnedDefinitions, SemanticCatalog as _};

    const MODEL: &str = "---\nkind: model\nname: orders\nsource: local\ntable: fct_order\ncolumns: [amount_cents, order_date, region, kind_code]\n---\nOrders.\n";

    fn metric(name: &str, label: Option<&str>, dimensions: &str) -> String {
        let label = label.map_or_else(String::new, |label| format!("answer_label: {label}\n"));
        format!(
            "---\nkind: metric\nname: {name}\n{label}model: orders\nmeasure:\n  simple: {{ aggregate: sum, column: amount_cents }}\ntime_column: order_date\ngrains: [month]\n{dimensions}audience: open\n---\nA metric.\n"
        )
    }

    fn dimension(name: &str, column: &str, label: Option<&str>) -> String {
        let label = label.map_or_else(String::new, |label| format!("    answer_label: {label}\n"));
        format!("  - name: {name}\n    column: {column}\n{label}")
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sutura-catalog-local-labels-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).expect("a scratch directory is creatable");
        dir
    }

    fn written(name: &str, documents: &[(&str, &str)]) -> PathBuf {
        let root = scratch(name);
        for &(file, document) in documents {
            std::fs::write(root.join(file), document).expect("a document is writable");
        }
        root
    }

    fn catalog(root: &Path) -> LocalCatalog {
        LocalCatalog::new(
            SourceName::parse("test").expect("a test name is a name"),
            root.to_path_buf(),
            DefinitionVersion::parse("test-1").expect("a test version is a version"),
        )
    }

    fn loaded(name: &str, documents: &[(&str, &str)]) -> Result<PinnedDefinitions, LocalCatalogError> {
        let root = written(name, documents);
        let outcome = catalog(&root).load();
        drop(std::fs::remove_dir_all(&root));
        outcome
    }

    fn refused(name: &str, documents: &[(&str, &str)]) -> LocalCatalogError {
        loaded(name, documents).expect_err("the catalog must be refused")
    }

    fn metric_name(raw: &str) -> MetricName {
        MetricName::parse(raw).expect("a test name is a name")
    }

    fn dimension_name(raw: &str) -> DimensionName {
        DimensionName::parse(raw).expect("a test name is a name")
    }

    /// The refused metric document, which is where a label's refusal is reported.
    fn metric_refusal(error: LocalCatalogError) -> InvalidMetricDocument {
        let LocalCatalogError::Metric { cause, .. } = error else {
            panic!("expected a refused metric document, got {error:?}");
        };
        cause
    }

    /// The typed label refusal behind a document's refusal, if it has one.
    fn label_cause(cause: &InvalidMetricDocument) -> Option<&InvalidAnswerLabel> {
        let source = cause.source()?;
        source.downcast_ref::<InvalidAnswerLabel>()
    }

    #[test]
    fn a_metric_and_a_dimension_named_period_load_under_their_labels() {
        let dimensions = format!(
            "dimensions:\n{}{}",
            dimension("period", "kind_code", Some("period_kind")),
            dimension("region", "region", None)
        );
        let pinned = loaded(
            "named-period",
            &[
                ("orders.md", MODEL),
                ("period.md", &metric("period", Some("period_value"), &dimensions)),
                ("revenue.md", &metric("revenue", None, &dimensions)),
            ],
        )
        .expect("an entry named period loads when it declares another label");
        let definitions = pinned.definitions();
        let labelled = definitions.metric(&metric_name("period")).expect("the metric keeps its name");
        assert_eq!(labelled.answer_label(), "period_value");
        let revenue = definitions.metric(&metric_name("revenue")).expect("declared");
        assert_eq!(
            revenue.answer_label(),
            "revenue",
            "an entry with no label answers under its name"
        );
        for (metric, period) in [(labelled, "period_kind"), (revenue, "period_kind")] {
            let kept = metric
                .dimension(&dimension_name("period"))
                .expect("the dimension keeps its name");
            assert_eq!(kept.answer_label(), period);
            let region = metric.dimension(&dimension_name("region")).expect("declared");
            assert_eq!(
                region.answer_label(),
                "region",
                "a dimension with no label answers under its name"
            );
        }
    }

    #[test]
    fn a_label_is_part_of_what_the_digest_certifies() {
        let plain = format!("dimensions:\n{}", dimension("region", "region", None));
        let labelled = format!("dimensions:\n{}", dimension("region", "region", Some("area")));
        let digest = |name: &str, dimensions: &str| {
            loaded(
                name,
                &[("orders.md", MODEL), ("revenue.md", &metric("revenue", None, dimensions))],
            )
            .expect("the catalog loads")
            .digest()
            .clone()
        };
        assert_ne!(digest("digest-plain", &plain), digest("digest-labelled", &labelled));
    }

    #[test]
    fn a_cube_dimension_takes_a_label_and_every_measure_answers_under_it() {
        let cube = "---\nkind: cube\nname: sales\nmodel: orders\ntime_column: order_date\ngrains: [month]\ndimensions:\n  - name: period\n    column: kind_code\n    answer_label: period_kind\nmeasures:\n  - name: revenue\n    measure:\n      simple: { aggregate: sum, column: amount_cents }\n    audience: open\n---\nSales.\n";
        let pinned = loaded("cube", &[("orders.md", MODEL), ("sales.md", cube)]).expect("a labelled cube dimension loads");
        let metric = pinned.definitions().metric(&metric_name("sales_revenue")).expect("expanded");
        assert_eq!(
            metric.dimension(&dimension_name("period")).expect("declared").answer_label(),
            "period_kind"
        );
    }

    #[test]
    fn an_unlabelled_metric_named_period_is_refused_and_the_message_names_the_field_that_keeps_the_name() {
        let cause = metric_refusal(refused(
            "metric-period",
            &[("orders.md", MODEL), ("period.md", &metric("period", None, ""))],
        ));
        assert_eq!(
            cause.to_string(),
            "metric period is named period, which is the label the time bucket is projected under; declare an `answer_label:` to keep the name"
        );
        assert_eq!(label_cause(&cause), None);
    }

    #[test]
    fn an_unlabelled_dimension_named_period_is_refused_and_the_message_names_the_field_that_keeps_the_name() {
        let dimensions = format!("dimensions:\n{}", dimension("Period", "kind_code", None));
        let error = refused(
            "dimension-period",
            &[("orders.md", MODEL), ("revenue.md", &metric("revenue", None, &dimensions))],
        );
        assert_eq!(
            error.to_string(),
            "dimension Period of metric revenue is named period, which is the label the time bucket is projected under; declare an `answer_label:` on the dimension to keep the name"
        );
    }

    #[test]
    fn a_malformed_metric_label_is_refused_naming_the_metric_with_the_typed_cause() {
        for (raw, expected) in [
            ("Period", InvalidAnswerLabel::ShadowsTimeBucket),
            (
                "1st",
                InvalidAnswerLabel::Identifier(InvalidIdentifier::BadFirstCharacter { first: '1' }),
            ),
        ] {
            let cause = metric_refusal(refused(
                "metric-label",
                &[("orders.md", MODEL), ("revenue.md", &metric("revenue", Some(raw), ""))],
            ));
            assert_eq!(cause.to_string(), "metric revenue's answer label is not usable", "{raw}");
            assert_eq!(label_cause(&cause), Some(&expected), "{raw}");
        }
    }

    #[test]
    fn a_malformed_dimension_label_is_refused_naming_the_metric_and_the_dimension() {
        let dimensions = format!("dimensions:\n{}", dimension("region", "region", Some("period")));
        let cause = metric_refusal(refused(
            "dimension-label",
            &[("orders.md", MODEL), ("revenue.md", &metric("revenue", None, &dimensions))],
        ));
        assert_eq!(
            cause.to_string(),
            "metric revenue's dimension region declares an answer label that is not usable"
        );
        assert_eq!(label_cause(&cause), Some(&InvalidAnswerLabel::ShadowsTimeBucket));
    }

    #[test]
    fn a_label_spelling_the_metric_name_is_refused_by_the_domain_through_the_load() {
        let dimensions = format!("dimensions:\n{}", dimension("region", "region", Some("revenue")));
        // With a labelled metric only the name check can refuse the dimension's label.
        for (case, metric_label) in [("collision", None), ("collision-labelled", Some("sales"))] {
            let error = refused(
                case,
                &[
                    ("orders.md", MODEL),
                    ("revenue.md", &metric("revenue", metric_label, &dimensions)),
                ],
            );
            assert!(
                matches!(
                    error,
                    LocalCatalogError::Inconsistent {
                        cause: InconsistentDefinitions::DimensionShadowsMeasure { .. }
                    }
                ),
                "{case}: {error:?}"
            );
        }
    }

    #[test]
    fn one_dimension_answered_under_two_labels_by_two_metrics_is_refused_at_the_catalog() {
        let area = format!("dimensions:\n{}", dimension("region", "region", Some("area")));
        let zone = format!("dimensions:\n{}", dimension("region", "region", Some("zone")));
        let error = refused(
            "disagree",
            &[
                ("orders.md", MODEL),
                ("revenue.md", &metric("revenue", None, &area)),
                ("margin.md", &metric("margin", None, &zone)),
            ],
        );
        assert!(
            matches!(
                error,
                LocalCatalogError::Inconsistent {
                    cause: InconsistentDefinitions::DimensionLabelsDisagree { .. }
                }
            ),
            "{error:?}"
        );
    }
}
