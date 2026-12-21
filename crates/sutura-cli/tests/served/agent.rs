//! The served binary's AGENT-SURFACE cells (the `agent` feature): `/mcp` behind leg 1, refused at
//! boot without it unless the deployment is `single-user`, and two verified callers seeing two
//! different tool lists.
//!
//! Split out of `served.rs` (not a second harness) because the `max-lines` gate keeps a test file
//! under a thousand lines; this module is `#[path = "served/agent.rs"]` from `served.rs`, so it
//! shares the one `harness` module and every fixture the served suite uses, and every test here is
//! `#[cfg(feature = "agent")]` - the default (no-`agent`) build has no `/mcp` at all.

use sutura_config::Environment;
use sutura_dev::issuer::{PublishedKeySet, Token};

use crate::harness::{
    AGENT_LOOPBACK, LOCAL_SOURCE, accepted_by, an_issuer, example_root, files_source, refused_to_start,
    settings_declaring_inbound, settings_over, start_configured, v1, written,
};

#[cfg(all(unix, feature = "agent"))]
#[expect(
    dead_code,
    reason = "this suite only uses the shared stdio client, not its MCP-only fixtures"
)]
#[path = "../mcp/harness.rs"]
mod mcp_harness;

// --------------------------------------------------------------------------- agent surface ---
// Every cell below needs the `agent` feature COMPILED IN, which is why they are cfg-gated: `just
// test` runs --all-features so they run there, and a default-features build has no `/mcp` at all.
// They are the composed-binary half of PR3's hermetic `http::tests` - the mount behind the REAL
// `establish_asked` and leg 1, which a fake layer cannot show.

/// One MCP JSON-RPC body, the shapes the streamable-HTTP transport and the served cells use.
#[cfg(feature = "agent")]
fn initialize(id: i64) -> String {
    serde_json::to_string(&serde_json::json!({
        "jsonrpc": "2.0", "id": id, "method": "initialize",
        "params": {"protocolVersion": "2025-11-25", "capabilities": {},
                   "clientInfo": {"name": "sutura-serve-served", "version": "0.0.0"}}
    }))
    .expect("the initialize body serializes")
}

#[cfg(feature = "agent")]
fn tools_list(id: i64) -> String {
    serde_json::to_string(&serde_json::json!({"jsonrpc": "2.0", "id": id, "method": "tools/list", "params": {}}))
        .expect("the tools/list body serializes")
}

#[cfg(feature = "agent")]
fn tool_names(reply: &crate::harness::Reply) -> Vec<String> {
    reply
        .json()
        .get("result")
        .and_then(|result| result.get("tools"))
        .and_then(serde_json::Value::as_array)
        .unwrap_or_else(|| panic!("a tools/list result carries a `tools` array: {}", reply.body))
        .iter()
        .filter_map(|tool| tool.get("name").and_then(serde_json::Value::as_str).map(String::from))
        .collect()
}

/// A mounted agent surface with no `security.inbound` block on a `multi-user` deployment does not
/// boot, naming the key that turned it on and the key that is missing.
///
/// `NotFitToServe::AgentSurfaceWithoutInboundIdentity`, on the composed binary: `/mcp` answering
/// every caller as the deployment is refused unless the operator declared `single-user`, and #302's
/// limit carries forward - this is its own `served.rs` cell proving exit-without-bind.
#[cfg(feature = "agent")]
#[test]
fn a_multi_user_agent_surface_with_no_inbound_identity_stops_the_process() {
    let settings = crate::harness::deployment(
        &example_root(),
        crate::harness::AGENT_LOOPBACK,
        "  identity: \"multi-user\"\n",
    );
    let said = refused_to_start(Environment::Development, written("agent-no-inbound", &settings), &[]);
    let told = said.join("\n");
    assert!(
        told.contains("server.agent_surface.enabled is true and no security.inbound is declared"),
        "the refusal did not name the mount and the missing declaration:\n{told}"
    );
    assert!(
        !told.contains("\"msg\":\"listening\""),
        "a deployment refused for an inbound-less agent surface opened a listener:\n{told}"
    );
}

/// A `single-user` loopback deployment that declares a TLS terminator in front of it does not boot
/// with no `security.inbound` and no token gate: the terminator is there for callers from beyond
/// this host, so the agent surface counts it as off-host.
///
/// The composed binary's half of `settings::tests::agent_surface`'s terminator cell, one process per
/// terminator.
#[cfg(feature = "agent")]
#[test]
fn a_single_user_loopback_agent_surface_behind_a_declared_tls_terminator_stops_the_process() {
    for terminator in ["sidecar", "ingress"] {
        let security = format!("{}  tls_termination: \"{terminator}\"\n", crate::harness::SINGLE_USER);
        let settings = crate::harness::deployment(&example_root(), crate::harness::AGENT_LOOPBACK, &security);
        let said = refused_to_start(
            Environment::Development,
            written(&format!("agent-tls-{terminator}"), &settings),
            &[],
        );
        let told = said.join("\n");
        assert!(
            told.contains("server.agent_surface.enabled is true and no security.inbound is declared"),
            "{terminator}: the refusal did not name the mount and the missing declaration:\n{told}"
        );
        assert!(
            !told.contains("\"msg\":\"listening\""),
            "{terminator}: a deployment refused for an inbound-less agent surface opened a listener:\n{told}"
        );
    }
}

/// A `single-user` loopback deployment serves `/mcp` with no `security.inbound`, as the deployment:
/// every tool it enables, and no token asked for because none is configured. `run_sql` is one of
/// them only once `tools.run_sql.enabled` turns it on.
///
/// The posture `/v1` already has there. Red on a tree that refused every inbound-less mount.
#[cfg(feature = "agent")]
#[cfg(feature = "duckdb")]
#[test]
fn a_single_user_loopback_agent_surface_with_no_inbound_identity_answers_as_the_deployment() {
    let deployment = crate::harness::deployment(&example_root(), crate::harness::AGENT_LOOPBACK, crate::harness::SINGLE_USER);
    let listed = |case: &str, settings: &str| {
        let served = start_configured(case, settings);
        drop(served.mcp(None, &initialize(1)));
        tool_names(&served.mcp(None, &tools_list(2)))
    };
    assert_eq!(
        listed(
            "agent-single-user",
            &crate::harness::raw_sql_deployment(
                "agent-single-user",
                crate::harness::AGENT_LOOPBACK,
                crate::harness::SINGLE_USER
            )
        ),
        vec![
            String::from("describe_catalog_status"),
            String::from("describe_catalog"),
            String::from("search_catalog"),
            String::from("ask_metric"),
            String::from("run_sql")
        ],
        "a deployment with no inbound identity answers with every tool it enables"
    );
    assert_eq!(
        listed("agent-single-user-run-sql-off", &deployment),
        vec![
            String::from("describe_catalog_status"),
            String::from("describe_catalog"),
            String::from("search_catalog"),
            String::from("ask_metric")
        ],
        "a deployment with no inbound identity offers no run_sql while it is off"
    );
}

/// A build WITH the `agent` feature still serves no `/mcp` unless the deployment set
/// `server.agent_surface.enabled` - the explicit-bool shape, so compiling the feature alone
/// never mounts it.
#[cfg(feature = "agent")]
#[test]
fn a_build_carrying_the_agent_feature_still_does_not_mount_it_without_the_settings_switch() {
    let issuer = an_issuer();
    let published = PublishedKeySet::of(&issuer, "serve-agent-off").expect("the key set publishes");
    let served = start_configured(
        "agent-off",
        &settings_declaring_inbound(&example_root(), &issuer, published.path()),
    );
    // Leg 1 is armed (this deployment declares inbound) but no agent surface is mounted, so
    // `/mcp` is no route at all - a `404`, not the `401` a mounted-but-unguarded route would get.
    let reply = served.mcp(None, &tools_list(1));
    assert_eq!(
        reply.status, 404,
        "the agent feature alone must not mount `/mcp`: {}",
        reply.body
    );
}

/// Two VERIFIED callers over the composed binary see two different tool lists.
///
/// The cell neither PR2 nor PR3 could show with a fake layer: `establish_asked` deriving each
/// request's `Asked` from leg 1's own `VerifiedCaller`, and `AgentSurface::permitted` narrowing
/// that request's tool list accordingly, on a real binary over a real socket. A root that
/// answered every verified caller with `Permitted::every_capability()` reddens the second
/// assertion (the narrow caller would see everything).
#[cfg(feature = "agent")]
#[test]
fn two_verified_callers_over_the_composed_binary_see_two_different_tool_lists() {
    let issuer = an_issuer();
    let published = PublishedKeySet::of(&issuer, "serve-agent-two-callers").expect("the key set publishes");
    let served = start_configured(
        "agent-two-callers",
        &crate::harness::settings_with_agent_surface(&example_root(), &issuer, published.path()),
    );

    let narrow = issuer
        .mint(&Token::for_subject("narrow@example.com").granting(sutura_app::Capability::DescribeCatalog.scope()))
        .expect("the issuer mints a narrow token");
    let broad = issuer
        .mint(&accepted_by("broad@example.com"))
        .expect("the issuer mints an every-token");

    drop(served.mcp(Some(&narrow), &initialize(1)));
    let narrow_tools = tool_names(&served.mcp(Some(&narrow), &tools_list(2)));
    drop(served.mcp(Some(&broad), &initialize(3)));
    let broad_tools = tool_names(&served.mcp(Some(&broad), &tools_list(4)));

    assert_eq!(
        narrow_tools,
        vec![String::from("describe_catalog")],
        "the narrow caller must see only its own grant"
    );
    assert!(
        broad_tools.len() > narrow_tools.len(),
        "the broad caller must see more than the narrow caller: {broad_tools:?}"
    );
}

/// A `multi-user` deployment that leaves `tools.run_sql.enabled` off neither offers nor answers
/// `run_sql` over `/mcp`, for a verified caller that holds `sutura:sql.run` - the switch `/v1`
/// already refuses for that caller as `tool_not_enabled`.
#[cfg(feature = "agent")]
#[test]
fn a_multi_user_agent_route_does_not_offer_or_run_sql_the_deployment_left_off() {
    let issuer = an_issuer();
    let published = PublishedKeySet::of(&issuer, "serve-agent-run-sql-off").expect("the key set publishes");
    let example = example_root();
    let data = example.join("data");
    let security = format!(
        "  identity: \"multi-user\"\n  \
         inbound:\n    mode: \"direct\"\n    resource: \"{}\"\n    \
         authorization_server: \"{}\"\n    key_set_file: \"{}\"\n    algorithms: [\"ES256\"]\n",
        issuer.audience(),
        issuer.issuer(),
        published.path().display(),
    );
    let sources = format!(
        "{}    acknowledged_because: \"every caller reads the example's fixture files as one identity\"\n",
        files_source(LOCAL_SOURCE, &data)
    );
    let settings = format!(
        "{}tools:\n  run_sql:\n    enabled: false\n",
        settings_over(&example.join("catalog"), &data, AGENT_LOOPBACK, &security, &sources)
    );
    let served = start_configured("agent-run-sql-off", &settings);
    let token = issuer
        .mint(&accepted_by("asker@example.com"))
        .expect("the issuer mints an every-scope token");
    let statement = serde_json::json!({ "statement": "select 1" });

    let versioned = served.post(
        &v1(sutura_http::constants::base_paths::RUN_SQL),
        Some(&token),
        &statement.to_string(),
    );
    assert_eq!(versioned.status, 403, "{}", versioned.body);
    assert_eq!(versioned.json()["code"], "tool_not_enabled", "{}", versioned.body);
    assert!(versioned.body.contains("`tools.run_sql.enabled`"), "{}", versioned.body);

    drop(served.mcp(Some(&token), &initialize(1)));
    let tools = tool_names(&served.mcp(Some(&token), &tools_list(2)));
    assert!(
        !tools.iter().any(|name| name == "run_sql"),
        "a deployment that left run_sql off offered it over /mcp: {tools:?}"
    );
    let call = serde_json::json!({
        "jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {"name": "run_sql", "arguments": statement}
    });
    let called = served.mcp(Some(&token), &call.to_string());
    let reply = called.json();
    assert_eq!(reply["error"]["code"], serde_json::json!(-32601), "{}", called.body);
    assert!(reply.get("result").is_none(), "{}", called.body);
    // The scope this caller holds would not help, so the refusal names the switch, as `/v1` does.
    let message = reply["error"]["message"].as_str().unwrap_or_default();
    assert!(message.contains("`tools.run_sql.enabled`"), "{}", called.body);
}

#[cfg(feature = "agent")]
#[test]
fn served_initialize_does_not_publish_the_whole_physical_schema() {
    let issuer = an_issuer();
    let published = PublishedKeySet::of(&issuer, "serve-agent-physical-schema").expect("the key set publishes");
    let settings = format!(
        "{}\nprompt:\n  list_physical_schema: true\n",
        crate::harness::settings_with_agent_surface(&example_root(), &issuer, published.path())
    );
    let served = start_configured("agent-physical-schema", &settings);
    let token = issuer
        .mint(&Token::for_subject("reader@example.com").granting(sutura_app::Capability::DescribeCatalog.scope()))
        .expect("the issuer mints a reader token");
    let initialized = served.mcp(Some(&token), &initialize(1)).json();
    let instructions = initialized["result"]["instructions"].as_str().expect("the prompt is text");
    assert!(!instructions.contains("fct_subscription_monthly"), "{instructions}");

    let call = serde_json::json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": "describe_catalog", "arguments": {}}
    });
    let listing = served.mcp(Some(&token), &call.to_string()).json();
    assert_eq!(listing["result"]["structuredContent"]["models"], serde_json::json!([]));
}

/// One caller, one deployment, two transports: `GET /v1/catalog` and `/mcp`'s `describe_catalog`
/// answer the same `knowledge`.
///
/// The text is equal rather than similar because both transports call one function over the
/// caller's view; this cell is what notices a transport that stops, or one that renders it under a
/// different prose setting or view. It reads the example's glossary, so an empty section on both
/// sides cannot pass.
#[cfg(feature = "agent")]
#[test]
fn a_caller_reads_the_same_knowledge_over_http_as_over_mcp() {
    let issuer = an_issuer();
    let published = PublishedKeySet::of(&issuer, "serve-agent-knowledge-parity").expect("the key set publishes");
    let served = start_configured(
        "agent-knowledge-parity",
        &crate::harness::settings_with_agent_surface(&example_root(), &issuer, published.path()),
    );
    let token = issuer
        .mint(&accepted_by("reader@example.com"))
        .expect("the issuer mints a token");

    let over_http = served.get("/v1/catalog", Some(&token));
    assert_eq!(over_http.status, 200, "{}", over_http.body);
    drop(served.mcp(Some(&token), &initialize(1)));
    let call = serde_json::json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": "describe_catalog", "arguments": {}}
    });
    let over_mcp = served.mcp(Some(&token), &call.to_string());

    let http = over_http.json();
    let mcp = over_mcp.json();
    let http_knowledge = http["knowledge"]
        .as_str()
        .unwrap_or_else(|| panic!("the HTTP catalog carries no knowledge: {}", over_http.body));
    let mcp_knowledge = mcp["result"]["structuredContent"]["knowledge"]
        .as_str()
        .unwrap_or_else(|| panic!("the MCP catalog carries no knowledge: {}", over_mcp.body));
    assert!(
        http_knowledge.contains("monthly recurring revenue"),
        "the glossary did not reach HTTP: {http_knowledge}"
    );
    assert_eq!(http_knowledge, mcp_knowledge, "the two transports read different knowledge");
}

// Add enough long, unanchored metrics to the example to get a real continuation cursor.
#[cfg(all(unix, feature = "agent"))]
fn catalog_large_enough_to_page(case: &str) -> std::path::PathBuf {
    fn copy_catalog(source: &std::path::Path, target: &std::path::Path) {
        std::fs::create_dir_all(target).expect("the fixture directory is writable");
        for entry in std::fs::read_dir(source).expect("the example directory is readable") {
            let entry = entry.expect("an example document is readable");
            let destination = target.join(entry.file_name());
            if entry.file_type().expect("the entry has a type").is_dir() {
                copy_catalog(&entry.path(), &destination);
            } else {
                std::fs::copy(entry.path(), destination).expect("an example document copies");
            }
        }
    }

    let source = example_root().join("catalog");
    let catalog = crate::harness::derived_beside(&crate::harness::config_path(case));
    copy_catalog(&source, &catalog);
    let metric =
        std::fs::read_to_string(source.join("metrics/mean_subscription_mrr.md")).expect("the example metric is readable");
    let template = metric.split("---").nth(1).expect("the example metric has frontmatter");
    let padding = "x".repeat(55);
    for index in 0..900 {
        let name = format!("p{index:04}{padding}");
        let frontmatter = template.replace("name: mean_subscription_mrr", &format!("name: {name}"));
        std::fs::write(
            catalog.join("metrics").join(format!("{name}.md")),
            format!("---{frontmatter}---\nTest metric.\n"),
        )
        .expect("a fixture metric is writable");
    }
    catalog
}

/// Single-user loopback and stdio both see the whole bundle, unlike a scoped bearer caller.
#[cfg(all(unix, feature = "agent"))]
#[test]
fn catalog_names_agree_across_http_served_mcp_and_cli_stdio() {
    let case = "agent-catalog-parity";
    let catalog = catalog_large_enough_to_page(case);
    let data = example_root().join("data");
    let settings = settings_over(
        &catalog,
        &data,
        AGENT_LOOPBACK,
        crate::harness::SINGLE_USER,
        &files_source(LOCAL_SOURCE, &data),
    );
    let served = start_configured(case, &settings);
    let mut stdio = mcp_harness::spawn_configured(&crate::harness::config_path(case));
    drop(stdio.initialize());
    drop(served.mcp(None, &initialize(1)));

    let mut compare = |query: &str, args: serde_json::Value| {
        let over_http = served.get(&format!("/v1/catalog?{query}"), None);
        assert_eq!(over_http.status, 200, "{}", over_http.body);
        let http = over_http.json();
        let over_mcp = served.mcp(
            None,
            &serde_json::json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {"name": "describe_catalog", "arguments": args}
            })
            .to_string(),
        );
        let mcp = over_mcp.json();
        let cli = stdio.call(sutura_app::Capability::DescribeCatalog, &args);
        assert!(http["model_names"].is_array(), "HTTP omitted model names for {query}: {http}");
        assert_eq!(http, mcp["result"]["structuredContent"], "served MCP disagrees for {query}");
        assert_eq!(http, cli["structuredContent"], "CLI stdio disagrees for {query}");
        http
    };

    let first = compare("names=true", serde_json::json!({"names": true}));
    let cursor = first["next"].as_str().expect("the fixture exceeds one page");
    assert!(
        first["model_names"].as_array().is_some_and(|models| !models.is_empty()),
        "the first page includes model names"
    );
    let second = compare(
        &format!("names=true&after={cursor}"),
        serde_json::json!({"names": true, "after": cursor}),
    );
    assert!(second.get("next").is_none(), "the fixture occupies two pages");
    drop(compare(
        "names=true&model_prefix=daily&after=model:customers",
        serde_json::json!({"names": true, "model_prefix": "daily", "after": "model:customers"}),
    ));
    assert!(stdio.close().success(), "the CLI stdio process did not exit cleanly");
}

/// `telekom/sutura#2081`'s own regression, over `GET /v1/catalog`: the up-front omission reserve
/// in `sutura_app::catalog_budget` must be sized from the catalog's ACTUAL candidates, not a
/// worst-case guess, or an example-sized catalog - nowhere near the shared bound - loses metrics it
/// never needed to shed. `CatalogBody` carries no physical schema at all (`docs/agent-prompt.md`),
/// so there is no model pool to check here the way [`super::settings`]'s MCP twin
/// `an_example_sized_catalog_omits_nothing_and_stays_under_the_shared_bound` does.
///
/// A local `BOUND` rather than `sutura_app::catalog_budget::MAX_CATALOG_LISTING_BYTES` itself: this
/// file is kept at HEAD by the causality base run, and that constant did not exist before
/// `telekom/sutura#2081`'s second ask - naming it here would fail the base build of every other
/// test in this file, not just this one. `BOUND` also makes this a `Claim-Cell`: main's own
/// omission reserve already leaves this catalog untouched, so this test is green against base too,
/// and is declared as such (see `devco/claim-mutations/`). The killing mutation inflates
/// `omission_reserve` to `MAX_CATALOG_LISTING_BYTES` itself, which zeroes the metrics pool's
/// `remaining` budget (`MAX_CATALOG_LISTING_BYTES.saturating_sub(fixed_cost).saturating_sub(reserve)`
/// saturates to 0 regardless of `fixed_cost`) - `CatalogBody` has only this one pool, no models pool
/// to also drain the way `sutura-mcp`'s twin test does, so a mutation sized to starve ONE pool
/// still had room to spare here under the old (half-sized) reserve; this one leaves none, so 10 of
/// the example's 11 metrics are omitted and `omitted_metrics` is non-empty.
#[cfg(feature = "agent")]
#[test]
fn an_example_sized_catalog_omits_nothing_over_http_and_stays_under_the_shared_bound() {
    /// Mirrors `sutura_app::catalog_budget::MAX_CATALOG_LISTING_BYTES`, which this file cannot name
    /// without breaking the base build (see the doc comment above).
    const BOUND: usize = 128 * 1024;
    /// `examples/single-player/catalog/metrics/` holds exactly this many metric definitions.
    const EXAMPLE_METRIC_COUNT: usize = 11;

    let issuer = an_issuer();
    let published = PublishedKeySet::of(&issuer, "serve-agent-catalog-budget").expect("the key set publishes");
    let served = start_configured(
        "agent-catalog-budget",
        &crate::harness::settings_with_agent_surface(&example_root(), &issuer, published.path()),
    );
    let token = issuer
        .mint(&accepted_by("reader@example.com"))
        .expect("the issuer mints a token");

    let over_http = served.get("/v1/catalog", Some(&token));
    assert_eq!(over_http.status, 200, "{}", over_http.body);
    let body = over_http.json();
    assert!(body["omitted_metrics"].as_array().is_none_or(Vec::is_empty), "{body}");
    let metrics = body["metrics"].as_array().expect("metrics is a list");
    assert_eq!(metrics.len(), EXAMPLE_METRIC_COUNT, "{body}");
    assert!(
        over_http.body.len() <= BOUND,
        "the example catalog body overshot the shared bound ({} bytes)",
        over_http.body.len()
    );
}

/// `/mcp` reads no more of a body than `server.max_body_bytes`, the bound `/v1` reads under: the
/// same over-cap body is a `413` on both, and the same message under the cap is answered.
#[cfg(feature = "agent")]
#[test]
fn the_agent_route_reads_no_more_body_than_the_versioned_surface() {
    let issuer = an_issuer();
    let published = PublishedKeySet::of(&issuer, "serve-agent-body-cap").expect("the key set publishes");
    let served = start_configured(
        "agent-body-cap",
        &crate::harness::settings_with_agent_surface(&example_root(), &issuer, published.path()),
    );
    let token = issuer
        .mint(&accepted_by("asker@example.com"))
        .expect("the issuer mints a token");
    let padded = |bytes: usize| {
        serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/list",
            "params": {"_meta": {"padding": "x".repeat(bytes)}}
        })
        .to_string()
    };
    // The default `server.max_body_bytes` is 65536.
    let over = padded(70 * 1024);
    let versioned = served.post("/v1/query", Some(&token), &over);
    assert_eq!(versioned.status, 413, "{}", versioned.body);
    let agent = served.mcp(Some(&token), &over);
    assert_eq!(agent.status, 413, "{}", agent.body);
    let under = served.mcp(Some(&token), &padded(1024));
    assert_eq!(under.status, 200, "{}", under.body);
    assert!(!tool_names(&under).is_empty(), "{}", under.body);
}

/// Behind the real transport, `/mcp` and `/v1` answer the same hosts: the host of the deployment's
/// own resource identifier is accepted on both, and a name nothing declared is a `403` on both.
#[cfg(feature = "agent")]
#[test]
fn the_agent_route_answers_the_same_hosts_as_the_versioned_surface() {
    let issuer = an_issuer();
    let published = PublishedKeySet::of(&issuer, "serve-agent-host").expect("the key set publishes");
    let served = start_configured(
        "agent-host",
        &crate::harness::settings_with_agent_surface(&example_root(), &issuer, published.path()),
    );
    let token = issuer
        .mint(&accepted_by("asker@example.com"))
        .expect("the issuer mints a token");
    for host in ["sutura.example.com", "Sutura.Example.com:443"] {
        let versioned = served.get_as_host(host, "/v1/catalog", Some(&token));
        assert_eq!(versioned.status, 200, "/v1/catalog with Host {host}: {}", versioned.body);
        let agent = served.mcp_as_host(host, Some(&token), &tools_list(1));
        assert_eq!(agent.status, 200, "/mcp with Host {host}: {}", agent.body);
    }
    let versioned = served.get_as_host("undeclared.example.com", "/v1/catalog", Some(&token));
    assert_eq!(versioned.status, 403, "{}", versioned.body);
    let agent = served.mcp_as_host("undeclared.example.com", Some(&token), &tools_list(1));
    assert_eq!(agent.status, 403, "{}", agent.body);
}

#[cfg(feature = "agent")]
#[test]
fn a_catalog_search_returns_identical_json_over_http_and_mcp() {
    let settings = crate::harness::deployment(&example_root(), crate::harness::AGENT_LOOPBACK, crate::harness::SINGLE_USER);
    let served = start_configured("search-surface-parity", &settings);
    let args = serde_json::json!({"limit": 10});
    let over_http = served.post("/v1/catalog/search", None, &args.to_string());
    assert_eq!(over_http.status, 200, "{}", over_http.body);
    drop(served.mcp(None, &initialize(1)));
    let call = serde_json::json!({
        "jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": "search_catalog", "arguments": args}
    });
    let over_mcp = served.mcp(None, &call.to_string());
    let response = over_mcp.json();
    let text = response["result"]["content"][0]["text"].as_str().expect("search result text");
    assert_eq!(over_http.body, text);
    assert!(over_http.json()["hits"].as_array().is_some_and(|hits| !hits.is_empty()));

    for (query, expected_hit) in [("subscriptions", true), ("ubscription", false)] {
        let args = serde_json::json!({"query": query, "limit": 10});
        let http = served.post("/v1/catalog/search", None, &args.to_string());
        assert_eq!(http.status, 200, "{}", http.body);
        let call = serde_json::json!({
            "jsonrpc": "2.0", "id": 6, "method": "tools/call",
            "params": {"name": "search_catalog", "arguments": args}
        });
        let mcp = served.mcp(None, &call.to_string()).json();
        let text = mcp["result"]["content"][0]["text"].as_str().expect("search result text");
        assert_eq!(http.body, text);
        let page = http.json();
        let hits = page["hits"].as_array().expect("hits");
        if expected_hit {
            assert!(
                hits.iter()
                    .any(|hit| hit["hit"]["name"] == "subscriptions" && hit["hit"]["score"].is_number())
            );
        } else {
            assert_eq!(hits.len(), 0, "{page}");
        }
    }

    let first = served
        .post("/v1/catalog/search", None, &serde_json::json!({"limit": 1}).to_string())
        .json();
    let after = first["after"].as_str().expect("continuation");
    let call = serde_json::json!({
        "jsonrpc": "2.0", "id": 4, "method": "tools/call",
        "params": {"name": "search_catalog", "arguments": {"limit": 1, "after": after}}
    });
    let continued = served.mcp(None, &call.to_string()).json();
    assert!(continued["result"]["content"][0]["text"].as_str().is_some(), "{continued}");
    let changed = serde_json::json!({
        "jsonrpc": "2.0", "id": 5, "method": "tools/call",
        "params": {"name": "search_catalog", "arguments": {"limit": 1, "after": after, "catalogs": ["unknown"]}}
    });
    let rejected = served.mcp(None, &changed.to_string()).json();
    assert_eq!(rejected["error"]["code"], -32602, "{rejected}");

    let invalid = serde_json::json!({"after": "invalid"});
    let rejected = served.post("/v1/catalog/search", None, &invalid.to_string());
    assert_eq!(rejected.status, 400, "{}", rejected.body);
    let call = serde_json::json!({
        "jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {"name": "search_catalog", "arguments": invalid}
    });
    let rejected = served.mcp(None, &call.to_string()).json();
    assert_eq!(rejected["error"]["code"], -32602, "{rejected}");
}
