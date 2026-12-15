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
