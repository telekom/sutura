//! A filter may bind no more values than a question may name for one dimension.

use super::*;
use crate::catalog::MAX_VALUES_PER_DIMENSION;

/// `region_leg` with its one filter `region_name IN (..)` over `count` parameters, each `"EMEA"`.
fn region_in(count: usize) -> (Value, Vec<ParamValue>) {
    let (leg, _) = region_leg(&pinned(ORDINARY));
    let mut json = sent(&leg);
    let column = json["filters"][0]["predicate"]["equals"]["column"].clone();
    json["filters"][0]["predicate"] = json!({"in": {"column": column, "params": (0..count).collect::<Vec<_>>()}});
    (json, vec![ParamValue::Text(String::from("EMEA")); count])
}

#[test]
fn a_remote_filter_binding_more_values_than_a_question_may_is_refused() {
    let (json, params) = region_in(MAX_VALUES_PER_DIMENSION);
    let accepted = parsed(json, &pinned(ORDINARY), params);
    assert!(accepted.is_ok(), "{accepted:?}");

    let (json, params) = region_in(MAX_VALUES_PER_DIMENSION + 1);
    let refused = parsed(json, &pinned(ORDINARY), params);
    assert!(
        matches!(refused, Err(LegNotCertified::TooMany { limit, .. }) if limit == MAX_VALUES_PER_DIMENSION),
        "{refused:?}"
    );
}
