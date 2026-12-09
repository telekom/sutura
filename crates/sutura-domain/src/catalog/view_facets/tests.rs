use super::{
    ContainerRef, InvalidViewDefinitionCap, MAX_CUSTOM_PROPERTIES, MAX_FACET_TEXT_BYTES, ViewDefinition, ViewDefinitionCap,
    ViewFacet, ViewFacets,
};

fn cap(bytes: usize) -> ViewDefinitionCap {
    ViewDefinitionCap::parse(bytes).expect("cap parses")
}

#[test]
fn a_cap_of_zero_or_past_the_ceiling_is_refused() {
    assert_eq!(ViewDefinitionCap::parse(0), Err(InvalidViewDefinitionCap::Zero));
    assert!(matches!(
        ViewDefinitionCap::parse(usize::MAX),
        Err(InvalidViewDefinitionCap::AboveCeiling { .. })
    ));
}

#[test]
fn a_definition_within_the_cap_is_kept_whole() {
    let definition = ViewDefinition::bounded("select 1", cap(8));
    assert_eq!(definition.text(), "select 1");
    assert_eq!(definition.omitted_bytes(), 0);
}

#[test]
fn a_definition_over_the_cap_is_cut_at_a_character_boundary_and_marked() {
    let definition = ViewDefinition::bounded("select '\u{e9}' from t", cap(9));
    assert_eq!(definition.text(), "select '... [truncated: 10 bytes omitted]");
    assert_eq!(definition.omitted_bytes(), 10);
}

#[test]
fn custom_properties_over_the_count_are_counted_not_dropped_silently() {
    let facets = ViewFacets::default().with_custom_properties(
        (0..=MAX_CUSTOM_PROPERTIES)
            .map(|index| (format!("key{index:03}"), String::from("v")))
            .chain([(String::from("k").repeat(300), String::from("v"))]),
    );
    assert_eq!(facets.custom_properties().len(), MAX_CUSTOM_PROPERTIES);
    assert_eq!(facets.custom_properties_omitted(), 2);
}

#[test]
fn a_long_custom_property_value_and_container_description_carry_the_marker() {
    let long = "x".repeat(MAX_FACET_TEXT_BYTES + 5);
    let facets = ViewFacets::default()
        .with_custom_properties([(String::from("note"), long.clone())])
        .with_containers(vec![ContainerRef::new(String::from("urn:li:container:a"), None, Some(&long))]);
    assert!(facets.custom_properties()["note"].ends_with("[truncated: 5 bytes omitted]"));
    let described = facets.containers()[0].description().expect("description kept");
    assert!(described.ends_with("[truncated: 5 bytes omitted]"));
}

#[test]
fn an_unresolved_container_is_named_by_its_urn() {
    let container = ContainerRef::new(String::from("urn:li:container:a"), None, None);
    assert_eq!(container.name(), "urn:li:container:a");
}

#[test]
fn without_prose_keeps_the_kind_and_the_place_but_not_the_text() {
    let facets = ViewFacets::default()
        .with_subtypes([String::from("View")])
        .with_view(ViewFacet::new(
            Some(String::from("SQL")),
            true,
            Some(ViewDefinition::bounded("select 1", cap(8))),
        ))
        .with_custom_properties([(String::from("owner_team"), String::from("x"))])
        .with_containers(vec![ContainerRef::new(
            String::from("urn:li:container:a"),
            Some(String::from("sales")),
            Some("the sales schema"),
        )]);
    let shown = facets.without_prose();
    assert_eq!(shown.subtypes(), ["View"]);
    let view = shown.view().expect("view kept");
    assert_eq!(
        (view.language(), view.materialized(), view.definition()),
        (Some("SQL"), true, None)
    );
    assert!(shown.custom_properties().is_empty());
    assert_eq!(shown.containers()[0].name(), "urn:li:container:a");
    assert_eq!(shown.containers()[0].description(), None);
}

#[test]
fn a_container_name_over_the_cap_is_cut_and_marked() {
    let long = "c".repeat(MAX_FACET_TEXT_BYTES * 2);
    let container = ContainerRef::new(String::from("urn:li:container:a"), Some(long.clone()), None);
    assert!(container.name().len() < long.len(), "{}", container.name());
    assert!(container.name().contains("[truncated:"), "{}", container.name());
}
