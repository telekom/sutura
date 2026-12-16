//! The worker-slot demand a node that declares others exports; the test is built on `load_for_serving`.

use super::{declaring, runtime, written};

/// The demand the worker pool is sized from, exported by a served node that declares others before
/// any question has gone across.
#[test]
fn a_node_declaring_others_exports_the_worker_slots_it_wants() {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/single-player");
    let overlay = format!(
        "security:\n  identity: \"single-user\"\n  single_user_because: \"the test deployment reads its own fixture \
         files\"\ncatalogs:\n  - name: \"model\"\n    kind: \"markdown\"\n    dir: \"{catalog}\"\n    data_dir: \
         \"{data}\"\n    version: \"test\"\nsources:\n  local:\n    kind: \"files\"\n    data_dir: \"{data}\"\n    \
         posture: \"shared-service-user\"\n",
        catalog = example.join("catalog").display(),
        data = example.join("data").display(),
    );
    let settings = sutura_config::Settings::load(
        &sutura_config::Sources::defaults(sutura_config::Environment::Development).with_overlay(overlay),
    )
    .expect("the overlay loads");
    let catalogs = crate::catalog::open_catalog(settings.catalogs(), None).expect("the example catalog opens");
    let loaded = crate::catalog::load_for_serving(&catalogs).expect("the example catalog loads");
    let opened = super::super::super::open_engine(
        &loaded.bundle,
        settings.sources(),
        settings.runtime(),
        settings.server().request_timeout(),
        None,
    );
    let Ok(super::super::super::OpenedSources::Files(files)) = opened else {
        panic!("the example opens the file engine");
    };
    let (certificate, key) = written("wanted");
    let path = |path: &std::path::Path| path.display().to_string();
    let tls = declaring(&path(&certificate), &path(&key), &path(&certificate));
    let built = super::super::super::nodes::combiner(Some(&tls), runtime(), None);
    let _ignored = (std::fs::remove_file(&certificate), std::fs::remove_file(&key));
    let (combiner, _) = built.expect("a signed node with its authority plans across the declared nodes");
    let service = super::super::super::compose::shared_identity_service(loaded, files.engines, combiner, None, &settings)
        .expect("the example serves");
    let admission = sutura_runtime::Admission::from_settings(settings.runtime());
    let state = sutura_http::ServiceState::new(service, std::sync::Arc::new(settings), admission);
    let rendered = state.registry().render();
    let metric = "\nsutura_worker_slots_wanted 0\n";
    assert!(
        rendered.contains(metric),
        "a node declaring others must export the worker-slot demand gauge: {rendered}"
    );
}
