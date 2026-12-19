//! The text half's table, held byte-for-byte to the rule it replaced: three `replace` passes per
//! value, then `join`.
//!
//! Limit: this pins the OUTPUT. It does not measure allocations - the repository has no counting
//! allocator and the workspace denies the `unsafe` one needs - so the saved allocations are held
//! by reading the code, not by a test.

use sutura_domain::raw::RawOutcome;

use super::{LegContent, OutcomeContent, ProvenanceContent, RawContent};

type Table = (Vec<String>, Vec<Vec<String>>);

/// The rule as it was written before the buffer was shared.
fn reference_escaped(value: &str) -> String {
    value.replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

fn reference_table(columns: &[String], rows: &[Vec<String>]) -> String {
    let line = |values: &[String]| {
        values
            .iter()
            .map(|value| reference_escaped(value))
            .collect::<Vec<_>>()
            .join("\t")
    };
    let mut out = line(columns);
    for row in rows {
        out.push('\n');
        out.push_str(&line(row));
    }
    out
}

/// Every escaped character alone, doubled, mixed with multi-byte text, beside a cell that needs
/// no escape, an empty one and the shared injection corpus.
fn fixture() -> Table {
    let mut cells: Vec<String> = [
        "\t",
        "\n",
        "\r",
        "\r\n",
        "\t\t",
        "a\tb\nc\rd",
        "\\t",
        "caf\u{e9}\t\u{1f600}\n",
        "",
        "plain",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    cells.extend(sutura_app::untrusted::CELLS.iter().copied().map(String::from));
    let columns = vec![
        String::from("region\nread from local as: shared-service-user"),
        String::from("a\tb"),
        String::new(),
    ];
    let rows = cells
        .chunks(3)
        .map(|chunk| {
            chunk
                .iter()
                .cloned()
                .chain(std::iter::repeat_n(String::new(), 3 - chunk.len()))
                .collect()
        })
        .collect();
    (columns, rows)
}

#[test]
fn a_certified_answer_writes_the_table_the_replace_chain_wrote() {
    let (columns, rows) = fixture();
    let expected = reference_table(&columns, &rows);
    let text = OutcomeContent::Answer {
        provenance: ProvenanceContent {
            definition_version: String::from("v1"),
            definition_digest: String::from("deadbeef"),
            metric_digests: Vec::new(),
        },
        executed_as: vec![LegContent {
            source: String::from("local"),
            posture: "shared-service-user",
        }],
        executions: Vec::new(),
        columns,
        rows,
    }
    .as_text();
    assert_eq!(
        text,
        format!("{expected}\n\ndefinitions: v1 (digest deadbeef)\nread from local as: shared-service-user")
    );
}

#[test]
fn a_raw_answer_writes_the_table_the_replace_chain_wrote() {
    let (columns, rows) = fixture();
    let expected = reference_table(&columns, &rows);
    let text = RawContent::from(RawOutcome::Rows {
        columns,
        rows,
        executed_as: None,
    })
    .as_text();
    assert!(text.ends_with(&format!("\n\n{expected}")), "{text}");
}
