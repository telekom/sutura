#![cfg(test)]

use std::collections::BTreeSet;

use sutura_app::catalog_budget::MAX_CATALOG_LISTING_BYTES;
use sutura_domain::capabilities::MetadataCapabilities;
use sutura_domain::catalog::{
    Audience, AudienceGrant, Definitions, Description, GrantedAudiences, Metric, Model, lineage_bundle, metadata_bundle,
};
use sutura_domain::knowledge::Knowledge;
use sutura_domain::measure::{AggregatedColumn, Measure, Term};
use sutura_domain::model::{Aggregate, AudienceId, Grain, MetricName, ModelName, TableName};
use sutura_domain::pinned::view::ScopedView;
use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

use super::CatalogBody;
use crate::testing::{column, description, source};

#[test]
fn discovery_model_lookup_returns_raw_dataset_nested_paths_descriptions_and_tags_under_the_bound() {
    let bundle = metadata_bundle().expect("the discovery fixture builds");
    let view = ScopedView::everything(&bundle);
    let model = ModelName::parse("orders").expect("a test model is a model");
    let body = CatalogBody::of(&view, sutura_config::CatalogProse::Quoted, Some(&model), None, None);
    let json = serde_json::to_value(&body).expect("the catalog body serializes");
    assert_eq!(json["discovery_model"]["dataset"], "analytics.marts.orders");
    assert_eq!(json["discovery_model"]["tags"][0], "commerce");
    assert_eq!(json["discovery_model"]["description"], "Discovered orders.");
    assert_eq!(json["discovery_model"]["columns"][0]["name"], "customer.id");
    assert_eq!(json["discovery_model"]["columns"][0]["description"], "Customer identifier.");
    assert_eq!(json["discovery_model"]["columns"][0]["tags"][0], "key");
    assert_eq!(json["discovery_model"]["columns"][1]["name"], "customer.address.city");
    assert_eq!(json["discovery_model"]["columns"][1]["description"], "Customer city.");
    assert_eq!(json["discovery_model"]["columns"][1]["tags"][0], "location");
    assert_eq!(json["discovery_model"]["columns"][0]["primary_key"], true);
    assert_eq!(json["discovery_model"]["columns"][0]["nullable"], false);
    assert!(json["discovery_model"]["columns"][1].get("primary_key").is_none(), "{json}");
    assert_eq!(json["discovery_model"]["domains"][0], "Finance");
    assert_eq!(
        json["discovery_model"]["active_incidents"][0],
        serde_json::json!({"kind": "freshness", "count": 2})
    );
    assert!(json.get("discovery_model_omitted").is_none(), "{json}");
    let bytes = serde_json::to_vec(&body).expect("the catalog body serializes").len();
    assert!(bytes <= MAX_CATALOG_LISTING_BYTES, "response used {bytes} bytes");

    let omitted = CatalogBody::of(&view, sutura_config::CatalogProse::Omitted, Some(&model), None, None);
    let omitted = serde_json::to_value(omitted).expect("the catalog body serializes");
    assert!(omitted["discovery_model"].get("description").is_none(), "{omitted}");
    assert!(
        omitted["discovery_model"]["columns"][0].get("description").is_none(),
        "{omitted}"
    );
    assert_eq!(omitted["discovery_model"]["columns"][0]["tags"][0], "key");
    assert!(omitted["discovery_model"].get("domains").is_none(), "{omitted}");
    assert_eq!(omitted["discovery_model"]["active_incidents"][0]["count"], 2);
}

#[test]
fn discovery_model_lookup_serves_structured_properties_only_where_prose_is_quoted() {
    let bundle = metadata_bundle().expect("the discovery fixture builds");
    let view = ScopedView::everything(&bundle);
    let model = ModelName::parse("orders").expect("a test model is a model");
    let quoted = CatalogBody::of(&view, sutura_config::CatalogProse::Quoted, Some(&model), None, None);
    let json = serde_json::to_value(&quoted).expect("the catalog body serializes");
    assert_eq!(
        json["discovery_model"]["structured_properties"],
        serde_json::json!([{ "name": "Contract status", "values": ["ACTIVE"] }])
    );
    let omitted = CatalogBody::of(&view, sutura_config::CatalogProse::Omitted, Some(&model), None, None);
    let json = serde_json::to_value(&omitted).expect("the catalog body serializes");
    assert!(json["discovery_model"].get("structured_properties").is_none(), "{json}");
}

fn discovery_model(view: &ScopedView<'_>) -> serde_json::Value {
    let model = ModelName::parse("orders").expect("a test model is a model");
    let body = CatalogBody::of(view, sutura_config::CatalogProse::Omitted, Some(&model), None, None);
    serde_json::to_value(body).expect("the catalog body serializes")["discovery_model"].clone()
}

#[test]
fn a_model_lookup_carries_lineage_and_siblings_without_naming_a_withheld_model() {
    let bundle = lineage_bundle().expect("the lineage fixture builds");
    let served = discovery_model(&ScopedView::granted_by(&bundle, GrantedAudiences::none()));
    assert_eq!(
        served["lineage"]["upstreams"],
        serde_json::json!([
            {"model": "raw_orders", "kind": "copy"},
            {"model": "outside_scope", "kind": "transformed"},
        ])
    );
    assert_eq!(served["lineage"]["columns"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        served["siblings"],
        serde_json::json!({"primary": true, "members": [{"model": "raw_orders", "platform": "bigquery"}]})
    );
    assert_eq!(
        served["foreign_keys"],
        serde_json::json!([{"columns": ["id"], "references": "raw_orders", "referenced_columns": ["id"]}])
    );
    assert!(!served.to_string().contains("finance_ledger"), "{served}");
}

#[test]
fn the_whole_bundle_view_names_every_upstream_sibling_and_key() {
    let bundle = lineage_bundle().expect("the lineage fixture builds");
    let served = discovery_model(&ScopedView::everything(&bundle));
    assert_eq!(served["lineage"]["upstreams"].as_array().map(Vec::len), Some(3));
    assert_eq!(served["siblings"]["members"].as_array().map(Vec::len), Some(2));
    assert_eq!(served["foreign_keys"].as_array().map(Vec::len), Some(2));
}

fn discovery_json(prose: sutura_config::CatalogProse) -> serde_json::Value {
    let bundle = metadata_bundle().expect("the discovery fixture builds");
    let view = ScopedView::everything(&bundle);
    let model = ModelName::parse("orders").expect("a test model is a model");
    let body = CatalogBody::of(&view, prose, Some(&model), None, None);
    serde_json::to_value(&body).expect("the catalog body serializes")["discovery_model"].clone()
}

#[test]
fn quoted_prose_serves_the_view_definition_properties_and_container_descriptions() {
    let model = discovery_json(sutura_config::CatalogProse::Quoted);
    assert_eq!(model["subtypes"], serde_json::json!(["View"]));
    assert_eq!(model["view"]["language"], "SQL");
    assert_eq!(model["view"]["definition"]["text"], "select 1");
    assert_eq!(model["custom_properties"]["team"], "orders");
    assert_eq!(model["containers"][0]["name"], "marts");
    assert_eq!(model["containers"][0]["description"], "The mart schema.");
}

#[test]
fn omitted_prose_keeps_the_kind_and_the_place_but_serves_no_text() {
    let model = discovery_json(sutura_config::CatalogProse::Omitted);
    assert_eq!(model["subtypes"], serde_json::json!(["View"]));
    assert_eq!(model["view"], serde_json::json!({"language":"SQL","materialized":false}));
    assert!(model.get("custom_properties").is_none(), "{model}");
    assert_eq!(model["containers"][0]["name"], "urn:li:container:marts", "{model}");
    assert!(model["containers"][0].get("description").is_none(), "{model}");
}

fn name(raw: &str) -> ModelName {
    ModelName::parse(raw).expect("a test model is a model")
}

fn restricted_to(raw: &str) -> Audience {
    Audience::Restricted(
        AudienceGrant::parse(BTreeSet::from([AudienceId::parse(raw).expect("a test audience id is one")]))
            .expect("one id grants"),
    )
}

/// A model that is not metadata-only, with the text a catalog reader would attach to it.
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

/// `models`, and `metrics_per_model` metrics over each, every metric described at `metric_bytes`.
fn pin(models: Vec<Model>, metrics_per_model: usize, metric_bytes: usize) -> PinnedDefinitions {
    pin_with_first_extra(models, metrics_per_model, metric_bytes, 0)
}

/// [`pin`], with the first model's first metric described `extra` bytes longer than the rest - the
/// one knob that moves how much of the metrics' share is left over, a byte at a time.
fn pin_with_first_extra(models: Vec<Model>, metrics_per_model: usize, metric_bytes: usize, extra: usize) -> PinnedDefinitions {
    let long = Description::parse("x".repeat(metric_bytes)).expect("the generated description is a description");
    let first = Description::parse("x".repeat(metric_bytes + extra)).expect("the generated description is a description");
    let first_model = models.first().map(|model| model.name().clone());
    let metrics = models
        .iter()
        .flat_map(|model| {
            let (long, first, first_model) = (&long, &first, &first_model);
            (0..metrics_per_model).map(move |index| {
                let long = if index == 0 && first_model.as_ref() == Some(model.name()) {
                    first
                } else {
                    long
                };
                Metric::new(
                    MetricName::parse(format!("{}_{index:03}", model.name().as_str())).expect("a test metric is a metric"),
                    model.name().clone(),
                    Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("amount_cents")))),
                    Vec::new(),
                    column("amount_cents"),
                    BTreeSet::from([Grain::Day]),
                    Vec::new(),
                    None,
                    long.clone(),
                    Audience::Open,
                )
                .expect("no dimensions to duplicate")
            })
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

fn body_for(view: &ScopedView<'_>, prose: sutura_config::CatalogProse, raw: &str) -> (serde_json::Value, usize) {
    let model = name(raw);
    let body = CatalogBody::of(view, prose, Some(&model), None, None);
    let bytes = serde_json::to_vec(&body).expect("the catalog body serializes").len();
    (serde_json::to_value(&body).expect("the catalog body serializes"), bytes)
}

fn padded_tags(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("tag-{index:05}-padding")).collect()
}

fn listed(json: &serde_json::Value) -> usize {
    json["metrics"].as_array().expect("metrics is a list").len()
}

#[test]
fn a_queryable_models_description_tags_and_terms_are_served_beside_its_metrics() {
    let bundle = pin(
        vec![annotated(
            "orders",
            vec![String::from("urn:li:tag:finance"), String::from("core")],
        )],
        1,
        10,
    );
    let (json, _) = body_for(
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
    assert_eq!(json["metrics"][0]["name"], "orders_000", "{json}");
    assert!(json.get("discovery_model").is_none(), "{json}");
    assert!(json.get("model_metadata_omitted").is_none(), "{json}");
}

#[test]
fn a_metadata_only_model_carries_its_text_in_the_discovery_body_and_no_model_metadata() {
    let bundle = metadata_bundle().expect("the discovery fixture builds");
    let (json, _) = body_for(
        &ScopedView::everything(&bundle),
        sutura_config::CatalogProse::Quoted,
        "orders",
    );
    assert_eq!(json["discovery_model"]["description"], "Discovered orders.", "{json}");
    assert!(json.get("model_metadata").is_none(), "{json}");
    assert!(json.get("model_metadata_omitted").is_none(), "{json}");
}

#[test]
fn omitted_prose_withholds_a_queryable_models_description_and_terms_but_not_its_tags() {
    let bundle = pin(vec![annotated("orders", vec![String::from("core")])], 1, 10);
    let (json, _) = body_for(
        &ScopedView::everything(&bundle),
        sutura_config::CatalogProse::Omitted,
        "orders",
    );
    assert_eq!(json["model_metadata"], serde_json::json!({"tags": ["core"]}));
    assert!(!json.to_string().contains("Concept text"), "{json}");
    assert!(!json.to_string().contains("glossary term"), "{json}");

    let untagged = pin(vec![annotated("orders", Vec::new())], 1, 10);
    let (json, _) = body_for(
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
    let bundle = pin(vec![finance, sales], 1, 10);
    let view = ScopedView::granted_by(
        &bundle,
        GrantedAudiences::of(BTreeSet::from([
            AudienceId::parse("finance").expect("a test audience id is one")
        ])),
    );

    let (seen, _) = body_for(&view, sutura_config::CatalogProse::Quoted, "ledger");
    assert_eq!(seen["model_metadata"]["description"], "Concept text for ledger.", "{seen}");

    let (withheld, _) = body_for(&view, sutura_config::CatalogProse::Quoted, "pipeline");
    assert!(withheld.get("model_metadata").is_none(), "{withheld}");
    assert!(withheld.get("model_metadata_omitted").is_none(), "{withheld}");
    assert!(!withheld.to_string().contains("Concept text for pipeline"), "{withheld}");
    assert!(!withheld.to_string().contains("pipeline glossary term"), "{withheld}");
}

#[test]
fn a_models_metadata_that_fits_nowhere_is_left_out_and_flagged_never_truncated() {
    let bundle = pin(vec![annotated("orders", padded_tags(8_000))], 1, 10);
    let (json, bytes) = body_for(
        &ScopedView::everything(&bundle),
        sutura_config::CatalogProse::Quoted,
        "orders",
    );
    assert_eq!(json["model_metadata_omitted"], true, "{json}");
    assert!(json.get("model_metadata").is_none(), "{json}");
    assert_eq!(listed(&json), 1, "the metrics still fit: {json}");
    assert!(bytes <= MAX_CATALOG_LISTING_BYTES, "response used {bytes} bytes");
}

/// The same metrics as `view` lists, in a view that sees them but not the model's own text - the
/// baseline for what the text costs them. A model with no audience of its own is invisible to a granted
/// caller while its open metrics are not.
fn metrics_without_the_models_text(bundle: &PinnedDefinitions, raw: &str) -> serde_json::Value {
    body_for(
        &ScopedView::granted_by(bundle, GrantedAudiences::none()),
        sutura_config::CatalogProse::Quoted,
        raw,
    )
    .0
}

/// The metrics fill the pool, and metadata that would have fit had they been few must not take their
/// place: the same metrics list as many entries with the model's text beside them as without it.
#[test]
fn metadata_never_displaces_metrics_that_need_the_room() {
    let bundle = pin(vec![annotated("orders", padded_tags(1_000))], 60, 3_000);
    let (with_text, with_bytes) = body_for(
        &ScopedView::everything(&bundle),
        sutura_config::CatalogProse::Quoted,
        "orders",
    );
    let plain = metrics_without_the_models_text(&bundle, "orders");
    assert!(
        listed(&plain) < 60,
        "make the fixture bigger - the metrics never needed the room"
    );
    assert!(
        listed(&with_text) + 1 >= listed(&plain),
        "{} metrics with the text against {} without it",
        listed(&with_text),
        listed(&plain)
    );
    assert_eq!(with_text["model_metadata_omitted"], true, "{with_text}");
    assert!(with_bytes <= MAX_CATALOG_LISTING_BYTES, "response used {with_bytes} bytes");
}

/// What the metrics leave goes to the metadata: with few metrics it fits where it would not beside
/// many, whole.
#[test]
fn metadata_takes_what_the_metrics_leave() {
    let bundle = pin(vec![annotated("orders", padded_tags(3_000))], 3, 200);
    let (json, bytes) = body_for(
        &ScopedView::everything(&bundle),
        sutura_config::CatalogProse::Quoted,
        "orders",
    );
    assert_eq!(json["model_metadata"]["tags"].as_array().map(Vec::len), Some(3_000), "{json}");
    assert!(json.get("model_metadata_omitted").is_none(), "{json}");
    assert_eq!(listed(&json), 3, "{json}");
    assert!(bytes <= MAX_CATALOG_LISTING_BYTES, "response used {bytes} bytes");
}

/// Metadata sized to fit beside the fixed parts alone - but not beside the metrics and the
/// omission reserve they bring - must not push the body past the bound or crowd the metrics out.
#[test]
fn metadata_that_fits_only_without_the_metrics_is_left_out_not_spent_over_the_bound() {
    let bundle = pin(vec![annotated("orders", padded_tags(6_000))], 201, 100);
    let (json, bytes) = body_for(
        &ScopedView::everything(&bundle),
        sutura_config::CatalogProse::Quoted,
        "orders",
    );
    assert_eq!(listed(&json), 201, "every metric is kept: {json}");
    assert!(json.get("omitted_metrics").is_none(), "{json}");
    assert_eq!(json["model_metadata_omitted"], true, "{json}");
    assert!(bytes <= MAX_CATALOG_LISTING_BYTES, "response used {bytes} bytes");
}

/// The flag that names a left-out metadata is held back from the metrics' share whenever a model has
/// metadata to carry. Many small metrics, and the first one grown a step at a time, walk what the
/// metrics leave over through every residue: some step loses a metric to the flag, none loses more
/// than one, and the body stays inside the bound.
#[test]
fn the_omitted_flag_costs_bytes_from_the_metrics_share() {
    let mut displaced = 0_usize;
    for extra in (0..400).step_by(16) {
        let bundle = pin_with_first_extra(vec![annotated("orders", padded_tags(8_000))], 1_500, 100, extra);
        let (flagged, bytes) = body_for(
            &ScopedView::everything(&bundle),
            sutura_config::CatalogProse::Quoted,
            "orders",
        );
        let bare = metrics_without_the_models_text(&bundle, "orders");
        assert!(
            listed(&bare) < 1_500,
            "make the fixture bigger - the metrics never needed the room"
        );
        assert_eq!(flagged["model_metadata_omitted"], true, "{extra}");
        assert!(bytes <= MAX_CATALOG_LISTING_BYTES, "{extra}: response used {bytes} bytes");
        let lost = listed(&bare) - listed(&flagged);
        assert!(lost <= 1, "{extra}: the flag displaced {lost} metrics");
        displaced += lost;
    }
    assert!(displaced > 0, "no step showed the flag costing a metric its place");
}
