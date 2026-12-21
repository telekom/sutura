//! A definition that declares no label serialises, and so digests, as it did before labels existed;
//! one that declares a label does not.

use super::answer_label_support::*;
use super::*;
use crate::definitions::DefinitionDigest;

/// The definition's serialised form as it was before the field existed, written out by hand.
const OLD_METRIC_JSON: &str = r#"{"name":"revenue","model":"orders","measure":{"simple":{"aggregate":"sum","column":"amount_cents"}},"required_filters":[],"time_column":"order_date","grains":["month"],"dimensions":{"region":{"name":"region","column":"region_code","via":null,"allowed_values":null,"description":""}},"anchor":null,"description":"","audience":"Open"}"#;

fn revenue(answer: Option<&str>) -> Metric {
    metric_as("revenue", answer, vec![dimension_as("region", None)]).expect("loads")
}

#[test]
fn an_unlabelled_definition_serialises_as_it_did_before_labels() {
    assert_eq!(serde_json::to_string(&revenue(None)).expect("serializes"), OLD_METRIC_JSON);
}

#[test]
fn an_unlabelled_definitions_digest_is_the_hash_of_that_form() {
    let digest = DefinitionDigest::of_one(&revenue(None)).expect("digests");
    assert_eq!(
        digest.as_str(),
        "3f86f7cbadbaebf63197685a04471d2cbadcc1251eda4416d350a6c3a7caef0b"
    );
}

#[test]
fn a_label_is_serialised_and_moves_the_digest() {
    let json = serde_json::to_string(&revenue(Some("total"))).expect("serializes");
    assert!(json.contains(r#""answer_label":"total""#), "{json}");
    let dimension = serde_json::to_string(&dimension_as("region", Some("area"))).expect("serializes");
    assert!(dimension.ends_with(r#""answer_label":"area"}"#), "{dimension}");
    let labelled = DefinitionDigest::of_one(&revenue(Some("total"))).expect("digests");
    assert_ne!(labelled, DefinitionDigest::of_one(&revenue(None)).expect("digests"));
}
