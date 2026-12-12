#![forbid(unsafe_code)]
#![expect(
    clippy::disallowed_methods,
    reason = "a test dials the driver directly to observe the driver itself; test code does not ship"
)]
//! The live Oracle documentation-schema reader against the compose `oracle` tier.
//!
//! `tests/provisioned.rs`'s twin for `crate::oracle_reader`: a fixture `columns` table in the tier
//! user's own schema describes a SEPARATELY DECLARED source alias, and an `RdbmsCatalog` over an
//! `OracleReader` is loaded through the driver's cursor, the reader's transaction and the driver's
//! `NUMBER` conversion - the read path the reader's unit cells cannot reach without a server.
//!
//! # Where this runs, and what it means when it does not
//!
//! Compose only, like `sutura-exec-oracle/tests/acceptance.rs`: `just oracle-acceptance` (by hand)
//! and `nix run .#oracle-acceptance` (the `oracle-tier` CI job) start the tier and run these
//! `#[ignore]`d cells, with `SUTURA_DEV_REQUIRE_TIER` set so an absent tier fails rather than
//! skips. A nix check has no docker socket, so a green `just validate` says nothing here. Every
//! session is TCPS, verified against the tier's own certificate authority, which the task exports
//! as `SUTURA_ORACLE_TIER_CA`.
//!
//! # What is NOT here
//!
//! No read-only probe: `SET TRANSACTION READ ONLY` stays unobserved, as the reader's header says.
//! One fixture user per tier, so two runs against the same tier race on the `columns` table.

// `#[cfg(test)]` for the reason `sutura-exec-postgres/tests/conformance.rs` gives: clippy honours
// `allow-expect-in-tests` only under a literal `#[cfg(test)]` ancestor.
#[cfg(test)]
mod oracle_provisioned {
    use std::collections::BTreeSet;
    use std::num::NonZeroU64;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use sutura_catalog_rdbms::descriptions::{MappedDescriptions, MappedKeySource, MappedPredicate, MappedTable, MappedVia};
    use sutura_catalog_rdbms::oracle_reader::{OracleLogin, OracleReader};
    use sutura_catalog_rdbms::postgres_reader::RowPredicate;
    use sutura_catalog_rdbms::{DictionaryReader as _, RdbmsCatalog, RdbmsError};
    use sutura_dev::provisioned;
    use sutura_domain::identity::Secret;
    use sutura_domain::model::{ColumnName, ModelName, QualifiedTable, SourceName};
    use sutura_domain::pinned::{DefinitionVersion, SemanticCatalog as _};

    /// The tier's pluggable database, the one `sutura-exec-oracle`'s acceptance cell dials.
    const SERVICE_NAME: &str = "FREEPDB1";

    /// The declared environment key the fixture rows carry.
    const ENVIRONMENT: &str = "test";

    /// The provisioned endpoint, the fixture user and the tier's certificate authority the
    /// acceptance task exports.
    struct Tier {
        host: String,
        port: u16,
        user: String,
        password: String,
        anchors: String,
    }

    impl Tier {
        fn here() -> Self {
            let endpoint = provisioned::here(Path::new(env!("CARGO_MANIFEST_DIR")), "oracle")
                .endpoint()
                .cloned()
                .expect("the named acceptance task requires an Oracle endpoint");
            Self {
                host: endpoint.host().to_owned(),
                port: endpoint.port(),
                user: std::env::var("SUTURA_DEV_USER").expect("the acceptance task sets SUTURA_DEV_USER"),
                password: std::env::var("SUTURA_DEV_PASSWORD").expect("the acceptance task sets SUTURA_DEV_PASSWORD"),
                anchors: std::fs::read_to_string(
                    std::env::var("SUTURA_ORACLE_TIER_CA").expect("the acceptance task sets SUTURA_ORACLE_TIER_CA"),
                )
                .expect("the tier's certificate authority is readable"),
            }
        }

        fn connect(&self) -> oracledb::Connection {
            let config = oracledb::Config::default()
                .set_connect_string(&format!("tcps://{}:{}/{SERVICE_NAME}", self.host, self.port))
                .expect("the discovered endpoint is an Oracle connect string")
                .set_trust_anchors_pem(&self.anchors)
                .expect("the tier's certificate authority is an anchor")
                .set_credentials(&self.user, &self.password);
            oracledb::connect(config).expect("the provisioned Oracle accepts the fixture credential")
        }

        /// A reader logged in as the fixture user over `schema`, which the reader folds to upper case.
        fn reader(&self, schema: &str, row_cap: Option<NonZeroU64>, byte_cap: Option<NonZeroU64>) -> OracleReader {
            self.reader_anchored(self.anchors.clone(), schema, row_cap, byte_cap)
        }

        /// [`Self::reader`], verifying the listener against `anchors` instead of the tier's own.
        fn reader_anchored(
            &self,
            anchors: String,
            schema: &str,
            row_cap: Option<NonZeroU64>,
            byte_cap: Option<NonZeroU64>,
        ) -> OracleReader {
            let login = OracleLogin::new(
                self.host.clone(),
                self.port,
                String::from(SERVICE_NAME),
                self.user.clone(),
                Secret::new(self.password.clone()),
            )
            .verified(anchors);
            OracleReader::new(
                login,
                schema,
                String::from(ENVIRONMENT),
                RowPredicate::None,
                row_cap,
                byte_cap,
            )
            .expect("the fixture reader settings parse")
        }

        fn reader_with_predicate(&self, schema: &str, predicate: RowPredicate) -> OracleReader {
            let login = OracleLogin::new(
                self.host.clone(),
                self.port,
                String::from(SERVICE_NAME),
                self.user.clone(),
                Secret::new(self.password.clone()),
            )
            .verified(self.anchors.clone());
            OracleReader::new(login, schema, String::from(ENVIRONMENT), predicate, None, None)
                .expect("the fixture reader settings parse")
        }

        /// Waits, bounded, until a read-only transaction can read every one of `tables`: for a short
        /// window after each is created, dropped and recreated, or altered, Oracle refuses that
        /// snapshot with `ORA-01466`, as it would the reader's own - and `read_dictionary` opens one
        /// such transaction and reads every table named in it, so one table settling says nothing
        /// about another read moments later in the same transaction. A fresh session per probe,
        /// because the driver drops one that hit the error. One shared 60s deadline covers the whole
        /// list. An error that is not `ORA-01466` fails immediately as itself, never folded into the
        /// eventual timeout.
        fn await_read_only_snapshot(&self, tables: &[&str]) {
            let deadline = Instant::now() + Duration::from_secs(60);
            for table in tables {
                loop {
                    let probe = self.connect();
                    probe
                        .execute("SET TRANSACTION READ ONLY", &[])
                        .expect("the probe transaction starts");
                    match probe.query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), &[]) {
                        Ok(_) => break,
                        Err(cause) if !cause.to_string().contains("ORA-01466") => {
                            panic!("{table}: the probe read failed with an error that is not ORA-01466: {cause}")
                        }
                        Err(_cause) if Instant::now() < deadline => {
                            std::thread::sleep(Duration::from_millis(100));
                        }
                        Err(cause) => {
                            panic!("{table} never became readable under a read-only snapshot within 60s: {cause}")
                        }
                    }
                }
            }
        }
    }

    /// Replaces the user's own `COLUMNS` table: `public.orders` bound to the model `orders`, with
    /// `order_id` as its key, `amount`, a soft-deleted `archived` row and a row of another
    /// environment. Committed, because the reader reads in a session of its own.
    fn install_fixture(connection: &oracledb::Connection) {
        if let Err(cause) = connection.execute("DROP TABLE \"COLUMNS\" PURGE", &[]) {
            assert!(
                cause.to_string().contains("ORA-00942"),
                "the previous fixture did not drop: {cause}"
            );
        }
        connection
            .execute(
                "CREATE TABLE \"COLUMNS\" (environment VARCHAR2(64) NOT NULL, catalog_name VARCHAR2(64), \
                 schema_name VARCHAR2(64) NOT NULL, table_name VARCHAR2(64) NOT NULL, \
                 model_name VARCHAR2(64) NOT NULL, table_description VARCHAR2(256), \
                 column_name VARCHAR2(64) NOT NULL, column_ordinal NUMBER(10) NOT NULL, \
                 column_type VARCHAR2(64), column_description VARCHAR2(256), \
                 is_primary_key NUMBER(1), is_deleted NUMBER(1) NOT NULL)",
                &[],
            )
            .expect("the fixture table creates");
        for (environment, column, ordinal, key, deleted) in [
            (ENVIRONMENT, "order_id", 1, 1, 0),
            (ENVIRONMENT, "amount", 2, 0, 0),
            (ENVIRONMENT, "archived", 3, 0, 1),
            ("prod", "prod_only", 4, 0, 0),
        ] {
            let statement = format!(
                "INSERT INTO \"COLUMNS\" (environment, schema_name, table_name, model_name, table_description, \
                 column_name, column_ordinal, column_type, is_primary_key, is_deleted) \
                 VALUES ('{environment}', 'public', 'orders', 'orders', 'Customer orders.', \
                 '{column}', {ordinal}, 'NUMBER', {key}, {deleted})"
            );
            connection.execute(&statement, &[]).expect("a fixture row inserts");
        }
        connection.commit().expect("the fixture commits");
    }

    #[test]
    #[ignore = "requires just oracle-acceptance"]
    fn a_live_oracle_dictionary_binds_models_to_the_declared_source_alias() {
        let tier = Tier::here();
        let setup = tier.connect();
        install_fixture(&setup);
        tier.await_read_only_snapshot(&["COLUMNS"]);

        let catalog_name = SourceName::parse("dictionary").expect("catalog name parses");
        let source_alias = SourceName::parse("warehouse").expect("source alias parses");
        let version = DefinitionVersion::parse("dict-1").expect("version parses");
        let reader = tier.reader(&tier.user, NonZeroU64::new(1000), NonZeroU64::new(1 << 20));
        let catalog = RdbmsCatalog::new(catalog_name.clone(), version, reader).with_source_alias(source_alias.clone());

        let pinned = catalog.load().expect("the live Oracle dictionary loads");
        let orders = pinned
            .definitions()
            .model(&ModelName::parse("orders").expect("model name parses"))
            .expect("the fixture has orders");
        assert_eq!(orders.source(), Some(&source_alias), "models bind to the declared alias");
        let column = |name: &str| ColumnName::parse(name).expect("fixture column name parses");
        assert!(orders.column(&column("amount")).is_some(), "a live row becomes a column");
        assert!(orders.column(&column("archived")).is_none(), "`is_deleted = 1` is not read");
        assert_eq!(
            orders.primary_key(),
            &BTreeSet::from([column("order_id")]),
            "`NUMBER(1)` key evidence decodes"
        );
        assert!(
            pinned.manifest().get(&catalog_name).is_some(),
            "the manifest is under the catalog"
        );
        assert!(
            pinned.manifest().get(&source_alias).is_none(),
            "the alias contributes nothing"
        );

        // Two live rows: a one-row cap refuses at the second row, a one-byte cap at the first.
        for (row_cap, byte_cap, unit) in [(1, 1 << 20, "rows"), (1000, 1, "bytes")] {
            let capped = tier.reader(&tier.user, NonZeroU64::new(row_cap), NonZeroU64::new(byte_cap));
            assert_eq!(
                capped.read_dictionary().expect_err("the declared cap refuses").to_string(),
                format!("reading the dictionary failed: the dictionary stream reached the declared maximum of 1 {unit}"),
            );
        }

        setup
            .execute(
                "UPDATE \"COLUMNS\" SET is_primary_key = NULL WHERE column_name = 'amount'",
                &[],
            )
            .expect("the key evidence clears");
        setup.commit().expect("the cleared evidence commits");
        assert_eq!(
            catalog.load().expect_err("a NULL flag is no evidence").to_string(),
            "reading the dictionary failed: a documentation row carried no primary-key evidence",
        );
    }

    #[test]
    #[ignore = "requires just oracle-acceptance"]
    fn a_live_oracle_reader_refuses_a_typo_of_an_extra_documentation_column() {
        let tier = Tier::here();
        let setup = tier.connect();
        install_fixture(&setup);
        setup
            .execute("ALTER TABLE \"COLUMNS\" ADD (retired_at TIMESTAMP)", &[])
            .expect("the fixture adds a source column outside the dictionary row shape");
        setup.commit().expect("the fixture alteration commits");
        tier.await_read_only_snapshot(&["COLUMNS"]);

        let error = tier
            // Oracle folds this unquoted owner name back to the physical ALL_TAB_COLUMNS owner.
            .reader_with_predicate(
                &tier.user.to_ascii_lowercase(),
                RowPredicate::IsNotNull(String::from("retired_at_typo")),
            )
            .read_dictionary()
            .expect_err("the configured predicate column is absent from the physical COLUMNS table");
        assert_eq!(
            error.to_string(),
            format!(
                "documentation view {}.columns has no column retired_at_typo named by the live-row predicate",
                tier.user.to_ascii_lowercase()
            ),
        );
    }

    #[test]
    #[ignore = "requires just oracle-acceptance"]
    fn a_live_oracle_description_mapping_checks_join_columns_on_their_physical_owner() {
        let tier = Tier::here();
        let setup = tier.connect();
        let physical_owner = tier.user.to_ascii_uppercase();
        for table in ["COLUMN_DOCS", "OBJECT_DOCS"] {
            if let Err(cause) = setup.execute(&format!("DROP TABLE \"{table}\" PURGE"), &[]) {
                assert!(cause.to_string().contains("ORA-00942"), "{cause}");
            }
        }
        setup
            .execute(
                "CREATE TABLE \"COLUMN_DOCS\" (catalog_key VARCHAR2(64), field_name VARCHAR2(64), \
                 prose VARCHAR2(256), object_id VARCHAR2(64), main_live NUMBER(1))",
                &[],
            )
            .expect("the mapped main table creates");
        setup
            .execute(
                "CREATE TABLE \"OBJECT_DOCS\" (id VARCHAR2(64), schema_name VARCHAR2(64), \
                 table_name VARCHAR2(64), via_live NUMBER(1))",
                &[],
            )
            .expect("the mapped parent table creates");
        tier.await_read_only_snapshot(&["COLUMN_DOCS", "OBJECT_DOCS"]);

        let col = |name: &str| ColumnName::parse(name).expect("mapping column parses");
        let table = |name: &str| QualifiedTable::parse(format!("{physical_owner}.{name}")).expect("mapping table path parses");
        let mapping = MappedDescriptions::new(
            table("COLUMN_DOCS"),
            Some(col("CATALOG_KEY")),
            MappedKeySource::Via(MappedVia::new(
                table("OBJECT_DOCS"),
                vec![(col("OBJECT_ID"), col("missing_id"))],
                col("SCHEMA_NAME"),
                col("TABLE_NAME"),
            )),
            col("FIELD_NAME"),
            col("PROSE"),
            vec![
                MappedPredicate::new(MappedTable::Main, RowPredicate::IsNotNull(String::from("MAIN_LIVE"))),
                MappedPredicate::new(MappedTable::Via, RowPredicate::IsNotNull(String::from("VIA_LIVE"))),
            ],
        );
        let error = tier
            .reader(&tier.user, None, None)
            .with_description_mapping(mapping, None, None)
            .expect("the mapping identifiers and bounds are valid")
            .read_dictionary()
            .expect_err("the parent table has no case-sensitive missing_id column");
        assert_eq!(
            error.to_string(),
            format!("description source table {physical_owner}.OBJECT_DOCS has no column missing_id named by its mapping"),
        );
    }

    /// A self-signed authority the tier never saw; its key was discarded when it was made.
    const STRANGER_CA: &str = "\
-----BEGIN CERTIFICATE-----
MIIBRTCB7KADAgECAgkA2NTm5+12gREwCgYIKoZIzj0EAwIwHTEbMBkGA1UEAwwS
c3V0dXJhLXN0cmFuZ2VyLWNhMCAXDTI2MTAxNDE0NTU1MloYDzIxMjYwOTIwMTQ1
NTUyWjAdMRswGQYDVQQDDBJzdXR1cmEtc3RyYW5nZXItY2EwWTATBgcqhkjOPQIB
BggqhkjOPQMBBwNCAAQXLzSXb8DG93B1pWvhF7xneThJzueK5DiCzvW+/oTxDmwE
arLuMsZct+MCZKdv6RpGa4OAShwU3WjeJ29RiV23oxMwETAPBgNVHRMBAf8EBTAD
AQH/MAoGCCqGSM49BAMCA0gAMEUCIQDVByH8k0aI1g2tTRSubS2UnrQu1Bl5yGgI
JEcF0XIa1gIgE3M4ixRwgpQcNQDe5W2BUZWG+7HGdQFw5Mz/20QHKgU=
-----END CERTIFICATE-----
";

    /// **The tier's dictionary is read over TCPS, verified against the tier's authority and no
    /// other.** Under `SUTURA_ORACLE_TIER_CA` the server itself answers; the same login anchored on
    /// a certificate the tier never saw is refused before the server says anything. It reads a
    /// schema with no `COLUMNS`, so it shares no fixture with the cells running beside it.
    #[test]
    #[ignore = "requires just oracle-acceptance"]
    fn a_live_oracle_dictionary_reads_over_tls_verified_against_the_tier_authority_only() {
        let tier = Tier::here();
        let answered = tier
            .reader("no_such_schema", None, None)
            .read_dictionary()
            .expect_err("a missing documentation schema is a read error");
        assert!(
            matches!(answered, RdbmsError::Read(_)) && answered.to_string().contains("ORA-"),
            "the server answered over the session its own authority verified: {answered:?}"
        );

        let refused = tier
            .reader_anchored(String::from(STRANGER_CA), "no_such_schema", None, None)
            .read_dictionary()
            .expect_err("a listener another authority signed is refused");
        assert!(
            matches!(refused, RdbmsError::Read(_)) && !refused.to_string().contains("ORA-"),
            "the handshake, not the server, refused the read: {refused:?}"
        );
    }

    #[test]
    #[ignore = "requires just oracle-acceptance"]
    fn a_live_oracle_reader_refuses_when_the_documentation_schema_is_absent() {
        let error = Tier::here()
            .reader("no_such_schema", None, None)
            .read_dictionary()
            .expect_err("a missing documentation schema is a read error");
        assert!(
            matches!(&error, RdbmsError::Read(_)) && error.to_string().contains("ORA-00942"),
            "the server, not the login, refused the missing view: {error:?}"
        );
    }
    #[test]
    #[ignore = "requires just oracle-acceptance"]
    fn documented_oracle_relationships_load_from_a_bounded_second_view() {
        let tier = Tier::here();
        let setup = tier.connect();
        install_fixture(&setup);
        if let Err(cause) = setup.execute("DROP TABLE RELATIONSHIPS PURGE", &[]) {
            assert!(cause.to_string().contains("ORA-00942"), "{cause}");
        }
        setup.execute("UPDATE COLUMNS SET column_type='NUMBER(10,0)'", &[]).unwrap();
        setup.execute("INSERT INTO COLUMNS (environment,schema_name,table_name,model_name,column_name,column_ordinal,column_type,is_primary_key,is_deleted) VALUES ('test','public','customers','customers','customer_id',1,'NUMBER(10,0)',0,0)", &[]).unwrap();
        setup.execute("CREATE TABLE RELATIONSHIPS (environment VARCHAR2(64), relationship_name VARCHAR2(64), origin_catalog VARCHAR2(64), origin_schema VARCHAR2(64), origin_table VARCHAR2(64), origin_column VARCHAR2(64), target_catalog VARCHAR2(64), target_schema VARCHAR2(64), target_table VARCHAR2(64), target_column VARCHAR2(64), ordinal NUMBER(10), key_arity NUMBER(10), cardinality VARCHAR2(32), is_deleted NUMBER(1))", &[]).unwrap();
        for (environment, name, deleted) in [
            ("test", "orders_customers", 0),
            ("test", "deleted_link", 1),
            ("elsewhere", "another_environment", 0),
        ] {
            setup.execute("INSERT INTO RELATIONSHIPS VALUES (:1,:2,NULL,'public','orders','order_id',NULL,'public','customers','customer_id',1,1,'many_to_one',:3)", &[&environment,&name,&deleted]).unwrap();
        }
        setup.commit().unwrap();
        // `read_dictionary` opens one `SET TRANSACTION READ ONLY` and, inside it, reads COLUMNS and
        // then the RELATIONSHIPS view created just above, so both must be past their post-DDL
        // ORA-01466 window before it runs - probing COLUMNS alone leaves RELATIONSHIPS free to fail it.
        tier.await_read_only_snapshot(&["COLUMNS", "RELATIONSHIPS"]);
        let reader = tier
            .reader(&tier.user, None, None)
            .with_relationships_view(Some("relationships"))
            .unwrap();
        let dictionary = reader.read_dictionary().unwrap();
        assert_eq!(dictionary.relationships().len(), 1);
        assert_eq!(dictionary.relationships()[0].name(), Some("orders_customers"));
        assert_eq!(
            dictionary.relationships()[0].pairs().collect::<Vec<_>>(),
            [("order_id", "customer_id")]
        );
        setup
            .execute(
                "UPDATE RELATIONSHIPS SET target_column='absent' WHERE relationship_name='orders_customers'",
                &[],
            )
            .unwrap();
        setup.commit().unwrap();
        let cause = reader
            .read_dictionary()
            .expect_err("a documented link to an absent endpoint refuses");
        assert!(
            cause.to_string().contains("public.customers.absent is absent or excluded"),
            "{cause}"
        );
        setup
            .execute(
                "UPDATE RELATIONSHIPS SET target_column='customer_id', key_arity=2 WHERE relationship_name='orders_customers'",
                &[],
            )
            .unwrap();
        setup.commit().unwrap();
        let cause = reader
            .read_dictionary()
            .expect_err("a truncated documented composite link refuses");
        assert!(
            cause
                .to_string()
                .contains("`orders_customers` is invalid: its members do not cover the declared arity"),
            "{cause}"
        );
    }
    #[test]
    #[ignore = "requires just oracle-acceptance"]
    fn oracle_uniqueness_checks_retry_every_target_until_the_complete_read_succeeds() {
        use sutura_catalog_rdbms::{DeclaredRelationship, DictionaryBounds, Relationship, TableAddress};
        let tier = Tier::here();
        let setup = tier.connect();
        let physical_schema = tier.user.to_ascii_uppercase();
        install_fixture(&setup);
        setup.execute("UPDATE COLUMNS SET column_type='NUMBER(10,0)'", &[]).unwrap();
        for table in ["PROBE_FIRST", "PROBE_SECOND"] {
            if let Err(cause) = setup.execute(&format!("DROP TABLE {table} PURGE"), &[]) {
                assert!(cause.to_string().contains("ORA-00942"), "{cause}");
            }
            setup.execute(&format!("CREATE TABLE {table}(ID NUMBER(10,0))"), &[]).unwrap();
            setup.execute(&format!("INSERT INTO COLUMNS (environment,schema_name,table_name,model_name,column_name,column_ordinal,column_type,is_primary_key,is_deleted) VALUES ('test','{physical_schema}','{table}','{table}','ID',1,'NUMBER(10,0)',0,0)"), &[]).unwrap();
            setup.execute(&format!("INSERT INTO {table} VALUES(1)"), &[]).unwrap();
        }
        setup.execute("INSERT INTO PROBE_SECOND VALUES(1)", &[]).unwrap();
        setup.commit().unwrap();
        // Both PROBE_FIRST and PROBE_SECOND are declared relationship targets with a uniqueness
        // check, so `read_dictionary` reads both in the one snapshot below; COLUMNS was recreated by
        // `install_fixture` earlier in this same test.
        tier.await_read_only_snapshot(&["COLUMNS", "PROBE_FIRST", "PROBE_SECOND"]);
        let declaration = |table: &str| {
            DeclaredRelationship::new(
                Relationship::declared(
                    Some(table.to_owned()),
                    TableAddress::in_schema(String::from("public"), String::from("orders")),
                    TableAddress::in_schema(physical_schema.clone(), table.to_owned()),
                    vec![(String::from("order_id"), String::from("ID"))],
                )
                .unwrap(),
                Some(DictionaryBounds::new(
                    NonZeroU64::new(10).unwrap(),
                    NonZeroU64::new(10000).unwrap(),
                )),
            )
        };
        let reader = tier
            .reader(&tier.user, None, None)
            .with_relationships(vec![declaration("PROBE_FIRST"), declaration("PROBE_SECOND")]);
        let cause = reader.read_dictionary().expect_err("the second target has duplicate keys");
        assert!(cause.to_string().contains("duplicate nonnull full keys"), "{cause}");
        for sql in [
            "INSERT INTO PROBE_FIRST VALUES(1)",
            "DELETE FROM PROBE_SECOND",
            "INSERT INTO PROBE_SECOND VALUES(1)",
        ] {
            setup.execute(sql, &[]).unwrap();
        }
        setup.commit().unwrap();
        let cause = reader
            .read_dictionary()
            .expect_err("the previously successful first probe must run again after a failed complete read");
        assert!(cause.to_string().contains("duplicate nonnull full keys"), "{cause}");
        for sql in ["DELETE FROM PROBE_FIRST", "INSERT INTO PROBE_FIRST VALUES(1)"] {
            setup.execute(sql, &[]).unwrap();
        }
        setup.commit().unwrap();
        assert_eq!(
            reader
                .read_dictionary()
                .expect("both target probes now pass")
                .relationships()
                .len(),
            2
        );
        setup.execute("INSERT INTO PROBE_FIRST VALUES(1)", &[]).unwrap();
        setup.commit().unwrap();
        assert_eq!(
            reader
                .read_dictionary()
                .expect("a successful dictionary read caches the optional boot probes")
                .relationships()
                .len(),
            2
        );
    }
}
