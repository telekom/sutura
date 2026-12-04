//! A `Mixed` deployment - one `datahub` catalog that keeps zero models next to a healthy
//! `markdown` catalog - served for real, proving `GET /catalog/status` names the degraded
//! catalog by itself rather than only letting it vanish from `GET /catalog` -
//! `github.com/telekom/sutura#2147` item 6.
//!
//! # Why the `datahub` catalog here loads zero models
//!
//! One dataset entity on a platform this deployment's `catalogs[].platforms` never maps
//! (`"unmapped-platform"`, not the fixed `"bigquery"` alias every other served `datahub` case in
//! this suite relies on) - `convert_model` drops it as `SkipReason::UnmappedPlatform` in
//! non-strict mode (`crates/sutura-catalog-datahub/src/convert.rs`) rather than refusing the load.
//! No relationship or metric page is served (both answer an empty `entities: []`), so nothing else
//! is dropped and nothing is kept: `total: 1`, `models: 0` - `PerCatalogStatus::degraded` is
//! `total() > 0 && models() == 0`, so this catalog alone is the degraded one.
//!
//! # RED/GREEN
//!
//! Reverting `crates/sutura-http/src/wire/catalog.rs`'s `CatalogStatusBody::with_per_catalog` (or
//! `crates/sutura-cli/src/catalog.rs`'s `tracing::warn!`/`set_per_catalog_status` wiring) back to a
//! single aggregate status makes the `per_catalog` assertions below fail to find the `datahub`
//! catalog's own entry at all - RED. GREEN is this file as written: both catalogs named, one
//! degraded, one not.

#[cfg(test)]
mod tests {
    use sutura_catalog_datahub::test_support::{DEPLOYMENT_PROPERTY, FakeServer, Scripted};

    use crate::harness::{LOOPBACK, SINGLE_USER, TOKEN, VERSION, example_root, start_configured, v1};

    /// The datahub catalog's own name - deliberately distinct from the markdown catalog's `"model"`
    /// (`served/harness.rs::settings_over`'s own constant), so a reader of `per_catalog` can tell
    /// the two entries apart by name alone.
    const DEGRADED_CATALOG: &str = "broken_datahub";

    /// A dataset entity on a platform this deployment never maps, so `convert_model` drops it as
    /// `UnmappedPlatform` rather than loading it - the only skip this corpus produces.
    fn unmapped_dataset_page() -> serde_json::Value {
        serde_json::json!({
            "entities": [
                {
                    "urn": "urn:li:dataset:(urn:li:dataPlatform:unmapped-platform,orphan,PROD)",
                    "schemaMetadata": { "value": { "fields": [{"fieldPath": "id"}] } },
                    "datasetProperties": { "value": { "description": "Never mapped to a source." } },
                },
            ]
        })
    }

    /// No relationships, no metrics: `read()` still makes three page requests, each answered
    /// `200` with an empty entity list.
    fn zero_model_answers() -> Vec<Scripted> {
        let empty = serde_json::json!({ "entities": [] });
        vec![
            Scripted::ok(&unmapped_dataset_page()),
            Scripted::ok(&empty),
            Scripted::ok(&empty),
        ]
    }

    /// The `catalogs:`/`sources:` block: a `datahub` entry that keeps zero models (no `sources:`
    /// entry of its own - nothing it loads ever resolves to a source) beside the markdown example
    /// catalog and its one `files` source, exactly as `served/harness.rs::settings_over` writes it
    /// for every other case in this suite.
    fn settings(server: &FakeServer) -> String {
        let example = example_root();
        let data = example.join("data");
        format!(
            "server:\n\
             {LOOPBACK}\
             security:\n\
             {SINGLE_USER}  access_token: \"{TOKEN}\"\n\
             telemetry:\n  \
               format: \"bunyan\"\n\
             catalogs:\n  \
               - name: \"{DEGRADED_CATALOG}\"\n    \
                 kind: \"datahub\"\n    \
                 dir: \"/unused-for-datahub\"\n    \
                 data_dir: \"/unused-for-datahub\"\n    \
                 version: \"{VERSION}\"\n    \
                 endpoint: \"{endpoint}\"\n    \
                 token_file: \"{token_file}\"\n    \
                 metric_property: \"{DEPLOYMENT_PROPERTY}\"\n  \
               - name: \"model\"\n    \
                 kind: \"markdown\"\n    \
                 dir: \"{catalog}\"\n    \
                 data_dir: \"{data}\"\n    \
                 version: \"{VERSION}\"\n\
             sources:\n  \
               local:\n    \
                 kind: \"files\"\n    \
                 data_dir: \"{data}\"\n    \
                 posture: \"shared-service-user\"\n",
            endpoint = server.endpoint(),
            token_file = token_file_path().display(),
            catalog = example.join("catalog").display(),
            data = data.display(),
        )
    }

    /// A readable token file - no secret rotates through this test, so a fixed scratch path inside
    /// this crate's own `CARGO_TARGET_TMPDIR` is written once rather than threaded through a
    /// per-case data directory this test has no other use for. Never a machine-shared system temp
    /// directory - a worktree key-less path there is one path for every worktree and every machine
    /// a second session might run this suite from.
    fn token_file_path() -> std::path::PathBuf {
        let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("sutura-mixed-datahub-degraded-token");
        std::fs::write(&path, "pat-under-test\n").expect("the token file is writable");
        path
    }

    /// The deployment boots (the degraded catalog's zero-model load is not a refusal), and
    /// `/catalog/status` names BOTH catalogs: the `datahub` one degraded with zero models and one
    /// skip, the `markdown` one healthy with its models kept and not degraded.
    #[test]
    fn a_mixed_deployment_with_one_empty_datahub_catalog_starts_and_reports_it_degraded() {
        // The composition root loads a `Mixed` catalog's entries TWICE at boot, from two different
        // call sites rather than one re-loading the other: `crate::catalog::load`, called before the
        // engine is opened (`crates/sutura-cli/src/serve.rs`), dispatches a `Mixed` deployment to
        // `mixed::load_mixed`; `crate::catalog::start_composed`'s own `Mixed` arm (`catalog.rs`) calls
        // `mixed::load_mixed` again itself, through `LocalService::start_pinned` rather than
        // `LocalService::start_composed` - `Mixed` never goes through that generic re-load path at
        // all, unlike every single-kind catalog. Each `load_mixed` call reads the datahub catalog's
        // three pages once, so the fake must answer SIX connections: `zero_model_answers()` twice.
        let mut answers = zero_model_answers();
        answers.extend(zero_model_answers());
        let server = FakeServer::start(answers);
        let deployment = start_configured("mixed-datahub-degraded", &settings(&server));

        let reply = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG_STATUS), Some(TOKEN));
        assert_eq!(reply.status, 200, "{}", reply.body);
        let body = reply.json();
        // The top-level `models` count is the composed bundle's, not the degraded catalog's zeroed
        // one clobbering it - `github.com/telekom/sutura#2147` item 1: the healthy markdown catalog's
        // models must still show up here even though the datahub catalog alone kept none.
        assert!(
            body["models"].as_u64().unwrap_or(0) > 0,
            "the composed bundle must still report the healthy catalog's models at the top level: {body}"
        );
        let per_catalog = body["per_catalog"]
            .as_array()
            .expect("a mixed deployment reports per-catalog status");
        assert_eq!(per_catalog.len(), 2, "both catalogs must report their own status: {body}");

        let degraded = per_catalog
            .iter()
            .find(|entry| entry["name"] == DEGRADED_CATALOG)
            .unwrap_or_else(|| panic!("no per-catalog entry named {DEGRADED_CATALOG}: {body}"));
        assert_eq!(degraded["models"], 0, "{body}");
        assert_eq!(degraded["total"], 1, "{body}");
        assert_eq!(degraded["degraded"], true, "{body}");

        let healthy = per_catalog
            .iter()
            .find(|entry| entry["name"] == "model")
            .unwrap_or_else(|| panic!("no per-catalog entry named model: {body}"));
        assert_eq!(healthy["degraded"], false, "{body}");
        assert!(
            healthy["models"].as_u64().unwrap_or(0) > 0,
            "the healthy markdown catalog must keep at least one model: {body}"
        );

        // Every connection the fake served answered the datahub catalog's own pages - no secret and
        // no bearer here (the catalog declares no auth beyond `token_file`'s absence), so what is
        // worth proving is that the composition root actually read all six scripted connections
        // rather than this assertion hiding a request count that silently changed.
        let authorizations = server.finish();
        assert_eq!(
            authorizations.len(),
            6,
            "both `load_mixed` call sites must each read the datahub catalog's three pages: {authorizations:?}"
        );
    }
}
