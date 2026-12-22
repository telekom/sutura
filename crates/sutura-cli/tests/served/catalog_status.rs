//! `GET /catalog/status` and `GET /catalog/status/detail`, served for real against a `DataHub`
//! catalog that genuinely drops an element - `github.com/telekom/sutura#2138` part d's two-capability
//! split, proven end to end rather than only through the wire-type/route unit tests already covering
//! `CatalogStatusBody`/`CatalogStatusDetailBody` in isolation.
//!
//! # Why `DataHub`, and why an EXTRA dataset rather than moving `customers`
//!
//! `sutura-catalog-local`'s markdown kind has no concept of a drop (`load_status`'s default is
//! empty), so a status surface with anything in it needs an adapter that overrides the method -
//! today only `sutura-catalog-datahub` does. Reusing `served/datahub.rs`'s own `pages_on` would move
//! EVERY model to an undeclared platform, including `orders`, which the certified `revenue` metric's
//! boot-time anchor re-execution depends on - that would refuse to boot rather than boot with
//! something to report.
//!
//! Moving only `customers` was tried and does not work either: `orders_to_customer` still names it
//! as its `to` model, and `DataHubCatalog::assemble`'s dangling-reference cascade only forgives a
//! relationship naming a model that WAS a real candidate and lost it (a collision or a model-level
//! skip) - `convert::mapped_model_name` returns `None` for a platform with no declared source at
//! all, so that model is never a candidate in the first place and the relationship's `to` falls
//! through to `Definitions::assemble_bounded`'s hard `RelationshipToUnknownModel` refusal instead of
//! a graceful per-element skip (measured against this exact fixture: the served child exits during
//! boot with "the `DataHub` content does not hold together: ... relationship `orders_to_customer`
//! joins to model `snowflake__customers`, which is not declared"). An unmapped platform on a model nothing
//! else references is the only shape that degrades at the finest grain rather than refusing to boot,
//! so this file adds a fourth, standalone dataset entity - `products` on [`MOVED_PLATFORM`] - that no
//! relationship or metric names. `orders`, `customers`, `orders_to_customer` and the certified
//! `revenue` metric are all untouched: boot still re-executes and proves the anchor, and the one
//! drop is `products`'s own `UnmappedPlatform` skip.
//!
//! # Why `security.inbound`, not the flat `access_token` every other `datahub.rs` case uses
//!
//! The split under test is a SCOPE split (`sutura:catalog.status` vs `sutura:catalog.status.detail`),
//! which a single shared deployment token cannot exercise - two different callers need two different
//! grants. `settings` below is `served/datahub.rs::settings`'s own catalog/source block with
//! `served/harness.rs::settings_declaring_inbound`'s inbound security block in place of the flat
//! token, mirroring `served/no_echo.rs`'s
//! `a_caller_token_reaches_no_reply_and_no_log_line_of_a_started_binary` for how a `direct`-mode
//! deployment is composed and minted against.
//!
//! # RED/GREEN
//!
//! The mutation this file is meant to catch: collapsing the two scopes (serving `offenders` under
//! `sutura:catalog.status` alone, or dispatching the detail route without checking its own scope) -
//! RED would show a base-scoped caller reading offenders, or a base-scoped caller NOT getting `403`
//! on the detail route. GREEN is this file as written.

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use serde_json::json;
    use sutura_app::Capability;
    use sutura_catalog_datahub::test_support::{
        DEPLOYMENT_PROPERTY, FakeServer, Scripted, dataset_page, metric_page, relationship_page,
    };
    use sutura_dev::issuer::{MockIssuer, PublishedKeySet, Token};

    use crate::harness::{
        LOOPBACK, SINGLE_USER, TOKEN, VERSION, an_issuer, config_path, derived_beside, example_root, start_configured, v1,
    };

    const CATALOG: &str = "metrics";

    /// Identical to `served/datahub.rs`'s own constants: the certified `revenue` anchor's boot-time
    /// re-execution is what proves this deployment actually booted on the untouched `orders` model,
    /// so the rows cannot drift from the values that anchor was engineered against.
    const ORDERS_CSV: &str = "order_id,customer_id,amount_cents,order_date,status\n\
         O1,C1,200000,2026-06-01,active\n\
         O2,C2,150000,2026-06-01,active\n\
         O3,C1,62345,2026-06-01,active\n\
         O4,C2,999999,2026-06-01,cancelled\n\
         O5,C1,111111,2026-05-01,active\n";
    const CUSTOMERS_CSV: &str = "customer_id,segment\n\
         C1,retail\n\
         C2,wholesale\n";

    /// The platform the extra, standalone dataset below is declared on - undeclared by every
    /// deployment this file composes, so the loader cannot resolve a source for it and drops the
    /// dataset as `UnmappedPlatform`.
    const MOVED_PLATFORM: &str = "snowflake";

    /// The table name of the extra dataset nothing else references.
    const EXTRA_TABLE: &str = "products";

    /// See `served/datahub.rs::DataDir` - duplicated rather than imported because that struct is
    /// private to that file's own `mod tests`.
    struct DataDir(PathBuf);

    impl DataDir {
        fn prepared(case: &str) -> Self {
            let path = derived_beside(&config_path(case));
            drop(std::fs::remove_dir_all(&path));
            std::fs::create_dir_all(&path).expect("the data directory is creatable");
            std::fs::write(path.join("orders.csv"), ORDERS_CSV).expect("orders.csv is writable");
            std::fs::write(path.join("customers.csv"), CUSTOMERS_CSV).expect("customers.csv is writable");
            std::fs::write(path.join("token"), "pat-under-test\n").expect("the token file is writable");
            Self(path)
        }

        fn token_file(&self) -> PathBuf {
            self.0.join("token")
        }
    }

    impl Drop for DataDir {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    /// The URN the extra, standalone dataset carries - what the detail route's one offender is
    /// expected to name.
    fn extra_dataset_urn() -> String {
        format!("urn:li:dataset:(urn:li:dataPlatform:{MOVED_PLATFORM},{EXTRA_TABLE},PROD)")
    }

    /// The three happy-path pages, unmodified, plus a fourth dataset entity on [`MOVED_PLATFORM`]
    /// that no relationship or metric names - `orders`, `customers`, `orders_to_customer` and the
    /// certified `revenue` metric are all untouched, so boot's anchor re-execution still passes and
    /// the one drop is the extra dataset's own `UnmappedPlatform` skip.
    fn pages_with_an_extra_unmapped_dataset() -> Vec<Scripted> {
        let mut dataset = dataset_page();
        dataset["entities"]
            .as_array_mut()
            .expect("dataset_page's entities is an array")
            .push(json!({
                "urn": extra_dataset_urn(),
                "schemaMetadata": { "value": { "fields": [{"fieldPath": "product_id"}] } },
                "datasetProperties": { "value": { "description": "An unrelated table on an undeclared platform." } },
            }));
        vec![
            Scripted::ok(&dataset),
            Scripted::ok(&relationship_page()),
            Scripted::ok(&metric_page()),
        ]
    }

    #[cfg(feature = "agent")]
    fn pages_with_two_invalid_columns() -> Vec<Scripted> {
        let mut dataset = dataset_page();
        let entities = dataset["entities"]
            .as_array_mut()
            .expect("dataset_page's entities is an array");
        for field in ["bad`column1", "bad`column2"] {
            entities[0]["schemaMetadata"]["value"]["fields"]
                .as_array_mut()
                .expect("dataset fields are an array")
                .push(json!({"fieldPath": field}));
        }
        vec![
            Scripted::ok(&dataset),
            Scripted::ok(&relationship_page()),
            Scripted::ok(&metric_page()),
        ]
    }

    #[cfg(feature = "agent")]
    #[test]
    fn mcp_catalog_status_reports_datahub_skip_counts_and_kept_models() {
        let case = "catalog-status-mcp-datahub";
        let data = DataDir::prepared(case);
        let issuer = an_issuer();
        let published = PublishedKeySet::of(&issuer, case).expect("the key set publishes");
        let answers = pages_with_two_invalid_columns();
        let server = FakeServer::start(answers);
        let yaml = settings(&server, &data, &issuer, published.path()).replace(LOOPBACK, crate::harness::AGENT_LOOPBACK);
        let deployment = start_configured(case, &yaml);
        let token = issuer
            .mint(&Token::for_subject("status-reader@example.com").granting(Capability::DescribeCatalogStatus.scope()))
            .expect("the issuer mints a status token");
        let _initialized = deployment.mcp(
            Some(&token),
            &json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"served-test","version":"0"}}}).to_string(),
        );
        let reply = deployment.mcp(
            Some(&token),
            &json!({"jsonrpc":"2.0", "id":2, "method":"tools/call", "params":{"name":"describe_catalog_status","arguments":{}}})
                .to_string(),
        );
        assert_eq!(reply.status, 200, "{}", reply.body);
        let body = reply.json();
        assert_eq!(body["result"]["isError"], false, "{}", reply.body);
        let structured = &body["result"]["structuredContent"];
        assert_eq!(structured["total"], 2, "{}", reply.body);
        assert_eq!(structured["counts"]["invalid_column"], 2, "{}", reply.body);
        assert_eq!(structured["effects"], json!({ "dataset_degraded": 2 }), "{}", reply.body);
        assert_eq!(structured["models"], 2, "{}", reply.body);
        let text = body["result"]["content"][0]["text"]
            .as_str()
            .expect("status tool returns text");
        assert!(text.contains("total: 2"), "{text}");
        assert!(text.contains("invalid_column: 2"), "{text}");
        assert!(text.contains("effect dataset_degraded: 2"), "{text}");
        assert!(text.contains("models: 2"), "{text}");
        drop(server.finish());
    }

    /// `served/datahub.rs::settings`'s own catalog/source block, with `served/harness.rs`'s
    /// `inbound: mode: direct` security in place of a flat deployment token - the two capabilities
    /// under test are scopes a single shared token cannot distinguish between.
    fn settings(server: &FakeServer, data: &DataDir, issuer: &MockIssuer, key_set: &Path) -> String {
        format!(
            "server:\n\
             {LOOPBACK}\
             security:\n\
             {SINGLE_USER}  inbound:\n    mode: \"direct\"\n    resource: \"{resource}\"\n    \
               authorization_server: \"{authorization_server}\"\n    key_set_file: \"{key_set}\"\n    \
               algorithms: [\"ES256\"]\n\
             telemetry:\n  \
               format: \"bunyan\"\n\
             catalogs:\n  \
               - name: \"{CATALOG}\"\n    \
                 kind: \"datahub\"\n    \
                 dir: \"/unused-for-datahub\"\n    \
                 data_dir: \"/unused-for-datahub\"\n    \
                 version: \"{VERSION}\"\n    \
                 endpoint: \"{endpoint}\"\n    \
                 token_file: \"{token_file}\"\n    \
                 metric_property: \"{DEPLOYMENT_PROPERTY}\"\n\
             sources:\n  \
               {CATALOG}:\n    \
                 kind: \"files\"\n    \
                 data_dir: \"{data_dir}\"\n    \
                 posture: \"shared-service-user\"\n",
            resource = issuer.audience(),
            authorization_server = issuer.issuer(),
            key_set = key_set.display(),
            endpoint = server.endpoint(),
            token_file = data.token_file().display(),
            data_dir = data.0.display(),
        )
    }

    #[test]
    fn a_base_scoped_caller_sees_counts_only_and_is_refused_the_detail_route() {
        let case = "catalog-status-base";
        let data = DataDir::prepared(case);
        let issuer = an_issuer();
        let published = PublishedKeySet::of(&issuer, case).expect("the key set publishes");
        let answers = pages_with_an_extra_unmapped_dataset();
        let server = FakeServer::start(answers);
        let deployment = start_configured(case, &settings(&server, &data, &issuer, published.path()));

        let token = issuer
            .mint(&Token::for_subject("operator-counts@example.com").granting(Capability::DescribeCatalogStatus.scope()))
            .expect("the issuer mints a counts-only token");

        let status = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG_STATUS), Some(&token));
        assert_eq!(status.status, 200, "{}", status.body);
        let body = status.json();
        assert!(body.get("total").is_some(), "{}", status.body);
        assert!(body.get("counts").is_some(), "{}", status.body);
        assert_eq!(
            body["counts"]["unmapped_platform"],
            serde_json::json!(1),
            "a counts-only reply must still count the drop: {}",
            status.body
        );
        assert_eq!(body["effects"]["dataset_left_out"], serde_json::json!(1), "{}", status.body);
        assert!(
            body.get("offenders").is_none(),
            "a counts-only body must never carry an `offenders` field at all: {}",
            status.body
        );

        let refused = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG_STATUS_DETAIL), Some(&token));
        assert_eq!(
            refused.status, 403,
            "holding only the counts scope must not reach the detail route: {}",
            refused.body
        );
        assert_eq!(refused.json()["code"], "insufficient_scope", "{}", refused.body);
    }

    #[test]
    fn a_detail_scoped_caller_sees_the_offender_urn_and_reason() {
        let case = "catalog-status-detail";
        let data = DataDir::prepared(case);
        let issuer = an_issuer();
        let published = PublishedKeySet::of(&issuer, case).expect("the key set publishes");
        let answers = pages_with_an_extra_unmapped_dataset();
        let server = FakeServer::start(answers);
        let deployment = start_configured(case, &settings(&server, &data, &issuer, published.path()));

        let token = issuer
            .mint(&Token::for_subject("operator-detail@example.com").granting(Capability::DescribeCatalogStatusDetail.scope()))
            .expect("the issuer mints a detail token");

        let detail = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG_STATUS_DETAIL), Some(&token));
        assert_eq!(detail.status, 200, "{}", detail.body);
        let body = detail.json();
        assert_eq!(body["counts"]["unmapped_platform"], serde_json::json!(1), "{}", detail.body);
        assert_eq!(body["effects"]["dataset_left_out"], serde_json::json!(1), "{}", detail.body);
        let offenders = body["offenders"].as_array().expect("offenders is an array");
        let expected_urn = extra_dataset_urn();
        assert!(
            offenders.iter().any(|offender| {
                offender["urn"] == serde_json::json!(expected_urn)
                    && offender["reason"] == serde_json::json!("unmapped_platform")
                    && offender["effect"] == serde_json::json!("dataset_left_out")
            }),
            "expected an unmapped_platform offender naming {expected_urn}, got: {}",
            detail.body
        );

        // Holding the detail scope alone - not the counts scope too - must still reach THIS route;
        // the two scopes are independent, not a ladder.
        let base = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG_STATUS), Some(&token));
        assert_eq!(
            base.status, 403,
            "holding only the detail scope must not reach the counts-only route: {}",
            base.body
        );
    }

    #[test]
    fn an_unauthenticated_caller_is_refused_both_routes() {
        let case = "catalog-status-unauthenticated";
        let data = DataDir::prepared(case);
        let issuer = an_issuer();
        let published = PublishedKeySet::of(&issuer, case).expect("the key set publishes");
        let answers = pages_with_an_extra_unmapped_dataset();
        let server = FakeServer::start(answers);
        let deployment = start_configured(case, &settings(&server, &data, &issuer, published.path()));

        let status = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG_STATUS), None);
        let detail = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG_STATUS_DETAIL), None);
        assert_eq!(status.status, 401, "{}", status.body);
        assert_eq!(detail.status, 401, "{}", detail.body);
    }

    /// This catalog's own name - `github.com/telekom/sutura#2153`'s own fixture, deliberately
    /// distinct from [`CATALOG`] above so the two cases never share a scratch path. It is a
    /// `Mixed` deployment's `datahub` entry (`served/mixed_datahub_degraded.rs`'s own pattern): a
    /// `platform_instances`-only `datahub` catalog that keeps zero models next to a healthy
    /// `markdown` catalog, so the deployment boots even though this catalog's one dataset is
    /// skipped.
    const INSTANCES_CATALOG: &str = "instances_only";

    /// A standalone `bigquery` dataset - the platform this deployment maps nowhere, the offender
    /// `github.com/telekom/sutura#2153`'s fix must name as `unmapped_platform`. The catalog declares
    /// `platform_instances` for `postgres` only, so this dataset is scoped to neither map: proving
    /// `#2153`'s own point needs nothing more than one dataset on a platform the catalog never
    /// names, not a second, instance-qualified one - instance resolution itself is already proven by
    /// `crates/sutura-catalog-datahub/src/tests/skip_and_report.rs`'s
    /// `a_platform_instance_table_path_resolves_through_the_declared_source`.
    fn standalone_bigquery_dataset() -> serde_json::Value {
        json!({
            "urn": "urn:li:dataset:(urn:li:dataPlatform:bigquery,proj.ds.orphan,PROD)",
            "schemaMetadata": { "value": { "fields": [{"fieldPath": "id"}] } },
            "datasetProperties": { "value": { "description": "Named by neither platforms nor platform_instances." } },
        })
    }

    fn standalone_bigquery_urn() -> &'static str {
        "urn:li:dataset:(urn:li:dataPlatform:bigquery,proj.ds.orphan,PROD)"
    }

    /// `read()`'s three page requests: the dataset page carries only the standalone `bigquery`
    /// dataset, the relationship and metric pages are empty.
    fn instances_only_answers() -> Vec<Scripted> {
        let dataset_page = json!({ "entities": [standalone_bigquery_dataset()] });
        let empty = json!({ "entities": [] });
        vec![Scripted::ok(&dataset_page), Scripted::ok(&empty), Scripted::ok(&empty)]
    }

    /// A `Mixed` deployment: the `datahub` catalog declares `platform_instances: {postgres: {prod:
    /// pg}}` and no `platforms:` key at all, so its one scripted dataset (on `bigquery`, a platform
    /// named by neither map) is dropped; a healthy `markdown` catalog over `example_root()` sits
    /// beside it so the service still has something to serve and boots -
    /// `served/mixed_datahub_degraded.rs`'s own shape.
    fn instances_only_settings(server: &FakeServer, token_file: &Path) -> String {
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
               - name: \"{INSTANCES_CATALOG}\"\n    \
                 kind: \"datahub\"\n    \
                 dir: \"/unused-for-datahub\"\n    \
                 data_dir: \"/unused-for-datahub\"\n    \
                 version: \"{VERSION}\"\n    \
                 endpoint: \"{endpoint}\"\n    \
                 token_file: \"{token_file}\"\n    \
                 metric_property: \"{DEPLOYMENT_PROPERTY}\"\n    \
                 platform_instances:\n      \
                   postgres:\n        \
                     prod: \"pg\"\n  \
               - name: \"model\"\n    \
                 kind: \"markdown\"\n    \
                 dir: \"{catalog}\"\n    \
                 data_dir: \"{data}\"\n    \
                 version: \"{VERSION}\"\n\
             sources:\n  \
               pg:\n    \
                 kind: \"files\"\n    \
                 data_dir: \"{data}\"\n    \
                 posture: \"shared-service-user\"\n  \
               local:\n    \
                 kind: \"files\"\n    \
                 data_dir: \"{data}\"\n    \
                 posture: \"shared-service-user\"\n",
            endpoint = server.endpoint(),
            token_file = token_file.display(),
            catalog = example.join("catalog").display(),
            data = data.display(),
        )
    }

    /// `platform_instances:` alone scopes the `datahub` catalog to the `postgres` platform it
    /// declares and, because the single-`bigquery`-platform default is withheld whenever either map
    /// is declared, skips the standalone `bigquery` dataset as `unmapped_platform` rather than
    /// silently binding it to the catalog's own name - `github.com/telekom/sutura#2153`. A healthy
    /// `markdown` catalog alongside it is what lets the deployment boot at all, per
    /// `served/mixed_datahub_degraded.rs`.
    ///
    /// RED/GREEN: `proj.ds.orphan` is a plain 3-part `<db>.<schema>.<table>` path, so it parses as a
    /// table like any other - on base, `platforms()` is empty here, so the buggy default binds it to
    /// the catalog's own `bigquery` source instead of skipping it: the `instances_only` entry's
    /// `counts.unmapped_platform` reads `0`, not `1`, its `degraded` reads `false`, not `true`, and
    /// the captured dataset-list request names `bigquery` too, not `postgres` alone - RED. GREEN is
    /// this test as written.
    #[test]
    fn platform_instances_alone_scopes_to_its_platforms_and_skips_an_unmapped_bigquery_dataset() {
        let case = "catalog-status-instances-only";
        let token_file = derived_beside(&config_path(case));
        drop(std::fs::remove_dir_all(&token_file));
        std::fs::create_dir_all(&token_file).expect("the data directory is creatable");
        let token_file = token_file.join("token");
        std::fs::write(&token_file, "pat-under-test\n").expect("the token file is writable");

        // `catalog::load_for_serving` reads the datahub catalog's three pages once -
        // `served/mixed_datahub_degraded.rs`'s own accounting - so the fake must answer THREE
        // connections.
        let answers = instances_only_answers();
        let server = FakeServer::start(answers);
        let deployment = start_configured(case, &instances_only_settings(&server, &token_file));

        let status_reply = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG_STATUS), Some(TOKEN));
        assert_eq!(status_reply.status, 200, "{}", status_reply.body);
        let status_body = status_reply.json();
        let per_catalog = status_body["per_catalog"]
            .as_array()
            .expect("a mixed deployment reports per-catalog status");
        let instances = per_catalog
            .iter()
            .find(|entry| entry["name"] == INSTANCES_CATALOG)
            .unwrap_or_else(|| panic!("no per-catalog entry named {INSTANCES_CATALOG}: {status_body}"));
        assert_eq!(
            instances["counts"]["unmapped_platform"],
            json!(1),
            "the standalone bigquery dataset must be the one and only unmapped_platform skip: {status_body}"
        );
        assert_eq!(instances["models"], json!(0), "{status_body}");
        assert_eq!(instances["degraded"], json!(true), "{status_body}");

        let detail_reply = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG_STATUS_DETAIL), Some(TOKEN));
        assert_eq!(detail_reply.status, 200, "{}", detail_reply.body);
        let detail_body = detail_reply.json();
        let offenders = detail_body["offenders"]
            .as_array()
            .expect("the detail route carries offenders");
        assert!(
            offenders.iter().any(|offender| {
                offender["reason"] == json!("unmapped_platform") && offender["urn"] == json!(standalone_bigquery_urn())
            }),
            "the bigquery dataset must be named as the unmapped_platform offender: {detail_body}"
        );

        // The dataset-list request's query names only `postgres` - the server-side allow-list must
        // not widen to include `bigquery` just because `platforms:` was never written.
        let authorizations = server.finish();
        let dataset_requests: Vec<_> = authorizations
            .iter()
            .filter(|request| request.request_line().contains("query="))
            .collect();
        assert!(
            !dataset_requests.is_empty(),
            "at least one request must carry a query=: {authorizations:?}"
        );
        for request in dataset_requests {
            assert!(
                request.request_line().contains("postgres"),
                "the dataset query must name postgres: {}",
                request.request_line()
            );
            assert!(
                !request.request_line().contains("bigquery"),
                "the dataset query must not name bigquery - platform_instances alone must not widen \
                 the allow-list to the single-platform default: {}",
                request.request_line()
            );
        }
    }
}
