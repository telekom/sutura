//! A metric document's dimension may declare the label its answer column carries. The label is
//! parsed where the document is decoded, and a document without one is written as it always was.

use std::collections::BTreeMap;

use crate::catalog::metric_document::decode;
use crate::definitions::DefinitionDigest;
use crate::model::IdentifierDialect;

fn document(dimension: &str) -> String {
    format!(
        r#"{{"model":"orders","measure":{{"simple":{{"aggregate":"count","column":"id"}}}},"time_column":"created_at","grains":["day"],"dimensions":[{dimension}]}}"#
    )
}

fn read(dimension: &str) -> Result<crate::catalog::metric_document::SuturaContent, serde_json::Error> {
    decode(
        &document(dimension),
        IdentifierDialect::Conservative,
        &BTreeMap::new(),
        &BTreeMap::new(),
    )
}

#[test]
fn a_dimension_label_is_read_and_a_document_without_one_is_written_as_before() {
    let labelled = read(r#"{"name":"period","column":"p","answer_label":"period_value"}"#).expect("a label loads");
    let dimension = labelled.dimensions()[0].clone();
    assert_eq!(
        serde_json::to_string(&dimension).expect("a dimension serializes"),
        r#"{"name":"period","column":"p","allowed_values":null,"description":"","answer_label":"period_value"}"#
    );
    assert_eq!(
        dimension.into_domain().expect("a dimension converts").answer_label(),
        "period_value"
    );

    let plain = read(r#"{"name":"region","column":"r"}"#).expect("a dimension with no label loads");
    assert_eq!(
        serde_json::to_string(&plain.dimensions()[0]).expect("a dimension serializes"),
        r#"{"name":"region","column":"r","allowed_values":null,"description":""}"#
    );
    assert_eq!(
        plain.dimensions()[0]
            .clone()
            .into_domain()
            .expect("a dimension converts")
            .answer_label(),
        "region"
    );
    let null = read(r#"{"name":"region","column":"r","answer_label":null}"#).expect("a null label is no label");
    assert_eq!(null, plain);
}

#[test]
fn a_dimension_label_that_is_not_a_label_refuses_the_document() {
    read(r#"{"name":"region","column":"r","answer_label":"area"}"#).expect("a usable label loads");
    for label in [
        r#""period""#,
        r#""Period""#,
        r#""1st""#,
        r#""two words""#,
        r#""""#,
        "7",
        "true",
        "[]",
    ] {
        let dimension = format!(r#"{{"name":"region","column":"r","answer_label":{label}}}"#);
        read(&dimension).expect_err(&dimension);
    }
    read(r#"{"name":"region","column":"r","label":"area"}"#).expect_err("an unknown field is still refused");
}

#[test]
fn a_dimension_label_moves_the_definition_digest() {
    let digest = |dimension: &str| {
        let content = read(dimension).expect("a document with this dimension loads");
        let dimension = content.dimensions()[0].clone().into_domain().expect("a dimension converts");
        DefinitionDigest::of_one(&super::metric("revenue", vec![dimension])).expect("a metric digests")
    };
    let plain = digest(r#"{"name":"region","column":"r"}"#);
    let labelled = digest(r#"{"name":"region","column":"r","answer_label":"area"}"#);
    assert_ne!(labelled, plain);
    assert_eq!(labelled, digest(r#"{"name":"region","column":"r","answer_label":"area"}"#));
}
