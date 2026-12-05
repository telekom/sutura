//! A column named the way a real source names it - a space, digits-only, a leading digit - loads
//! as a column rather than being skipped as `invalid_column` (`github.com/telekom/sutura#2152`
//! part a). Split from `skip_and_report.rs` to keep that file under the line cap.

use super::*;

#[test]
fn a_column_named_the_way_a_source_system_names_it_is_not_skipped() {
    let snapshot = Snapshot::new(
        vec![dataset(
            "fct_order",
            &["amount_cents", "Zip Code", "16630"],
            "Net revenue orders.",
        )],
        Vec::new(),
        Vec::new(),
    );
    let catalog = over(snapshot);
    let pinned = catalog.load().expect("every field is a usable column now");
    let model = pinned.definitions().models().values().next().expect("the dataset is a model");
    let mut names = model.columns().map(|column| column.name().to_string()).collect::<Vec<_>>();
    names.sort();
    assert_eq!(
        names,
        ["16630", "Zip Code", "amount_cents"],
        "a space, and a digits-only name, are columns, not skips"
    );
    assert!(
        catalog.last_report().is_none_or(|report| report.is_empty()),
        "nothing here should have been skipped"
    );
}
