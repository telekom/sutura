//! Prose `DataHub` serves keeps its line endings as `\n`: a CRLF description is kept, not dropped
//! whole, while every other control character is still refused and counted.

use super::*;
use crate::document::ColumnMetadata;

/// A description and the number of `invalid_column_description` skips the load counted.
type Outcome<D> = (D, Option<usize>);

const LF: &str = "formula: IF [Status Code] = 0\nTHEN 101\nELSE 0\nEND";

fn crlf_dataset(column_description: &str, dataset_description: &str) -> DatasetAspect {
    dataset("fct_order", &["calc_flag"], dataset_description).with_column_metadata([(
        "calc_flag".to_owned(),
        ColumnMetadata::new(None, Some(column_description.to_owned())),
    )])
}

/// The metadata-only column's description.
fn metadata_column(description: &str) -> Outcome<Option<String>> {
    let catalog = over(Snapshot::new(
        vec![crlf_dataset(description, "Orders.")],
        Vec::new(),
        Vec::new(),
    ))
    .with_metadata_only(true);
    let pinned = catalog.load().expect("the model and column remain available");
    let model = pinned.definitions().models().values().next().expect("the dataset is a model");
    let column = model.metadata_columns().first().expect("the column remains");
    let skipped = catalog
        .last_report()
        .and_then(|report| report.counts().get("invalid_column_description").copied());
    (column.description().map(str::to_owned), skipped)
}

/// The bound column's description.
fn bound_column(description: &str) -> Outcome<String> {
    let catalog = over(Snapshot::new(
        vec![crlf_dataset(description, "Orders.")],
        Vec::new(),
        Vec::new(),
    ));
    let pinned = catalog.load().expect("the model loads with its column");
    let model = pinned.definitions().models().values().next().expect("the dataset is a model");
    let column = model.columns().next().expect("the column remains");
    let skipped = catalog
        .last_report()
        .and_then(|report| report.counts().get("invalid_column_description").copied());
    (column.description().to_owned(), skipped)
}

#[test]
fn a_metadata_only_column_description_with_crlf_is_kept_as_the_lf_text() {
    let (kept, skipped) = metadata_column(&LF.replace('\n', "\r\n"));
    assert_eq!(
        kept.as_deref(),
        Some(LF),
        "a CRLF line ending drops the whole column description"
    );
    assert_eq!(skipped, None);
    assert_eq!(
        metadata_column(LF),
        (Some(LF.to_owned()), None),
        "the LF text is kept as it was"
    );
    let (refused, skipped) = metadata_column("mojibake\u{85}here\r\nnext");
    assert_eq!(refused, None, "a C1 control is refused beside a CRLF");
    assert_eq!(skipped, Some(1));
}

#[test]
fn a_bound_column_description_with_crlf_is_kept_as_the_lf_text() {
    let (kept, skipped) = bound_column(&LF.replace('\n', "\r\n"));
    assert_eq!(kept, LF, "a CRLF line ending drops the whole column description");
    assert_eq!(skipped, None);
    let (refused, skipped) = bound_column("mojibake\u{85}here\r\nnext");
    assert_eq!(refused, "", "a C1 control is refused beside a CRLF");
    assert_eq!(skipped, Some(1));
}

#[test]
fn a_lone_carriage_return_is_folded_to_a_line_feed() {
    assert_eq!(metadata_column("one\rtwo\r\r\nthree").0.as_deref(), Some("one\ntwo\n\nthree"));
    assert_eq!(bound_column("one\rtwo").0, "one\ntwo");
    assert_eq!(
        metadata_column("one\ntwo").0.as_deref(),
        Some("one\ntwo"),
        "LF text is kept as it was"
    );
    assert_eq!(
        metadata_column("one\u{85}two\r").0,
        None,
        "a C1 control is refused beside a CR"
    );
}

#[test]
fn a_dataset_description_with_crlf_is_kept_as_the_lf_text() {
    let snapshot = Snapshot::new(
        vec![crlf_dataset("A column.", "Net revenue\r\norders.")],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("the model loads");
    let model = pinned.definitions().models().values().next().expect("the dataset is a model");
    assert_eq!(model.description(), "Net revenue\norders.");
    let skipped = catalog
        .last_report()
        .and_then(|report| report.counts().get("invalid_description").copied());
    assert_eq!(skipped, None, "the description is not counted as skipped");

    let refused = over(Snapshot::new(
        vec![crlf_dataset("A column.", "Net\u{85}revenue\r\n")],
        Vec::new(),
        Vec::new(),
    ));
    let pinned = refused.load().expect("the model loads with its description dropped");
    let model = pinned.definitions().models().values().next().expect("the dataset is a model");
    assert_eq!(model.description(), "");
    assert_eq!(
        refused
            .last_report()
            .and_then(|report| report.counts().get("invalid_description").copied()),
        Some(1)
    );
}

#[test]
fn a_strict_load_keeps_a_crlf_description_and_still_refuses_a_c1_control() {
    let kept = over(Snapshot::new(vec![crlf_dataset("a\r\nb", "c\r\nd")], Vec::new(), Vec::new())).with_strict(true);
    let pinned = kept.load().expect("a CRLF description is not a refusal");
    assert_eq!(
        pinned.definitions().models().values().next().expect("a model").description(),
        "c\nd"
    );

    let refused = over(Snapshot::new(vec![crlf_dataset("a\u{85}b", "c")], Vec::new(), Vec::new())).with_strict(true);
    let error = refused
        .load()
        .expect_err("a C1 control in a column description refuses a strict load");
    assert!(
        matches!(error, DataHubError::ColumnDescription { ref column, .. } if column.as_str() == "calc_flag"),
        "{error:?}"
    );
}

#[test]
fn a_metric_description_with_a_crlf_escape_is_kept_as_the_lf_text() {
    let content = |description: &str| {
        format!(
            concat!(
                r#"{{"model":"bigquery__fct_order","measure":{{"simple":{{"aggregate":"sum","column":"amount_cents"}}}},"#,
                r#""time_column":"order_date","grains":["month"],"description":"{}"}}"#
            ),
            description
        )
    };
    let described = |description: &str| {
        let catalog = over(corpus_carrying(&content(description)));
        let pinned = catalog.load().expect("the bundle loads");
        let metric = pinned
            .definitions()
            .metrics()
            .values()
            .next()
            .map(|metric| metric.description().to_owned());
        let skipped = catalog
            .last_report()
            .and_then(|report| report.counts().get("invalid_metric_description").copied());
        (metric, skipped)
    };
    assert_eq!(
        described(r"Net\r\nrevenue.").0.as_deref(),
        Some("Net\nrevenue."),
        "a CRLF escape drops the description"
    );
    assert_eq!(
        described(r"Net\nrevenue.").0.as_deref(),
        Some("Net\nrevenue."),
        "the LF text is kept as it was"
    );
    let (refused, skipped) = described(r"Net\u0085revenue.\r\n");
    assert_eq!(refused.as_deref(), Some(""), "a C1 control is refused beside a CRLF");
    assert_eq!(skipped, Some(1));
}
