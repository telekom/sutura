//! A dataset that declares one field name twice is ambiguous, so a metric over it is refused rather
//! than bound to whichever field comes first.

use super::*;

#[test]
fn a_field_declared_twice_is_refused() {
    let mut document = model("contract-1", vec![good("recurring_revenue")]);
    let fields = document["datasets"][0]["fields"]
        .as_array_mut()
        .expect("the fixture lists its fields");
    fields.push(field("mrr_cents", "status"));
    let document = serde_json::from_value::<Document>(document).expect("a well-formed document");
    let refusal = render(&document, &executable()).expect_err("an ambiguous field is refused");
    assert!(format!("{refusal:?}").starts_with("RepeatedField"), "{refusal:?}");
    assert_eq!(refusal.reason(), "ossie_metric_repeated_field");
}
