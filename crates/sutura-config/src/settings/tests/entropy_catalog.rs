use super::{Environment, Settings, Sources};

#[test]
fn an_entropy_catalog_can_load_without_source_bindings_for_metadata_discovery() {
    let sources = Sources::defaults(Environment::Development).with_overlay(
        "catalogs:\n  - name: marketplace\n    kind: entropy\n    version: test-1\n    endpoint: https://marketplace.example\n    api_key_file: /nowhere/key\n    metric_property: sutura_metrics\n",
    );
    let settings = Settings::load(&sources).expect("an unbound marketplace is usable for discovery");
    let catalog = settings.catalogs().each().next().expect("catalog is declared");
    assert_eq!(catalog.entropy().expect("Entropy settings").bindings(), []);
}
