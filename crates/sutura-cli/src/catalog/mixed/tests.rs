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

/// An `entropy` entry and a markdown entry load together, and the model both declare goes to the
/// higher `precedence` in either direction; the model only markdown declares survives beside it.
#[cfg(feature = "entropy")]
#[test]
fn an_entropy_catalog_composes_with_a_markdown_catalog() {
    use sutura_http_client::test_support::{FakeServer, Scripted};

    let root = std::env::temp_dir().join(format!("sutura-cli-entropy-mixed-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    std::fs::create_dir_all(&root).expect("a scratch directory is creatable");
    std::fs::write(
        root.join("declaration.md"),
        "---\nkind: declaration\ndefinitions: [structure, descriptions]\nknowledge: []\n---\n",
    )
    .expect("a declaration is writable");
    for name in ["orders", "notes"] {
        std::fs::write(
            root.join(format!("{name}.md")),
            format!(
                "---\nkind: model\nname: {name}\nsource: local\ntable: {name}_tbl\ncolumns: [amount_cents]\n---\nThe markdown description.\n"
            ),
        )
        .expect("a model is writable");
    }
    let key = root.join("api-key");
    std::fs::write(&key, "fixture-key\n").expect("a key file is writable");
    for (precedence, entropy_wins) in [("", true), ("\n    precedence: 50", false)] {
        let contract = serde_json::json!({
            "id": "contract-1",
            "kind": "DataContract",
            "apiVersion": "v3.1.0",
            "servers": [{"type": "duckdb", "database": "warehouse"}],
            "schema": [{
                "name": "orders",
                "description": "The entropy description.",
                "properties": [{"name": "amount_cents", "physicalType": "integer"}]
            }]
        });
        let server = FakeServer::start(vec![
            Scripted::ok(&serde_json::json!([{"id": "product-1"}])),
            Scripted::ok(&serde_json::json!({
                "id": "product-1",
                "kind": "DataProduct",
                "apiVersion": "v1.0.0",
                "outputPorts": [{"name": "orders", "contractId": "contract-1"}]
            })),
            Scripted::ok(&contract),
            Scripted::ok(&serde_json::json!([contract])),
        ]);
        let overlay = format!(
            "security:\n  identity: single-user\n  single_user_because: a composition-root test\n\
             sources:\n  analytics:\n    kind: duckdb\n    database_file: /srv/sutura/warehouse.duckdb\n    \
             posture: shared-service-user\n\
             catalogs:\n  - name: notes\n    kind: markdown\n    dir: \"{dir}\"\n    data_dir: \"{dir}\"\n    version: shared-1{precedence}\n  \
             - name: marketplace\n    kind: entropy\n    version: shared-1\n    endpoint: {endpoint}\n    \
             metric_property: sutura_metrics\n    audience: open\n    api_key_file: {key}\n    bindings:\n      - match:\n          \
             type: duckdb\n          database: warehouse\n        source: analytics\n",
            dir = root.display(),
            endpoint = server.endpoint(),
            key = key.display(),
        );
        let settings = sutura_config::Settings::load(
            &sutura_config::Sources::defaults(sutura_config::Environment::Development).with_overlay(overlay),
        )
        .expect("the settings tree is well-formed");
        let opened =
            crate::catalog::open_catalog(settings.catalogs(), None).expect("a mixed deployment of entropy + markdown opens");
        let pinned = crate::catalog::load(&opened).expect("both catalogs load and compose");
        let model = |name: &str| {
            pinned
                .definitions()
                .models()
                .get(&sutura_domain::model::ModelName::parse(name).expect("a valid model name"))
                .unwrap_or_else(|| panic!("{name} is in the composed bundle"))
        };
        assert_eq!(model("orders").description().contains("entropy description"), entropy_wins);
        assert!(model("notes").description().contains("markdown description"));
        drop(server.finish());
    }
    drop(std::fs::remove_dir_all(&root));
}

/// The boot reads each declared catalog ONCE: the fake answers one load's worth of requests and
/// `finish` demands every scripted answer was dialled, so a second read would find no server
/// listening and refuse. The bundle it returns is the one a service would then serve.
#[cfg(feature = "entropy")]
#[test]
fn the_boot_reads_each_declared_catalog_once() {
    use sutura_http_client::test_support::{FakeServer, Scripted};

    let root = std::env::temp_dir().join(format!("sutura-cli-load-once-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    std::fs::create_dir_all(&root).expect("a scratch directory is creatable");
    std::fs::write(
        root.join("declaration.md"),
        "---\nkind: declaration\ndefinitions: [structure, descriptions]\nknowledge: []\n---\n",
    )
    .expect("a declaration is writable");
    std::fs::write(
        root.join("notes.md"),
        "---\nkind: model\nname: notes\nsource: local\ntable: notes_tbl\ncolumns: [amount_cents]\n---\nThe markdown description.\n",
    )
    .expect("a model is writable");
    let key = root.join("api-key");
    std::fs::write(&key, "fixture-key\n").expect("a key file is writable");
    let contract = serde_json::json!({
        "id": "contract-1",
        "kind": "DataContract",
        "apiVersion": "v3.1.0",
        "schema": [{
            "name": "orders",
            "description": "The entropy description.",
            "properties": [{"name": "amount_cents", "physicalType": "integer"}]
        }]
    });
    let server = FakeServer::start(vec![
        Scripted::ok(&serde_json::json!([{"id": "product-1"}])),
        Scripted::ok(&serde_json::json!({
            "id": "product-1",
            "kind": "DataProduct",
            "apiVersion": "v1.0.0",
            "outputPorts": [{"name": "orders", "contractId": "contract-1"}]
        })),
        Scripted::ok(&contract),
        Scripted::ok(&serde_json::json!([contract])),
    ]);
    let overlay = format!(
        "security:\n  identity: single-user\n  single_user_because: a composition-root test\n\
         sources:\n  analytics:\n    kind: duckdb\n    database_file: /srv/sutura/warehouse.duckdb\n    \
         posture: shared-service-user\n\
         catalogs:\n  - name: notes\n    kind: markdown\n    dir: \"{dir}\"\n    data_dir: \"{dir}\"\n    version: shared-1\n  \
         - name: marketplace\n    kind: entropy\n    version: shared-1\n    endpoint: {endpoint}\n    \
         metric_property: sutura_metrics\n    audience: open\n    api_key_file: {key}\n    bindings:\n      - match:\n          \
         type: duckdb\n          database: warehouse\n        source: analytics\n",
        dir = root.display(),
        endpoint = server.endpoint(),
        key = key.display(),
    );
    let settings = sutura_config::Settings::load(
        &sutura_config::Sources::defaults(sutura_config::Environment::Development).with_overlay(overlay),
    )
    .expect("the settings tree is well-formed");
    let opened = crate::catalog::open_catalog(settings.catalogs(), None).expect("a mixed deployment of entropy + markdown opens");
    let loaded = crate::catalog::load_for_serving(&opened).expect("both catalogs load and compose once");
    assert_eq!(loaded.bundle.definitions().models().len(), 2);
    assert_eq!(
        server.finish().len(),
        4,
        "the entropy catalog is read once: one request per scripted answer"
    );
    drop(std::fs::remove_dir_all(&root));
}
