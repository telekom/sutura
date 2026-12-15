/// An `entropy` entry beside another kind opens through the mixed path: the old composition refusal
/// is gone, and the entry reaches its own credential loading.
#[test]
fn an_entropy_catalog_opens_beside_another_catalog_kind() {
    let overlay = "security:\n  identity: single-user\n  single_user_because: a composition-root test\n\
         sources:\n  analytics:\n    kind: duckdb\n    database_file: /srv/sutura/warehouse.duckdb\n    \
         posture: shared-service-user\n\
         catalogs:\n  - name: notes\n    kind: markdown\n    dir: catalog\n    data_dir: data\n    version: notes-1\n  \
         - name: marketplace\n    kind: entropy\n    version: market-1\n    \
         endpoint: https://marketplace.example.com\n    metric_property: sutura_metrics\n    \
         api_key_file: /run/secrets/entropy-api-key\n    bindings:\n      - match:\n          type: duckdb\n          \
         database: warehouse\n        source: analytics\n";
    let settings = sutura_config::Settings::load(
        &sutura_config::Sources::defaults(sutura_config::Environment::Development).with_overlay(overlay),
    )
    .expect("the settings tree is well-formed; the refusal is the composition root's");
    let err = crate::catalog::open_catalog(settings.catalogs(), None).expect_err("the fixture credential is absent");
    assert!(!err.contains("cannot be combined"), "{err}");
    #[cfg(feature = "entropy")]
    assert!(err.contains("catalogs.marketplace.api_key_file"), "{err}");
    #[cfg(not(feature = "entropy"))]
    assert!(
        err.contains("catalog.kind: entropy requires a binary built with the entropy feature"),
        "{err}"
    );
}
