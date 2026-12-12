use super::*;

#[test]
fn shared_metric_document_preserves_filters_terms_and_relationship_chains() {
    let metric = r#"{
        "model":"orders",
        "measure":{"ratio":{
            "numerator":{"aggregate":"sum","column":"amount","model":"payments"},
            "denominator":{"count_if":"settled"},
            "zero_denominator":"yields_null"
        }},
        "time_column":"created_at",
        "grains":["day"],
        "required_filters":[
            {"equals":{"column":"state","value":"paid"}},
            {"not_equals":{"column":"region","value":"test"}},
            {"is_true":{"column":"settled"}},
            {"is_not_null":{"column":"amount"}}
        ],
        "dimensions":[
            {"name":"state","column":"state"},
            {"name":"region","column":"region","via":"customer"},
            {"name":"country","column":"country","via":["customer","address"]}
        ]
    }"#;
    let read = |raw| decode(raw, IdentifierDialect::Conservative, &BTreeMap::new(), &BTreeMap::new());
    let document = read(metric).expect("certified ratio");
    assert!(matches!(
        document.measure(),
        Measure::Ratio {
            numerator: Term::Aggregate(_),
            denominator: Term::CountIf { .. },
            zero_denominator: ZeroDenominator::Null,
        }
    ));
    assert!(matches!(
        document.required_filters(),
        [
            RequiredFilter::Equals { .. },
            RequiredFilter::NotEquals { .. },
            RequiredFilter::IsTrue { .. },
            RequiredFilter::IsNotNull { .. }
        ]
    ));

    let written = serde_json::to_value(&document).expect("wire document");
    let dimensions = written["dimensions"].as_array().expect("dimension list");
    assert_eq!(dimensions[0].get("via"), None);
    assert_eq!(dimensions[1]["via"], "customer");
    assert_eq!(dimensions[2]["via"], serde_json::json!(["customer", "address"]));

    let encoded = serde_json::to_string(&document).expect("encoded");
    assert_eq!(read(&encoded).expect("same metric"), document);
    let invalid = metric.replace(r#""count_if":"settled""#, r#""count_if":"settled","column":"state""#);
    assert!(read(&invalid).unwrap_err().to_string().contains("invalid measure term"));
}
