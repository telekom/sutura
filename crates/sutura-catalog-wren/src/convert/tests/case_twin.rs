//! Two measures that convert to metrics whose names differ only in case are one metric to the
//! loader, so the later one is refused by itself instead of writing a catalog that fails to load.

use super::{converted_cubes, kinds_and_names, planned};

#[test]
fn a_measure_whose_metric_differs_only_in_case_from_a_planned_one_refuses_only_itself() {
    let converted = converted_cubes(&[("sales", &["total", "Total", "margin"]), ("Sales", &["margin"])]);
    assert_eq!(planned(&converted), [("sales", vec!["total", "margin"])]);
    assert_eq!(
        kinds_and_names(&converted),
        [("duplicate_metric", "sales.Total"), ("duplicate_metric", "Sales.margin")]
    );
}
