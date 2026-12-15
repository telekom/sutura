//! The composition root's refusals for an `entropy` entry, each through a real `Settings::load` and a
//! real secret file, since the keys named in a refusal are what an operator reads.

use std::path::{Path, PathBuf};

use sutura_config::{Environment, Settings, Sources};

const SOURCES: &str = "security:\n  identity: single-user\n  single_user_because: a composition-root test\n\
    sources:\n  analytics:\n    kind: duckdb\n    database_file: /srv/sutura/warehouse.duckdb\n    \
    posture: shared-service-user\n  files:\n    kind: files\n    data_dir: /srv/data\n    \
    posture: shared-service-user\n  pg:\n    kind: postgres\n    posture: shared-service-user\n    \
    acknowledged_because: one service role reaching the database for everybody who asks\n    \
    unix_socket: /tmp/sutura-pg\n    port: 5432\n    database: sutura\n    user: sutura\n    \
    password_file: /etc/sutura/pg-password\n    transport_mode: plaintext\n";

/// A scratch directory of this test's own, cleared on the way in.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sutura-cli-entropy-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).expect("a scratch directory is creatable");
    dir
}

fn secret(dir: &Path, file: &str, content: &str) -> PathBuf {
    let path = dir.join(file);
    std::fs::write(&path, content).expect("a secret file is writable");
    path
}

/// An entry with every key a startup needs but the ones `tweak` replaces: `auth` is the sign-in
/// block, `audience` its audience line, `binding` one `match:` body and its source.
struct Entry<'a> {
    auth: String,
    audience: &'a str,
    binding: &'a str,
}

impl Entry<'_> {
    fn overlay(&self) -> String {
        format!(
            "{SOURCES}catalogs:\n  - name: marketplace\n    kind: entropy\n    version: market-1\n    \
             endpoint: https://marketplace.example.com\n    metric_property: sutura_metrics\n{}{}    bindings:\n      - match:\n{}",
            self.audience, self.auth, self.binding
        )
    }

    fn settings(&self) -> Settings {
        Settings::load(&Sources::defaults(Environment::Development).with_overlay(self.overlay()))
            .expect("the settings tree is well-formed; the refusal is the composition root's")
    }

    fn open(&self) -> Result<sutura_catalog_entropy::catalog::EntropyCatalog, String> {
        let settings = self.settings();
        let entry = settings.catalogs().each().next().expect("one catalog");
        super::open(entry, None)
    }
}

fn api_key(path: &Path) -> String {
    format!("    api_key_file: {}\n", path.display())
}

const OPEN: &str = "    audience: open\n";
const PG: &str = "          type: postgres\n          host: db.example.com\n          database: sutura\n        source: pg\n";

fn refusal(entry: &Entry<'_>) -> String {
    entry.open().expect_err("the entry does not start")
}

/// `postgresql` is the ODCS spelling and `postgres` the source kind's: the binding's type is
/// normalised once, so a contract's `postgresql` server binds a `postgres` source.
#[test]
fn a_postgresql_server_binds_a_postgres_source() {
    let dir = scratch("postgresql");
    let key = secret(&dir, "key", "fixture-key\n");
    let binding = "          type: postgresql\n          host: db.example.com\n          database: sutura\n        source: pg\n";
    let opened = Entry {
        auth: api_key(&key),
        audience: OPEN,
        binding,
    }
    .open();
    drop(std::fs::remove_dir_all(&dir));
    let catalog = opened.expect("a postgresql type names a postgres source");
    let held = format!("{catalog:?}");
    assert!(
        held.contains("Postgres") && held.contains(r#"declared_kind: "postgresql""#),
        "{held}"
    );
}

#[test]
fn an_entropy_catalog_without_an_audience_does_not_start() {
    let dir = scratch("no-audience");
    let key = secret(&dir, "key", "fixture-key\n");
    let refused = refusal(&Entry {
        auth: api_key(&key),
        audience: "",
        binding: PG,
    });
    drop(std::fs::remove_dir_all(&dir));
    assert!(refused.contains("catalogs.marketplace.audience is required"), "{refused}");
}

#[test]
fn a_binding_type_unlike_its_source_kind_does_not_start() {
    let dir = scratch("unlike");
    let key = secret(&dir, "key", "fixture-key\n");
    let refused = refusal(&Entry {
        auth: api_key(&key),
        audience: OPEN,
        binding: "          type: postgres\n          host: db.example.com\n        source: analytics\n",
    });
    drop(std::fs::remove_dir_all(&dir));
    assert!(
        refused.contains(r#"server type "postgres" does not match source analytics (duckdb)"#),
        "{refused}"
    );
}

#[test]
fn a_queryable_kind_entropy_cannot_read_does_not_start() {
    let dir = scratch("unqueryable");
    let key = secret(&dir, "key", "fixture-key\n");
    let refused = refusal(&Entry {
        auth: api_key(&key),
        audience: OPEN,
        binding: "          type: files\n          path: /srv/data\n        source: files\n",
    });
    drop(std::fs::remove_dir_all(&dir));
    assert!(refused.contains(r#"Entropy cannot query server type "files""#), "{refused}");
}

#[test]
fn a_postgres_binding_off_the_source_database_does_not_start() {
    let dir = scratch("off-database");
    let key = secret(&dir, "key", "fixture-key\n");
    let refused = refusal(&Entry {
        auth: api_key(&key),
        audience: OPEN,
        binding: "          type: postgres\n          host: db.example.com\n          database: other\n        source: pg\n",
    });
    drop(std::fs::remove_dir_all(&dir));
    assert!(
        refused.contains("a PostgreSQL binding must match its source's configured database"),
        "{refused}"
    );
}

#[test]
fn oidc_endpoint_scope_and_client_id_refusals_name_their_key() {
    let dir = scratch("oidc");
    let client_secret = secret(&dir, "client-secret", "fixture-secret\n");
    let oidc = |endpoint: &str, client_id: &str, scope: &str| Entry {
        auth: format!(
            "    oidc:\n      token_endpoint: {endpoint}\n      client_id: {client_id}\n      client_secret_file: {}\n      scope: '{scope}'\n",
            client_secret.display()
        ),
        audience: OPEN,
        binding: PG,
    };
    let sound = ("https://login.example.com/token", "sutura", "catalog.read");
    let cases = [
        (
            "catalogs.marketplace.oidc.token_endpoint",
            oidc("http://login.example.com/token", sound.1, sound.2),
        ),
        ("catalogs.marketplace.oidc.scope", oidc(sound.0, sound.1, "bad\"scope")),
        ("catalogs.marketplace.oidc.client_id", oidc(sound.0, "two words", sound.2)),
    ];
    let refusals: Vec<_> = cases.iter().map(|(key, entry)| (key, refusal(entry))).collect();
    oidc(sound.0, sound.1, sound.2)
        .open()
        .expect("the same entry with sound values starts");
    drop(std::fs::remove_dir_all(&dir));
    for (key, refused) in refusals {
        assert!(refused.contains(key), "{key}: {refused}");
    }
}

#[test]
fn an_api_key_with_a_space_does_not_start() {
    let dir = scratch("spaced-key");
    let key = secret(&dir, "key", "two words\n");
    let refused = refusal(&Entry {
        auth: api_key(&key),
        audience: OPEN,
        binding: PG,
    });
    drop(std::fs::remove_dir_all(&dir));
    assert!(refused.contains("catalogs.marketplace.api_key_file"), "{refused}");
    assert!(!refused.contains("two words"), "the key is not quoted back: {refused}");
}

#[test]
fn semantic_models_true_reaches_the_reader_through_the_composition_root() {
    let dir = scratch("semantic");
    let key = secret(&dir, "key", "fixture-key\n");
    let read = |extra: &str| {
        let entry = Entry {
            auth: format!("{}{extra}", api_key(&key)),
            audience: OPEN,
            binding: PG,
        };
        format!("{:?}", entry.open().expect("the entry starts"))
    };
    let on = read("    semantic_models: true\n");
    let off = read("");
    drop(std::fs::remove_dir_all(&dir));
    assert!(on.contains("semantic_models: true"), "{on}");
    assert!(off.contains("semantic_models: false"), "{off}");
}

#[test]
fn semantic_concepts_true_reaches_the_reader_through_the_composition_root() {
    let dir = scratch("concepts");
    let key = secret(&dir, "key", "fixture-key\n");
    let read = |extra: &str| {
        let entry = Entry {
            auth: format!("{}{extra}", api_key(&key)),
            audience: OPEN,
            binding: PG,
        };
        format!("{:?}", entry.open().expect("the entry starts"))
    };
    let on = read("    semantic_concepts: true\n    concept_link_base: https://marketplace.example.com/acme/semantics/\n");
    let off = read("");
    drop(std::fs::remove_dir_all(&dir));
    assert!(
        on.contains(r#"semantic_concepts: Some(ConceptLinkBase("https://marketplace.example.com/acme/semantics/"))"#),
        "{on}"
    );
    assert!(off.contains("semantic_concepts: None"), "{off}");
}
