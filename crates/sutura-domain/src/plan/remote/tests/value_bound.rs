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

/// The fact leg with a requested `channel_name IN (..)` over `count` more parameters after its own three.
fn channel_in(count: usize) -> (Value, Vec<ParamValue>) {
    let (mut json, mut params) = fact();
    let column = json!({"table": "channels", "column": "channel_name"});
    let params_of = (3..3 + count).collect::<Vec<_>>();
    json["filters"]
        .as_array_mut()
        .expect("filters are a list")
        .push(json!({"origin": "requested", "predicate": {"in": {"column": column, "params": params_of}}}));
    params.extend(vec![ParamValue::Text(String::from("web")); count]);
    (json, params)
}

/// Compared by name so the cell compiles where `LegPart::Values` does not exist yet.
fn names_values(refused: &Result<LegPlan, LegNotCertified>) -> bool {
    matches!(refused, Err(LegNotCertified::TooMany { part, limit })
        if format!("{part:?}") == "Values" && *limit == MAX_VALUES_PER_DIMENSION)
}

#[test]
fn a_remote_filter_binding_more_values_than_a_question_may_is_refused() {
    let (json, params) = region_in(MAX_VALUES_PER_DIMENSION);
    let accepted = parsed(json, &pinned(ORDINARY), params);
    assert!(accepted.is_ok(), "{accepted:?}");

    let (json, params) = region_in(MAX_VALUES_PER_DIMENSION + 1);
    let refused = parsed(json, &pinned(ORDINARY), params);
    assert!(names_values(&refused), "{refused:?}");

    let (json, params) = channel_in(MAX_VALUES_PER_DIMENSION);
    let within = parsed(json, &pinned(ORDINARY), params);
    assert!(!names_values(&within), "{within:?}");

    let (json, params) = channel_in(MAX_VALUES_PER_DIMENSION + 1);
    let refused = parsed(json, &pinned(ORDINARY), params);
    assert!(names_values(&refused), "{refused:?}");
}
