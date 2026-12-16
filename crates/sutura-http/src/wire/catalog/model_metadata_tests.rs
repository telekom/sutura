#![cfg(test)]

use std::collections::BTreeSet;

use sutura_app::catalog_budget::MAX_CATALOG_LISTING_BYTES;
use sutura_domain::capabilities::MetadataCapabilities;
use sutura_domain::catalog::{Audience, AudienceGrant, Definitions, GrantedAudiences, Metric, Model};
use sutura_domain::knowledge::Knowledge;
use sutura_domain::measure::{AggregatedColumn, Measure, Term};
use sutura_domain::model::{Aggregate, AudienceId, Grain, MetricName, ModelName, TableName};
use sutura_domain::pinned::view::ScopedView;
use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

use super::CatalogBody;
use crate::testing::{column, description, source};

fn name(raw: &str) -> ModelName {
    ModelName::parse(raw).expect("a test model is a model")
}

fn restricted_to(raw: &str) -> Audience {
    Audience::Restricted(
        AudienceGrant::parse(BTreeSet::from([AudienceId::parse(raw).expect("a test audience id is one")]))
            .expect("one id grants"),
    )
}

/// A queryable model with the text a catalog reader would attach to it, no audience of its own.
fn annotated(raw: &str, tags: Vec<String>) -> Model {
    Model::new(
        name(raw),
        source(),
        TableName::parse(raw).expect("a test table is a table"),
        BTreeSet::from([column("amount_cents")]),
        description(&format!("Concept text for {raw}.")),
    )
    .with_tags(tags)
    .with_discovery_annotations([format!("{raw} glossary term")], Vec::<String>::new())
}

fn pin(models: Vec<Model>) -> PinnedDefinitions {
    let metrics = models
        .iter()
        .map(|model| {
            Metric::new(
                MetricName::parse(format!("{}_total", model.name().as_str())).expect("a test metric is a metric"),
                model.name().clone(),
                Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount_cents")))),
                Vec::new(),
                column("amount_cents"),
                BTreeSet::from([Grain::Day]),
                Vec::new(),
                None,
                description("A total."),
                Audience::Open,
            )
            .expect("no dimensions to duplicate")
        })
        .collect();
    let definitions = Definitions::assemble(models, vec![], metrics).expect("the test bundle is consistent");
    PinnedDefinitions::pin(
        DefinitionVersion::parse("test-1").expect("a test version is a version"),
        definitions.clone(),
        Knowledge::none(),
        ContributionManifest::single(
            source(),
            Contribution::of(MetadataCapabilities::produced(&definitions, &Knowledge::none())),
        ),
    )
    .expect("the test definitions hash")
}

fn body_for(view: &ScopedView<'_>, prose: sutura_config::CatalogProse, raw: &str) -> serde_json::Value {
    let model = name(raw);
    serde_json::to_value(CatalogBody::of(view, prose, Some(&model), None, None)).expect("the catalog body serializes")
}

#[test]
fn a_queryable_models_description_tags_and_terms_are_served_beside_its_metrics() {
    let bundle = pin(vec![annotated(
        "orders",
        vec![String::from("urn:li:tag:finance"), String::from("core")],
    )]);
    let json = body_for(
        &ScopedView::everything(&bundle),
        sutura_config::CatalogProse::Quoted,
        "orders",
    );
    assert_eq!(
        json["model_metadata"],
        serde_json::json!({
            "description": "Concept text for orders.",
            "tags": ["core", "finance"],
            "terms": ["orders glossary term"],
        })
    );
    assert_eq!(json["metrics"][0]["name"], "orders_total", "{json}");
    assert!(json.get("discovery_model").is_none(), "{json}");
    assert!(json.get("model_metadata_omitted").is_none(), "{json}");
}

#[test]
fn omitted_prose_withholds_a_queryable_models_description_and_terms_but_not_its_tags() {
    let bundle = pin(vec![annotated("orders", vec![String::from("core")])]);
    let json = body_for(
        &ScopedView::everything(&bundle),
        sutura_config::CatalogProse::Omitted,
        "orders",
    );
    assert_eq!(json["model_metadata"], serde_json::json!({"tags": ["core"]}));
    assert!(!json.to_string().contains("Concept text"), "{json}");
    assert!(!json.to_string().contains("glossary term"), "{json}");

    let untagged = pin(vec![annotated("orders", Vec::new())]);
    let json = body_for(
        &ScopedView::everything(&untagged),
        sutura_config::CatalogProse::Omitted,
        "orders",
    );
    assert!(
        json.get("model_metadata").is_none(),
        "nothing left to say is no field: {json}"
    );
}

#[test]
fn a_queryable_models_metadata_follows_the_callers_visibility() {
    let finance = annotated("ledger", vec![String::from("finance")]).with_audience(restricted_to("finance"));
    let sales = annotated("pipeline", vec![String::from("sales")]).with_audience(restricted_to("sales"));
    let bundle = pin(vec![finance, sales]);
    let view = ScopedView::granted_by(
        &bundle,
        GrantedAudiences::of(BTreeSet::from([
            AudienceId::parse("finance").expect("a test audience id is one")
        ])),
    );

    let seen = body_for(&view, sutura_config::CatalogProse::Quoted, "ledger");
    assert_eq!(seen["model_metadata"]["description"], "Concept text for ledger.", "{seen}");

    let withheld = body_for(&view, sutura_config::CatalogProse::Quoted, "pipeline");
    assert!(withheld.get("model_metadata").is_none(), "{withheld}");
    assert!(!withheld.to_string().contains("Concept text for pipeline"), "{withheld}");
    assert!(!withheld.to_string().contains("pipeline glossary term"), "{withheld}");
}

#[test]
fn metadata_over_the_shared_bound_is_left_out_and_flagged_never_truncated() {
    let tags = (0..8_000).map(|index| format!("tag-{index:05}-padding")).collect();
    let bundle = pin(vec![annotated("orders", tags)]);
    let model = name("orders");
    let body = CatalogBody::of(
        &ScopedView::everything(&bundle),
        sutura_config::CatalogProse::Quoted,
        Some(&model),
        None,
        None,
    );
    let json = serde_json::to_value(&body).expect("the catalog body serializes");
    assert_eq!(json["model_metadata_omitted"], true, "{json}");
    assert!(json.get("model_metadata").is_none(), "{json}");
    assert_eq!(json["metrics"][0]["name"], "orders_total", "the metrics still fit: {json}");
    let bytes = serde_json::to_vec(&body).expect("the catalog body serializes").len();
    assert!(bytes <= MAX_CATALOG_LISTING_BYTES, "response used {bytes} bytes");
}
