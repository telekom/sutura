//! Two measures of one cube whose names differ only in case are one measure, refused naming the
//! cube, instead of reaching the consistency check as two metrics of one label.

use super::Description;
use super::cube::{CubeDoc, InvalidCubeDocument};

/// One measure, with `NAME` to be replaced.
const MEASURE: &str =
    "  - name: NAME\n    measure:\n      simple: { aggregate: sum, column: amount_cents }\n    audience: open\n";

fn cube(measures: &[&str]) -> CubeDoc {
    let listed = measures
        .iter()
        .map(|name| MEASURE.replace("NAME", name))
        .collect::<Vec<_>>()
        .concat();
    serde_norway::from_str(&format!(
        "kind: cube\nname: sales\nmodel: orders\ntime_column: order_date\ngrains: [month]\nmeasures:\n{listed}"
    ))
    .expect("a cube document")
}

#[test]
fn measures_that_differ_only_in_case_are_refused_and_two_that_differ_in_spelling_load() {
    let refused = cube(&["revenue", "margin", "Revenue"])
        .into_domain(&Description::default())
        .expect_err("a case twin of a measure is refused");
    assert!(
        matches!(refused, InvalidCubeDocument::MeasuresOneLabel { ref cube, ref first, ref second }
            if cube.as_str() == "sales" && first.as_str() == "revenue" && second.as_str() == "Revenue"),
        "{refused:?}"
    );
    assert_eq!(
        refused.to_string(),
        "cube sales declares measures revenue and Revenue, which are one label once case is folded"
    );
    let repeated = cube(&["revenue", "revenue"])
        .into_domain(&Description::default())
        .expect_err("an exact repeat of a measure is refused");
    assert!(
        matches!(repeated, InvalidCubeDocument::DuplicateMeasure { ref cube, ref measure }
            if cube.as_str() == "sales" && measure.as_str() == "revenue"),
        "{repeated:?}"
    );
    let loaded = cube(&["revenue", "margin"])
        .into_domain(&Description::default())
        .expect("two measures that fold apart load");
    assert_eq!(loaded.len(), 2);
}
