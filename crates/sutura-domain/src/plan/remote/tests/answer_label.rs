//! A dimension key crosses under the label its answer carries, and the receiver reads it against the
//! dimensions it declares by that label.

use super::*;
use crate::catalog::AnswerLabel;

/// `revenue` by `channel_name`, which is answered as `label` when one is given.
fn bundle(label: Option<&str>) -> PinnedDefinitions {
    let channel = Dimension::new(
        DimensionName::parse("channel_name").expect("a test dimension is a dimension"),
        column("channel_name"),
        Some(ViaChain::of(vec![relationship_name("orders_channel")]).expect("a chain has a hop")),
        None,
        Description::default(),
    );
    let channel = match label {
        Some(text) => channel.with_answer_label(AnswerLabel::parse(text).expect("a test label is a label")),
        None => channel,
    };
    let revenue = Metric::new(
        metric_name("revenue"),
        model_name("orders"),
        simple("amount_cents"),
        vec![RequiredFilter::Equals {
            column: column("status"),
            value: DimensionValue::parse("paid").expect("a test value is a value"),
        }],
        column("order_date"),
        BTreeSet::from([Grain::Month]),
        vec![channel],
        None,
        Description::default(),
        Audience::Open,
    )
    .expect("one dimension cannot collide");
    PinnedDefinitions::pin(
        DefinitionVersion::parse("test-1").expect("a test version is a version"),
        Definitions::assemble(
            vec![
                model(
                    "orders",
                    "sales",
                    &["id", "amount_cents", "order_date", "status", "channel_id"],
                ),
                model("channels", "sales", &["id", "channel_name"]),
            ],
            vec![relationship("orders_channel", "orders", "channels", "channel_id", "id")],
            vec![revenue],
        )
        .expect("the test bundle is consistent"),
        Knowledge::none(),
        ContributionManifest::single(source("sales"), Contribution::of(MetadataCapabilities::nothing())),
    )
    .expect("the test definitions hash")
}

/// What the ordinary bundle's sender writes for `revenue` by channel, over `pinned`'s digest and
/// under `label` as the dimension key's label.
fn leg_by(pinned: &PinnedDefinitions, label: &str) -> (Value, Vec<ParamValue>) {
    let (mut json, params) = fact();
    json["metric"] = serde_json::to_value(planned(pinned, "revenue")).expect("a digest serializes");
    json["keys"] = json!([{"label": label, "column": {"table": "channels", "column": "channel_name"}}]);
    (json, params)
}

fn labelled_by(pinned: &PinnedDefinitions, label: &str) -> Result<String, LegNotCertified> {
    let (json, params) = leg_by(pinned, label);
    parsed(json, pinned, params).map(|leg| {
        leg.keys()
            .iter()
            .map(|key| key.label().to_owned())
            .collect::<Vec<_>>()
            .join(",")
    })
}

#[test]
fn a_dimension_key_is_certified_under_its_answer_label_and_not_its_name() {
    let labelled = bundle(Some("channel"));
    assert_eq!(
        labelled_by(&labelled, "channel").expect("the label is the dimension's"),
        "channel"
    );
    let refused = labelled_by(&labelled, "channel_name");
    assert!(
        matches!(refused, Err(LegNotCertified::DimensionNotDeclared { ref dimension, .. }) if dimension.as_str() == "channel_name"),
        "the name is not the label: {refused:?}"
    );

    let unlabelled = bundle(None);
    assert_eq!(
        labelled_by(&unlabelled, "channel_name").expect("a dimension with no label answers as its name"),
        "channel_name"
    );
    let refused = labelled_by(&unlabelled, "channel");
    assert!(
        matches!(refused, Err(LegNotCertified::DimensionNotDeclared { .. })),
        "{refused:?}"
    );
}

#[test]
fn a_term_cannot_be_labelled_as_a_dimension() {
    let (mut json, params) = fact();
    json["terms"][0]["label"] = json!("channel_name");
    let refused = parsed(json, &pinned(ORDINARY), params).expect_err("a term is a leaf of the measure");
    assert_eq!(
        refused.to_string(),
        "a term is labelled channel_name, which is not an internal label"
    );
}
