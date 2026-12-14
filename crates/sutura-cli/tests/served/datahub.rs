//! `catalog.kind: datahub`, served for real: a loopback `DataHub` fake (issue #202's own, reused
//! from `sutura_catalog_datahub::test_support` rather than rebuilt here) backs a composed deployment
//! that boots and answers a certified question over HTTP - the wave-one E2E plan's lane 2 cell,
//! "a served binary built with the new feature boots against a `DataHub` catalog and answers a
//! certified question."
//!
//! # Why this is a NEW file rather than a case added to `served.rs`
//!
//! Every existing case in this suite serves a `markdown` catalog; this one serves a `datahub`
//! catalog, behind this crate's `datahub` feature, over an HTTP fake instead of a files-backed
//! prose tree. Splitting it keeps `served.rs` markdown-only and this file's own `#[cfg(feature =
//! "datahub")]` gate legible at the module boundary rather than smeared across one `#[cfg]` per
//! case in a shared file - the same reason `harness/postgres.rs` is its own file behind `postgres`.
//!
//! # The source mapping this test exercises, and why the data is `files`-backed
//!
//! `open_one_datahub_catalog` (`crates/sutura-cli/src/catalog.rs`) maps `catalogs[].platforms`, and
//! an entry that writes none maps the single literal `"bigquery"`, answered by the CATALOG's OWN
//! declared name - the same convention `sutura_catalog_datahub::fixture::over_fixture_source` uses. So this
//! deployment's `sources:` entry is named IDENTICALLY to its `catalogs:` entry (`"metrics"`, below),
//! and its `kind` is `files`: nothing here needs a real `BigQuery`, because the mapping only cares that
//! the NAME matches, not that the engine behind it is the platform `DataHub`'s dataset aspects claim.
//! `crates/sutura-exec-datafusion` reads one CSV per table, named after the model's `table`, which is
//! why the two files below are `orders.csv`/`customers.csv` - the datasets
//! `sutura_catalog_datahub::test_support::dataset_page` declares sit on tables `orders`/`customers`
//! (the URN's middle segment), so the engine resolves each to its own `<table>.csv`.
//!
//! # The fixture reused, and the anchor deliberately reasoned about
//!
//! `test_support::happy_path_answers()` serves the SAME three pages
//! `crates/sutura-catalog-datahub/tests/http_reader.rs` certifies against - unmodified, so this test
//! cannot drift from that crate's own proof of the wire shape. That corpus's certified `revenue`
//! metric carries an ANCHOR: `{"range":{"start":"2026-06-01","end":"2026-07-01"},"value":"412345"}` -
//! `sutura_app::verify_anchors` RE-EXECUTES it against the attached engine at BOOT, before this
//! process ever reports `listening` (`served/harness.rs`'s `START_BUDGET` doc says so). So the CSV
//! rows below are not arbitrary: `SUM(amount_cents) WHERE status = 'active' AND order_date IN
//! [2026-06-01, 2026-07-01)` is engineered to equal exactly `412345`, split across three active
//! orders (200000 + 150000 + 62345) plus one cancelled order and one out-of-range order that must
//! NOT be counted - the anchor check is itself a second, boot-time proof that this test's data is
//! correct, ahead of anything this file asserts by asking. A CSV total this file got wrong would
//! fail the DEPLOYMENT'S OWN boot, not a later assertion.
//!
//! # What is asserted after boot
//!
//! One POST of `{"metrics":["revenue"],"grain":"month","range":{"start":"2026-06-01","end":"2026-07-01"}}`
//! (no dimension, so the relationship to `customers` is exercised only structurally - harvested,
//! assembled, never joined for this question). The assertion is against `answer["rows"]`, mirroring
//! `served.rs`'s own `recurring_revenue_june` shape byte for byte (`columns`, `rows`,
//! `executed_as`).
//!
//! # RED/GREEN
//!
//! The mutation this cell is meant to catch: revert `crates/sutura-cli/src/catalog.rs`'s `Datahub` arm to
//! the unconditional refusal it replaced - RED, the deployment never boots, `refused_to_start`'s
//! shape rather than this file's. GREEN is this file as written. Verified by this branch's lane and
//! independently by the PR review's mutations (M1/M4/M6 red, base green).

// A served question over two kinds of source, models and metric read from the same `DataHub` fake.
#[cfg(all(feature = "postgres", feature = "clickhouse"))]
#[path = "federated.rs"]
mod federated;

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use sutura_app::Capability;
    use sutura_catalog_datahub::test_support::{DEPLOYMENT_PROPERTY, FakeServer, happy_path_answers};
    use sutura_dev::issuer::{PublishedKeySet, Token};

    use crate::harness::{LOOPBACK, SINGLE_USER, TOKEN, VERSION, an_issuer, config_path, derived_beside, start_configured, v1};

    /// The catalog's declared name, reused verbatim as the `sources:` entry's own name - see the
    /// module header on why that identity is what the fixed `"bigquery"` alias mapping needs.
    const CATALOG: &str = "metrics";

    /// `orders`'s rows: three active orders inside the certified anchor's June window (summing to
    /// its declared `412345`), one cancelled order inside the window (excluded by the metric's own
    /// `required_filters`), and one active order outside the window (excluded by the question's
    /// range) - so a filter or a range mistake would move the total rather than leave it looking
    /// right by accident. The file is named `<table>.csv`: the datasets `test_support::dataset_page`
    /// declares are on tables `orders`/`customers` (the URN's middle segment), and the `files`
    /// engine reads one CSV per model, named after the model's `table`.
    const ORDERS_CSV: &str = "order_id,customer_id,amount_cents,order_date,status\n\
         O1,C1,200000,2026-06-01,active\n\
         O2,C2,150000,2026-06-01,active\n\
         O3,C1,62345,2026-06-01,active\n\
         O4,C2,999999,2026-06-01,cancelled\n\
         O5,C1,111111,2026-05-01,active\n";

    /// `customers`'s rows - the `segment` dimension `test_support::relationship_page`'s harvested
    /// relationship reaches, unused by the question this file asks but required for the bundle to
    /// assemble (a dimension's `via` names a relationship whose target model must exist and load).
    const CUSTOMERS_CSV: &str = "customer_id,segment\n\
         C1,retail\n\
         C2,wholesale\n";

    /// A directory this test owns and removes on every path out, including a panicking assertion -
    /// the same promise `served/harness.rs`'s own `Served`/`Spawned` guards make for the settings
    /// directory, made here for the sibling one this case writes its CSVs into. A sibling of the
    /// settings directory rather than inside it: `written()` (via `start_configured`) clears and
    /// recreates the settings directory, which would delete these files if they lived under it.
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

        /// Writes a declared `security.outbound.transport_anchors` PEM bundle into this data
        /// directory (a sibling of the settings directory, which `written()` clears), returning its
        /// absolute path - the path a deployment's `security.outbound` names.
        fn bundle_file(&self, name: &str, certificate: &rcgen::Certificate) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, certificate.pem()).expect("the anchor bundle is writable");
            path
        }
    }

    impl Drop for DataDir {
        fn drop(&mut self) {
            drop(std::fs::remove_dir_all(&self.0));
        }
    }

    /// The settings a `datahub`-kind deployment needs: `server`/`security`/`telemetry` mirror every
    /// other case in this suite (see `served/harness.rs::settings_over`); `catalogs`/`sources` are
    /// this file's own, since no existing helper writes a non-markdown catalog. `dir`/`data_dir` on
    /// the `catalogs` entry are `CatalogSettings::parse`'s two path fields, required non-empty for
    /// EVERY kind including `datahub` (a stated limit of this PR's settings surface), and unread by `open_one_datahub_catalog`
    /// - hence the obviously-unused placeholder value rather than a real directory.
    fn settings(server: &FakeServer, data: &DataDir) -> String {
        format!(
            "server:\n\
             {LOOPBACK}\
             security:\n\
             {SINGLE_USER}  access_token: \"{TOKEN}\"\n\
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
            endpoint = server.endpoint(),
            token_file = data.token_file().display(),
            data_dir = data.0.display(),
        )
    }

    fn multi_user_settings(base: &str, issuer: &sutura_dev::issuer::MockIssuer, key_set: &Path) -> String {
        base.replace(
            &format!("{SINGLE_USER}  access_token: \"{TOKEN}\"\n"),
            &format!(
                concat!(
                    "  identity: \"multi-user\"\n",
                    "  inbound:\n",
                    "    mode: \"direct\"\n",
                    "    resource: \"{}\"\n",
                    "    authorization_server: \"{}\"\n",
                    "    key_set_file: \"{}\"\n",
                    "    algorithms: [\"ES256\"]\n",
                ),
                issuer.audience(),
                issuer.issuer(),
                key_set.display()
            ),
        )
    }

    fn pages_with_finance_tag() -> Vec<sutura_catalog_datahub::test_support::Scripted> {
        let mut pages = happy_path_answers();
        let dataset = pages
            .iter_mut()
            .find(|answer| {
                answer
                    .body()
                    .windows(b"datasetProperties".len())
                    .any(|window| window == b"datasetProperties")
            })
            .expect("the fixture has a dataset page");
        let mut body: serde_json::Value = serde_json::from_slice(dataset.body()).expect("dataset page is JSON");
        body["entities"][0]["globalTags"] = serde_json::json!({"value":{"tags":[{"tag":"urn:li:tag:finance:approved"}]}});
        *dataset = sutura_catalog_datahub::test_support::Scripted::ok(&body);
        pages
    }

    fn pages_with_ownership(owners: &serde_json::Value) -> Vec<sutura_catalog_datahub::test_support::Scripted> {
        let mut pages = pages_with_finance_tag();
        let dataset = pages
            .iter_mut()
            .find(|answer| {
                answer
                    .body()
                    .windows(b"datasetProperties".len())
                    .any(|window| window == b"datasetProperties")
            })
            .expect("the fixture has a dataset page");
        let mut body: serde_json::Value = serde_json::from_slice(dataset.body()).expect("dataset page is JSON");
        body["entities"][0]["ownership"] = serde_json::json!({"value":{"owners":owners}});
        *dataset = sutura_catalog_datahub::test_support::Scripted::ok(&body);
        pages
    }

    #[cfg(feature = "agent")]
    fn pages_with_discovery_metadata() -> Vec<sutura_catalog_datahub::test_support::Scripted> {
        let mut pages = pages_with_finance_tag();
        let dataset = pages
            .iter_mut()
            .find(|answer| {
                answer
                    .body()
                    .windows(b"datasetProperties".len())
                    .any(|window| window == b"datasetProperties")
            })
            .expect("the fixture has a dataset page");
        let mut body: serde_json::Value = serde_json::from_slice(dataset.body()).expect("dataset page is JSON");
        body["entities"][0]["schemaMetadata"]["value"]["fields"][0] = serde_json::json!({
            "fieldPath":"order_id", "nativeDataType":"INT64", "description":"Ingested identifier.",
            "globalTags":{"tags":[{"tag":"urn:li:tag:pii"},{"tag":"urn:li:tag:Data Class 1C"}]},
            "glossaryTerms":{"terms":[{"urn":"urn:li:glossaryTerm:OrderNumber"}]}
        });
        body["entities"][0]["editableDatasetProperties"] = serde_json::json!({"value":{"description":"Curated orders."}});
        body["entities"][0]["glossaryTerms"] = serde_json::json!({"value":{"terms":[{"urn":"urn:li:glossaryTerm:Revenue"}]}});
        body["entities"][0]["globalTags"]["value"]["tags"]
            .as_array_mut()
            .expect("dataset tags are an array")
            .push(serde_json::json!({"tag":"urn:li:tag:Class 1C"}));
        body["entities"][0]["editableSchemaMetadata"] = serde_json::json!({"value":{"editableSchemaFieldInfo":[{
            "fieldPath":"order_id", "description":"Curated identifier.",
            "globalTags":{"tags":[{"tag":"urn:li:tag:event-time"}]},
            "glossaryTerms":{"terms":[{"urn":"urn:li:glossaryTerm:CuratedKey"}]}
        }]}});
        *dataset = sutura_catalog_datahub::test_support::Scripted::ok(&body);
        pages
    }

    #[cfg(feature = "agent")]
    struct DiscoveryServer {
        addr: std::net::SocketAddr,
        finished: std::sync::mpsc::Receiver<()>,
    }

    #[cfg(feature = "agent")]
    impl DiscoveryServer {
        fn start_discovery() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port is free");
            let addr = listener.local_addr().expect("the listener has an address");
            let (done, finished) = std::sync::mpsc::channel();
            let mut pages = pages_with_discovery_metadata();
            pages.extend(pages_with_discovery_metadata());
            let (page_tx, page_rx) = std::sync::mpsc::channel();
            for page in pages {
                drop(page_tx.send(page));
            }
            drop(page_tx);
            drop(thread::spawn(move || {
                for _ in 0..8 {
                    let Ok((mut stream, _)) = listener.accept() else { break };
                    let mut request = Vec::new();
                    let mut chunk = [0_u8; 4096];
                    while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                        let Ok(read) = stream.read(&mut chunk) else { break };
                        if read == 0 {
                            break;
                        }
                        request.extend_from_slice(&chunk[..read]);
                    }
                    let line = String::from_utf8_lossy(&request);
                    let body = if line.starts_with("POST /openapi/v3/entity/glossaryterm/batchGet ") {
                        serde_json::json!([
                            {"urn":"urn:li:glossaryTerm:OrderNumber","glossaryTermInfo":{"value":{"name":"Order Number"}}},
                            {"urn":"urn:li:glossaryTerm:Revenue","glossaryTermInfo":{"value":{"name":"Revenue"}}},
                            {"urn":"urn:li:glossaryTerm:CuratedKey","glossaryTermInfo":{"value":{"name":"Curated key"}}}
                        ])
                        .to_string()
                    } else {
                        let entity = line
                            .split("/openapi/v3/entity/")
                            .nth(1)
                            .and_then(|path| path.split(['?', ' ']).next())
                            .unwrap_or_default();
                        let selected = page_rx.try_iter().find(|answer| {
                            let body = answer.body();
                            let expected = match entity {
                                "dataset" => b"datasetProperties".as_slice(),
                                "semanticModel" => b"semanticModelInfo".as_slice(),
                                "metric" => b"metricInfo".as_slice(),
                                _ => return false,
                            };
                            body.windows(expected.len()).any(|window| window == expected)
                        });
                        selected.map_or_else(
                            || "{}".to_owned(),
                            |answer| String::from_utf8_lossy(answer.body()).into_owned(),
                        )
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    drop(stream.write_all(response.as_bytes()));
                }
                done.send(()).expect("the test is waiting for completion");
            }));
            Self { addr, finished }
        }

        fn discovery_endpoint(&self) -> String {
            format!("http://{}", self.addr)
        }

        fn finish_discovery(self) {
            self.finished
                .recv_timeout(Duration::from_secs(10))
                .expect("the bounded discovery server finishes");
        }
    }

    fn owner_profile(kind: &str, urn: &str, name: &str) -> sutura_catalog_datahub::test_support::Scripted {
        let aspect = if kind == "corpuser" { "corpUserInfo" } else { "corpGroupInfo" };
        let mut profile = serde_json::json!({"urn":urn});
        profile[aspect] = serde_json::json!({"value":{"displayName":name}});
        sutura_catalog_datahub::test_support::Scripted::ok(&serde_json::json!([profile]))
    }

    /// The one question this file asks: `revenue`, over exactly the certified anchor's own range -
    /// see the module header for why that range is not incidental.
    const QUESTION: &str = r#"{"metrics":["revenue"],"grain":"month","range":{"start":"2026-06-01","end":"2026-07-01"}}"#;

    #[test]
    fn a_datahub_catalog_answers_a_certified_question_from_the_served_binary() {
        let case = "datahub-answer";
        let data = DataDir::prepared(case);
        // The composition root loads `DataHubCatalog` TWICE at boot - once here for `catalog::load`
        // (so the engine can be opened for the sources the catalog names) and once inside
        // `LocalService::start_composed`, which loads the catalog it serves rather than trusting the
        // bundle it was handed (`crates/sutura-cli/src/serve.rs` says so). Each `load()` reads the
        // three pages, so the fake must answer SIX connections: `happy_path_answers()` twice. Because
        // every response carries `Connection: close`, the reader opens a fresh connection per page,
        // so after boot the fake has served exactly those six and `finish()` (below) returns what
        // the server already sent - no waiting on a seventh. Once boot is done no question reads the
        // fake again (`DataHubCatalog` read its snapshot at load).
        let mut answers = happy_path_answers();
        answers.extend(happy_path_answers());
        let server = FakeServer::start(answers);
        let deployment = start_configured(case, &settings(&server, &data));

        let reply = deployment.post(&v1(sutura_http::constants::base_paths::QUERY), Some(TOKEN), QUESTION);
        assert_eq!(reply.status, 200, "{}", reply.body);
        let body = reply.json();
        assert_eq!(body["outcome"], "answer", "{}", reply.body);
        assert_eq!(body["columns"], serde_json::json!(["period", "revenue"]));
        assert_eq!(body["rows"], serde_json::json!([["2026-06-01", "412345"]]));
        assert_eq!(
            body["executed_as"],
            serde_json::json!([{ "source": CATALOG, "posture": "shared-service-user" }]),
            "{}",
            reply.body
        );
        // **`token_file` actually reaches the wire.** The answer body alone would not prove the
        // declared token file was read and sent: a composition root that ignored it (or read the
        // wrong key) would still answer the question. So the served binary's captured requests must
        // ALL carry the bearer, one per page - `finish()` returns every request's `authorization`
        // header.
        let authorizations = server.finish();
        assert!(
            !authorizations.is_empty(),
            "the served binary sent no DataHub page request at all"
        );
        assert!(
            authorizations
                .iter()
                .all(|seen| seen.authorization() == Some("Bearer pat-under-test")),
            "every DataHub page request must carry the token_file's bearer, got: {authorizations:?}"
        );
    }

    /// The catalog's pages with every model on `platform` instead of `bigquery`, and the metric
    /// document naming its model by that platform.
    fn pages_on(platform: &str) -> Vec<sutura_catalog_datahub::test_support::Scripted> {
        use sutura_catalog_datahub::test_support::Scripted;
        let moved = |page: serde_json::Value| {
            let text = page
                .to_string()
                .replace("dataPlatform:bigquery", &format!("dataPlatform:{platform}"))
                .replace("bigquery__", &format!("{platform}__"));
            Scripted::ok(&serde_json::from_str(&text).expect("a page with a renamed platform is still JSON"))
        };
        happy_path_answers()
            .iter()
            .map(|answer| moved(serde_json::from_slice(answer.body()).expect("a happy-path page is JSON")))
            .collect()
    }

    #[test]
    fn a_declared_platform_routes_its_models_to_the_named_source() {
        let case = "datahub-platform-routed";
        let data = DataDir::prepared(case);
        let mut answers = pages_on("snowflake");
        answers.extend(pages_on("snowflake"));
        let server = FakeServer::start(answers);
        let routed = settings(&server, &data)
            .replace(
                "metric_property:",
                "platforms:\n      snowflake: \"lake\"\n    metric_property:",
            )
            .replace("  metrics:\n    kind: \"files\"", "  lake:\n    kind: \"files\"");
        assert!(
            routed.contains("snowflake: \"lake\"") && routed.contains("  lake:\n"),
            "{routed}"
        );
        let deployment = start_configured(case, &routed);

        let reply = deployment.post(&v1(sutura_http::constants::base_paths::QUERY), Some(TOKEN), QUESTION);
        assert_eq!(reply.status, 200, "{}", reply.body);
        let body = reply.json();
        assert_eq!(body["rows"], serde_json::json!([["2026-06-01", "412345"]]), "{}", reply.body);
        assert_eq!(
            body["executed_as"],
            serde_json::json!([{ "source": "lake", "posture": "shared-service-user" }]),
            "{}",
            reply.body
        );
    }

    /// **The boot-line cell that holds the CATALOG seam of #742's review-held limit**: a
    /// `catalog.kind: datahub` deployment whose endpoint dials an HTTPS loopback fake (leaf issued
    /// by a CA the deployment declares as `security.outbound.transport_anchors`) BOOTS and answers -
    /// proving the served binary threads its ONE boot-time `outbound` value into the catalog reader,
    /// whose handshake against the declared CA is what lets the catalog load at all. A reader that
    /// ignored the anchors (or a composition root that never handed them over) would refuse the
    /// self-signed leaf at CATALOG LOAD and the process would never report listening. This closes
    /// only the CATALOG half of #742's limit; the STS/job seam (`broker.rs:101`) stays
    /// review-held - handing the STS agent `None` still passes the whole suite.
    ///
    /// **RED/GREEN.** Removing the `outbound` threading from `crates/sutura-cli/src/catalog.rs` (or
    /// dropping the `.tls_config(..)` arm from the reader) makes the boot handshake refuse the
    /// leaf, `refused_to_start` fires, and this test goes red. GREEN is boot + the same certified
    /// answer the plaintext sibling asserts.
    ///
    /// **The fake and the corpus.** A loopback TLS server presenting an `rcgen`-issued IP-SAN leaf
    /// and answering the SAME `happy_path_answers()` (twice - `catalog::load` plus
    /// `LocalService::start_composed` read the three pages each, exactly as the plaintext sibling
    /// reasons), so a deployment declaring that leaf's own certificate as its anchor stores
    /// verifies it. `security.outbound` is anchors only, so no client identity is involved.
    #[test]
    fn a_declared_anchor_bundle_lets_the_served_datahub_catalog_boot_and_answer() {
        let case = "datahub-answer-anchored";
        let data = DataDir::prepared(case);
        let issued = issue();
        let bundle = data.bundle_file("declared-root.pem", &issued.certificate);
        let mut answers = happy_path_answers();
        answers.extend(happy_path_answers());
        let tls = TlsDataHub::start(&issued, answers);
        let deployment = start_configured(case, &settings_with_anchors(&tls, &data, &bundle));

        let reply = deployment.post(&v1(sutura_http::constants::base_paths::QUERY), Some(TOKEN), QUESTION);
        assert_eq!(reply.status, 200, "{}", reply.body);
        let body = reply.json();
        assert_eq!(body["outcome"], "answer", "{}", reply.body);
        assert_eq!(body["rows"], serde_json::json!([["2026-06-01", "412345"]]));
    }

    /// A self-signed leaf whose SAN names the IP literal the endpoint dials (`127.0.0.1`): server
    /// name verification is by dial, so the SAN must match the literal in the declared `endpoint`.
    struct Issued {
        certificate: rcgen::Certificate,
        key: rcgen::KeyPair,
    }

    fn issue() -> Issued {
        // `CertificateParams::new` turns a SAN string that parses as an IP into
        // `SanType::IpAddress` - the SAN rustls checks an IP dial against.
        let params =
            rcgen::CertificateParams::new([String::from("127.0.0.1")]).expect("an IP subject alternative name parameterizes");
        let key = rcgen::KeyPair::generate().expect("a key pair generates");
        let certificate = params.self_signed(&key).expect("a self-signed leaf signs");
        Issued { certificate, key }
    }

    #[expect(deprecated, reason = "Keep the existing ring provider for this rustls transport")]
    fn server_config(issued: &Issued) -> Arc<rustls::ServerConfig> {
        let chain: Vec<CertificateDer<'static>> = vec![issued.certificate.der().clone()];
        let key = PrivateKeyDer::try_from(issued.key.serialize_der()).expect("a generated key is a usable private key");
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        Arc::new(
            rustls::ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("the default protocol versions are safe")
                .with_no_client_auth()
                .with_single_cert(chain, key)
                .expect("a freshly generated chain and its own key are a usable pair"),
        )
    }

    /// A loopback TLS `DataHub` fake answering the given scripted pages, presenting one leaf. The
    /// deployment's catalog is read twice (load plus serve), so the corpus below carries six pages.
    struct TlsDataHub {
        addr: std::net::SocketAddr,
        handle: Option<thread::JoinHandle<()>>,
    }

    impl TlsDataHub {
        fn start(issued: &Issued, answers: Vec<sutura_catalog_datahub::test_support::Scripted>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port is free");
            let addr = listener.local_addr().expect("a bound listener has a local address");
            let config = server_config(issued);
            let handle = thread::spawn(move || serve_until(&listener, &config, &answers));
            Self {
                addr,
                handle: Some(handle),
            }
        }
    }

    impl Drop for TlsDataHub {
        fn drop(&mut self) {
            let _ignored = self.handle.take();
        }
    }

    fn serve_until(
        listener: &TcpListener,
        config: &Arc<rustls::ServerConfig>,
        answers: &[sutura_catalog_datahub::test_support::Scripted],
    ) {
        let _ignored = listener.set_nonblocking(true);
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut next = 0;
        while next < answers.len() && Instant::now() < deadline {
            match listener.accept() {
                Ok((stream, _)) => {
                    // On Darwin, an accepted socket inherits the LISTENER's non-blocking flag -
                    // undone here so the read/write calls below block normally rather than
                    // racing a `WouldBlock` mid-handshake or mid-response.
                    let _ignored = stream.set_nonblocking(false);
                    serve_connection(stream, config, &answers[next]);
                    next += 1;
                }
                Err(cause) if cause.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
    }

    fn serve_connection(
        stream: TcpStream,
        config: &Arc<rustls::ServerConfig>,
        answer: &sutura_catalog_datahub::test_support::Scripted,
    ) {
        let mut tcp: TcpStream = stream;
        let mut connection = rustls::ServerConnection::new(Arc::clone(config)).expect("a server connection builds");
        {
            let mut tls = rustls::Stream::new(&mut connection, &mut tcp);
            let mut request = [0_u8; 2048];
            let _ignored = tls.read(&mut request);
            let head = format!(
                "HTTP/1.1 {} OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                answer.status_code(),
                answer.body().len()
            );
            let _ignored = tls.write_all(head.as_bytes());
            let _ignored = tls.write_all(answer.body());
        }
        // A graceful `close_notify` before the socket drops - see `http_reader.rs`'s own
        // `serve_connection` for why an abrupt drop reads as `UnexpectedEof` on the client side.
        connection.send_close_notify();
        let _ignored = connection.complete_io(&mut tcp);
    }

    /// The settings for the anchored boot-line cell - the plaintext sibling's [`settings`], with the
    /// endpoint dialed over `https://` and a `security.outbound.transport_anchors` naming the CA
    /// that signed the fake's leaf. Absolute bundle path (a relative one is refused).
    fn settings_with_anchors(tls: &TlsDataHub, data: &DataDir, bundle: &Path) -> String {
        let anchors = format!("  outbound:\n    transport_anchors: \"{}\"\n", bundle.display());
        format!(
            "server:\n\
             {LOOPBACK}\
             security:\n\
             {SINGLE_USER}  access_token: \"{TOKEN}\"\n\
             {ANCHORS}telemetry:\n  \
               format: \"bunyan\"\n\
             catalogs:\n  \
               - name: \"{CATALOG}\"\n    \
                 kind: \"datahub\"\n    \
                 dir: \"/unused-for-datahub\"\n    \
                 data_dir: \"/unused-for-datahub\"\n    \
                 version: \"{VERSION}\"\n    \
                 endpoint: \"https://{addr}\"\n    \
                 token_file: \"{token_file}\"\n    \
                 metric_property: \"{DEPLOYMENT_PROPERTY}\"\n\
             sources:\n  \
               {CATALOG}:\n    \
                 kind: \"files\"\n    \
                 data_dir: \"{data_dir}\"\n    \
                 posture: \"shared-service-user\"\n",
            addr = tls.addr,
            token_file = data.token_file().display(),
            data_dir = data.0.display(),
            ANCHORS = anchors,
        )
    }

    /// The digest the declared definition pins to, built in-process by `DataHubCatalog` over its own
    /// `HttpAspectReader` against a second fake serving the same pages - never from a reply, and
    /// never through the served binary's composition root or its wire. **Limit:** it shares the
    /// reader and the adapter's assembly with the served path, so a fault in either that corrupts
    /// both sides alike is not caught here; `sutura-catalog-datahub`'s `tests/http_reader.rs` holds
    /// the reader.
    fn declared_digest() -> String {
        use sutura_catalog_datahub::DataHubCatalog;
        use sutura_catalog_datahub::http::{Endpoint, HttpAspectReader, ReadBounds};
        use sutura_domain::identity::Secret;
        use sutura_domain::model::SourceName;
        use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};

        let server = FakeServer::start(happy_path_answers());
        let name = SourceName::parse(CATALOG).expect("the catalog name is a source name");
        let reader = HttpAspectReader::new(
            Endpoint::parse(&server.endpoint()).expect("the fake's own endpoint is usable"),
            String::from(DEPLOYMENT_PROPERTY),
            Secret::new(String::from("pat-under-test")),
            ReadBounds::parse(10, 1 << 20).expect("a positive timeout and cap are usable bounds"),
            None,
        );
        let mut sources = std::collections::BTreeMap::new();
        drop(sources.insert(String::from("bigquery"), name.clone()));
        let pinned = DataHubCatalog::new(
            name,
            DefinitionVersion::parse(VERSION).expect("the declared version parses"),
            sources,
            reader,
        )
        .load()
        .expect("the declared definition loads in-process");
        drop(server.finish());
        String::from(pinned.digest().as_str())
    }

    /// Boots a datahub deployment and returns its `/catalog` listing.
    fn served_listing(case: &str) -> serde_json::Value {
        let data = DataDir::prepared(case);
        let mut answers = happy_path_answers();
        answers.extend(happy_path_answers());
        let server = FakeServer::start(answers);
        let deployment = start_configured(case, &settings(&server, &data));
        let reply = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG), Some(TOKEN));
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.json()
    }

    /// A datahub catalog served by the binary boots and its `/catalog` listing carries the declared
    /// version and the digest [`declared_digest`] builds.
    ///
    /// **RED/GREEN.** The committed claim patch replaces `settings.version().clone()` in
    /// `open_one_datahub_catalog` with a constant version, and the version assertion goes red.
    #[test]
    fn a_datahub_catalog_boots_and_lists_its_declared_version_and_digest_from_the_served_binary() {
        let body = served_listing("datahub-boot-and-list");
        assert_eq!(
            body["metrics"].as_array().map(Vec::len),
            Some(1),
            "a DataHub catalog with one metric must list one: {body}"
        );
        assert_eq!(
            body["provenance"]["definition_version"], VERSION,
            "the served bundle must be stamped with the declared version: {body}"
        );
        assert_eq!(
            body["provenance"]["definition_digest"],
            declared_digest().as_str(),
            "the served digest must be the declared definition's own: {body}"
        );
    }

    /// The served listing's digest is the one the declared definition pins to, not merely present
    /// (`DefinitionDigest::parse` already refuses an empty one).
    ///
    /// **RED/GREEN.** The committed claim patch makes `bundle_body` (`crates/sutura-http/src/wire.rs`)
    /// list a constant digest, and this assertion goes red.
    #[test]
    fn a_served_datahub_listing_carries_the_digest_its_declared_definition_pins_to() {
        let body = served_listing("datahub-listed-digest");
        assert_eq!(
            body["provenance"]["definition_digest"],
            declared_digest().as_str(),
            "the served digest must be the declared definition's own: {body}"
        );
    }

    /// Metadata-only `DataHub` discovery serves the descriptive model inventory without opening a
    /// warehouse. The metric remains visible and refuses by metric name; raw SQL has no admitted
    /// table for the source-less models and refuses without starting a driver.
    #[test]
    fn a_metadata_only_datahub_catalog_discovers_models_and_refuses_queries_without_a_source() {
        let case = "datahub-metadata-only";
        let data = DataDir::prepared(case);
        let mut answers = pages_with_finance_tag();
        answers.extend(pages_with_finance_tag());
        let server = FakeServer::start(answers);
        let yaml = settings(&server, &data).replace("    metric_property:", "    metadata_only: true\n    metric_property:");
        let mut yaml = yaml
            .split("sources:\n")
            .next()
            .expect("settings include source section")
            .to_owned();
        yaml.push_str("tools:\n  run_sql:\n    enabled: true\n");
        let deployment = start_configured(case, &yaml);

        let listing = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG), Some(TOKEN));
        assert_eq!(listing.status, 200, "{}", listing.body);
        let catalog = listing.json();
        assert_eq!(catalog["metrics"][0]["name"], "revenue", "{catalog}");

        let metric = deployment.post(&v1(sutura_http::constants::base_paths::QUERY), Some(TOKEN), QUESTION);
        assert_eq!(metric.status, 422, "{}", metric.body);
        assert_eq!(metric.json()["reason"]["code"], "metadata_only_model", "{}", metric.body);
        assert!(
            metric.body.contains("revenue"),
            "the refusal names the visible metric: {}",
            metric.body
        );

        let raw = deployment.post(
            &v1(sutura_http::constants::base_paths::RUN_SQL),
            Some(TOKEN),
            &serde_json::json!({"statement":"select * from orders"}).to_string(),
        );
        assert_eq!(raw.status, 422, "{}", raw.body);
        assert_eq!(raw.json()["code"], "metadata_only_model", "{}", raw.body);
        assert!(raw.body.contains("bigquery__orders"), "{}", raw.body);
        drop(server.finish());
        drop(deployment);

        let case = "datahub-bound-after-discovery";
        let data = DataDir::prepared(case);
        let mut answers = pages_with_finance_tag();
        answers.extend(pages_with_finance_tag());
        let server = FakeServer::start(answers);
        let yaml = settings(&server, &data).replace(
            "    metric_property:",
            &format!("    platforms: {{bigquery: {CATALOG}}}\n    metric_property:"),
        );
        let deployment = start_configured(case, &yaml);
        let metric = deployment.post(&v1(sutura_http::constants::base_paths::QUERY), Some(TOKEN), QUESTION);
        assert_eq!(metric.status, 200, "{}", metric.body);
        drop(server.finish());
    }

    #[test]
    fn a_multi_user_caller_sees_an_open_metadata_only_datahub_catalog() {
        let case = "datahub-metadata-only-multi-user";
        let data = DataDir::prepared(case);
        let issuer = an_issuer();
        let published = PublishedKeySet::of(&issuer, case).expect("the key set publishes");
        let mut answers = pages_with_finance_tag();
        answers.extend(pages_with_finance_tag());
        let server = FakeServer::start(answers);
        let yaml = multi_user_settings(&settings(&server, &data), &issuer, published.path()).replace(
            "    metric_property:",
            "    metadata_only: true\n    audience: open\n    metric_property:",
        );
        let yaml = yaml.split("sources:\n").next().expect("source section exists");
        let deployment = start_configured(case, yaml);
        let token = issuer
            .mint(&Token::for_subject("reader@example.com").granting(Capability::DescribeCatalog.scope()))
            .expect("the issuer mints a caller token");

        let listing = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG), Some(&token));
        assert_eq!(listing.status, 200, "{}", listing.body);
        assert_eq!(
            listing.json()["metrics"][0]["name"],
            "revenue",
            "signed caller sees the open catalog metric: {}",
            listing.body
        );
        let model = deployment.get(
            &format!(
                "{}?model=bigquery__customers",
                v1(sutura_http::constants::base_paths::CATALOG)
            ),
            Some(&token),
        );
        assert_eq!(model.status, 200, "signed caller sees the open model: {}", model.body);
        assert!(model.body.contains("bigquery__customers"), "{}", model.body);

        drop(server.finish());
    }

    #[test]
    fn a_restricted_datahub_audience_filters_models_and_metrics_for_signed_callers() {
        let case = "datahub-restricted-audience-callers";
        let data = DataDir::prepared(case);
        let issuer = an_issuer();
        let published = PublishedKeySet::of(&issuer, case).expect("the key set publishes");
        let mut answers = pages_with_finance_tag();
        answers.extend(pages_with_finance_tag());
        let server = FakeServer::start(answers);
        let yaml = multi_user_settings(&settings(&server, &data), &issuer, published.path())
            .replace(
                "    algorithms: [\"ES256\"]\n",
                "    algorithms: [\"ES256\"]\n  audience_mapping:\n    finance-team: [finance]\n",
            )
            .replace(
                "    metric_property:",
                "    metadata_only: true\n    audience: {restricted: [finance]}\n    metric_property:",
            );
        let yaml = yaml.split("sources:\n").next().expect("source section exists");
        let deployment = start_configured(case, yaml);
        let no_grant = issuer
            .mint(&Token::for_subject("reader@example.com").granting(Capability::DescribeCatalog.scope()))
            .expect("the issuer mints an unmapped caller token");
        let with_grant = issuer
            .mint(
                &Token::for_subject("finance@example.com")
                    .granting(Capability::DescribeCatalog.scope())
                    .claiming("groups", serde_json::json!(["finance-team"])),
            )
            .expect("the issuer mints a finance caller token");
        let catalog = v1(sutura_http::constants::base_paths::CATALOG);

        for token in [&no_grant, &with_grant] {
            let models = deployment.get(&format!("{catalog}?model=bigquery__customers"), Some(token));
            let revenue = deployment.get(&format!("{catalog}?metric=revenue"), Some(token));
            if token == &no_grant {
                assert_eq!(models.status, 404, "unmapped model is hidden: {}", models.body);
                assert_eq!(revenue.status, 404, "unmapped metric is hidden: {}", revenue.body);
            } else {
                assert_eq!(models.status, 200, "granted model is visible: {}", models.body);
                assert!(models.body.contains("bigquery__customers"), "{}", models.body);
                assert_eq!(revenue.status, 200, "granted metric is visible: {}", revenue.body);
                assert!(revenue.body.contains("revenue"), "{}", revenue.body);
            }
        }

        drop(server.finish());
    }

    #[cfg(feature = "agent")]
    #[test]
    fn a_metadata_only_datahub_catalog_lists_its_tags_without_opening_a_source() {
        let case = "datahub-metadata-only-discovery";
        let data = DataDir::prepared(case);
        let server = DiscoveryServer::start_discovery();
        let endpoint = server.discovery_endpoint();
        let empty = FakeServer::start(Vec::new());
        let yaml = settings(&empty, &data)
            .replace(&empty.endpoint(), &endpoint)
            .replace(LOOPBACK, crate::harness::AGENT_LOOPBACK)
            .replace("    metric_property:", "    metadata_only: true\n    metric_property:");
        let mut yaml = yaml.split("sources:\n").next().expect("source section exists").to_owned();
        yaml.push_str("prompt:\n  list_physical_schema: true\n");
        let deployment = start_configured(case, &yaml);

        let _initialized = deployment.mcp(
            Some(TOKEN),
            &serde_json::json!({
                "jsonrpc":"2.0", "id":1, "method":"initialize",
                "params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"served-test","version":"0"}}
            })
            .to_string(),
        );
        let listing = deployment.mcp(
            Some(TOKEN),
            &serde_json::json!({
                "jsonrpc":"2.0", "id":2, "method":"tools/call",
                "params":{"name":"describe_catalog","arguments":{}}
            })
            .to_string(),
        );
        assert_eq!(listing.status, 200, "{}", listing.body);
        let models = &listing.json()["result"]["structuredContent"]["models"];
        assert!(models.as_array().is_some_and(|models| models.len() == 2), "{}", listing.body);
        let orders = models
            .as_array()
            .expect("model list is an array")
            .iter()
            .find(|model| model["name"] == "bigquery__orders")
            .expect("orders model is listed");
        assert!(
            orders.get("source").is_none(),
            "discovery model acquired a fake source: {orders}"
        );
        assert!(
            orders["tags"]
                .as_array()
                .is_some_and(|tags| tags.iter().any(|tag| tag == "finance:approved") && tags.iter().any(|tag| tag == "Class 1C")),
            "{orders}"
        );
        assert_eq!(orders["columns"].as_array().map(Vec::len), Some(5), "{orders}");
        assert_eq!(orders["description"], "Curated orders.", "{orders}");
        assert_eq!(orders["terms"][0], "Revenue (Revenue)", "{orders}");
        let order_id = orders["columns"]
            .as_array()
            .and_then(|columns| columns.iter().find(|column| column["name"] == "order_id"))
            .expect("the discovery column is serialized");
        assert_eq!(order_id["data_type"], "INT64", "{order_id}");
        assert_eq!(order_id["description"], "Curated identifier.", "{order_id}");
        assert_eq!(
            order_id["tags"],
            serde_json::json!(["pii", "Data Class 1C", "event-time"]),
            "{order_id}"
        );
        assert_eq!(
            order_id["terms"],
            serde_json::json!(["Order Number (OrderNumber)", "Curated key (CuratedKey)"]),
            "{order_id}"
        );
        let response = listing.json();
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .expect("catalog text is returned");
        for expected in [
            "(INT64)",
            "Curated orders.",
            "Curated identifier.",
            "Class 1C",
            "OrderNumber",
            "Revenue",
        ] {
            assert!(
                text.contains(expected),
                "missing {expected:?} from served catalog text: {text}"
            );
        }
        server.finish_discovery();
    }

    /// The catalog token is sent to a `DataHub` that accepts it and to one that refuses it, and is
    /// found in no reply and no line either process wrote at `trace` (#1398).
    #[cfg(feature = "agent")]
    #[test]
    fn a_datahub_token_is_held_out_of_every_reply_and_log_line_accepted_or_refused() {
        const CANARY: &str = "6b3e91f4a07c25d8e3f1a9c0";
        let case = "datahub-no-echo";
        let data = DataDir::prepared(case);
        std::fs::write(data.token_file(), format!("{CANARY}\n")).expect("the token file is writable");
        let mut answers = happy_path_answers();
        answers.extend(happy_path_answers());
        let leaked = crate::no_echo::bearer_echoed(case, CANARY, answers, |server| settings(server, &data));
        assert!(leaked.is_empty(), "the catalog token was sent back or logged: {leaked:?}");
    }
    #[path = "datahub_owners.rs"]
    mod owner_policy;
}
