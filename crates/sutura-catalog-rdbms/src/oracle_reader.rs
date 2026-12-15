//! The live Oracle documentation-schema reader, behind the default-off `live-oracle` feature.
//!
//! [`crate::postgres_reader`]'s twin over an Oracle connection: the same documented `columns` view
//! (that module's header carries the column table), the same constructor checks, inline caps and
//! assembly - all held once in `crate::documentation` - so the conversion in [`crate::RdbmsCatalog`]
//! cannot tell the two apart. What differs is the SQL dialect and the driver.
//!
//! # The contract's Oracle spelling
//!
//! `is_primary_key` and `is_deleted` are `NUMBER(1)`, `1` for true and `0` for false; any other
//! value of `is_primary_key` is refused as missing evidence rather than read as either. The
//! schema, the view and the predicate column are **folded to upper case and then quoted** when
//! every character is one Oracle would also accept unquoted - a letter, digit, `_`, `$` or `#` -
//! because Oracle folds such a name to upper case when the object is created, so
//! `sutura_dictionary.columns` is found as written. A name holding any other character (a space,
//! as in `Zip Code`) can only exist created quoted, in its exact case, and is quoted verbatim. A
//! schema created under a quoted lower-case name is not found. The environment and an `equals`
//! value are bound as `:1`/`:2`, never interpolated.
//!
//! **This fold is a character-class heuristic, not a read of how the name was actually created,
//! so three cases still fold when they should not:**
//! - A column created quoted but spelled like a valid unquoted identifier - `"ZipCode"` (mixed
//!   case, no space) - still folds to `ZIPCODE` and is addressed as the wrong column. Only a
//!   character this code cannot type unquoted (a space here) makes the heuristic correct; mixed
//!   case alone does not.
//! - A column created quoted only because its name is an Oracle reserved word - `"level"` - also
//!   still folds, to `LEVEL`, for the same reason: nothing in the column name string distinguishes
//!   that case from an ordinary unquoted one.
//! - A non-ASCII letter is folded by Oracle under the database's own charset rules at `CREATE`,
//!   but this code only calls [`str::to_ascii_uppercase`], so such a letter is kept exactly as
//!   handed in rather than folded to match. Unhandled, not attempted.
//!
//! # The limits, next to the claims
//!
//! - **One live Oracle run is cited, and no `just validate` venue reaches a server.**
//!   `compose.services.yaml`'s `oracle` row says why. The `oracle-tier` CI job ran both cells in
//!   `tests/oracle_provisioned.rs` green on 2026-10-02 at `53055e9a4`, the head of the pull request
//!   that landed them as #1232 (run 36997951066, job 110814411138, beside the adapter's acceptance
//!   cell: `3 tests run: 3 passed`): a read binds models to the declared source alias, and an
//!   absent documentation schema is refused by the server. Outside that job the unit cells prove
//!   the constructor refusals, the rendered statement, the flag decode, and a golden of the
//!   dictionary assembled from positional values handed to the decoder - never a read, because the
//!   driver cannot build a row outside a session.
//! - **Read-only by statement, not by driver flag.** The pinned driver has no read-only option;
//!   the reader issues `SET TRANSACTION READ ONLY` before its one `SELECT` and rolls back after it.
//!   That it makes the transaction read-only is unobserved against a server.
//! - **A read racing fresh DDL refuses.** For a short window after the documentation table is
//!   recreated, Oracle refuses the read-only snapshot with `ORA-01466` and the read fails as
//!   [`RdbmsError::Read`]; the reader does not retry. Measured on the compose tier after a
//!   `DROP`/`CREATE`, red at about 0.2 s and green at 5 s; the window is not narrowed further.
//! - **The byte cap is an estimate.** The driver exposes no row's wire size, so a row spends the
//!   UTF-8 length of its decoded text plus one byte - bounding the decoded payload, not the bytes
//!   on the wire. Neither cap limits elapsed read time, and neither bounds a fetch: the pinned
//!   driver prefetches 2 rows on execute and fetches 100 per round trip by default - read off its
//!   source, not observed against a server - so up to one batch is in memory before a cap refuses.
//! - **A declared catalog uses verified TLS or acknowledged native encryption.** Native encryption
//!   does not authenticate the server. [`OracleLogin::verified`]'s PEM
//!   anchors replace the driver's public authorities, and [`OracleReader::new`] refuses a bundle
//!   with no usable certificate; no client certificate is presented, and the
//!   handshake after the TCP connect is not bounded (`sutura_oracle_connect`'s own limits). The
//!   bytes still cross the network, encrypted. A listener's redirect is refused before
//!   authentication as [`RdbmsError::RedirectRefused`].
//! - **`SharedServiceUser`, not leg 2.** A catalog read has no caller to run as; it is one login
//!   under the user the deployment declared.

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use sutura_domain::identity::Secret;
use sutura_oracle_connect::{Channel, Dial, PrepareError, PreparedDial};

use crate::documentation::{
    Assembly, DOCUMENTATION_VIEW, ReadQuery, Row as DocumentationRow, checked_bounds, checked_mapping_bounds, default_bounds,
};
use crate::postgres_reader::{InvalidReaderConfig, RowPredicate};
use crate::{Dictionary, DictionaryBounds, DictionaryReader, RdbmsError};

/// Where and as whom the reader logs in: an EZCONNECT `host:port/service_name` dial. No reader takes
/// it until an encrypted channel is chosen.
#[derive(Debug, Clone)]
pub struct OracleLogin {
    host: String,
    port: u16,
    service_name: String,
    user: String,
    password: Secret,
}

/// An Oracle login over verified TLS or native encryption. Native encryption does not authenticate the server.
#[derive(Debug, Clone)]
pub struct EncryptedOracleLogin {
    login: OracleLogin,
    anchors_pem: Option<String>,
    allow_legacy_verifiers: bool,
}

impl OracleLogin {
    /// The EZCONNECT `host:port/service_name` the dial formats.
    #[cfg(test)]
    fn address(&self) -> String {
        sutura_oracle_connect::ezconnect(&self.host, self.port, &self.service_name)
    }

    #[must_use]
    pub const fn new(host: String, port: u16, service_name: String, user: String, password: Secret) -> Self {
        Self {
            host,
            port,
            service_name,
            user,
            password,
        }
    }

    /// The same login over TLS, verified against `anchors_pem` and no other certificate.
    #[must_use]
    pub const fn verified(self, anchors_pem: String) -> EncryptedOracleLogin {
        EncryptedOracleLogin {
            login: self,
            anchors_pem: Some(anchors_pem),
            allow_legacy_verifiers: false,
        }
    }
    /// Oracle native encryption and integrity over TCP; does not authenticate the server.
    #[must_use]
    pub const fn native_encryption(self) -> EncryptedOracleLogin {
        EncryptedOracleLogin {
            login: self,
            anchors_pem: None,
            allow_legacy_verifiers: false,
        }
    }
}

impl EncryptedOracleLogin {
    /// The independent legacy-password opt-in, after choosing an encrypted channel.
    #[must_use]
    pub fn allow_legacy_verifiers(self) -> Self {
        Self {
            allow_legacy_verifiers: true,
            ..self
        }
    }
}

/// A live [`DictionaryReader`] over an Oracle documentation schema.
#[derive(Debug, Clone)]
pub struct OracleReader {
    login: OracleLogin,
    dial: PreparedDial,
    query: ReadQuery,
    bounds: DictionaryBounds,
    relationships: Vec<crate::DeclaredRelationship>,
    relationships_on_missing_endpoint: crate::MissingEndpointPolicy,
}

impl OracleReader {
    /// Builds the reader without dialling. An absent `row_cap`/`byte_cap` selects the documented
    /// defaults [`crate::postgres_reader::PostgresReader`] uses.
    ///
    /// # Errors
    ///
    /// The documentation schema or the predicate column is not an identifier, the login's anchors are
    /// not certificates the driver can verify a server against, or the driver cannot parse its address.
    pub fn new(
        login: EncryptedOracleLogin,
        documentation_schema: &str,
        environment: String,
        predicate: RowPredicate,
        row_cap: Option<NonZeroU64>,
        byte_cap: Option<NonZeroU64>,
    ) -> Result<Self, InvalidReaderConfig> {
        let bounds = checked_bounds(documentation_schema, &predicate, row_cap, byte_cap)?;
        Self::open(
            login,
            ReadQuery::View {
                schema: documentation_schema.to_owned(),
                environment,
                predicate,
                relationships_view: None,
            },
            bounds,
        )
    }

    /// Opens visible native metadata, preserving the existing transport and dial refusals.
    pub fn native(
        login: EncryptedOracleLogin,
        selection: &sutura_domain::catalog::DictionarySelection,
        row_cap: Option<NonZeroU64>,
        byte_cap: Option<NonZeroU64>,
    ) -> Result<Self, InvalidReaderConfig> {
        Self::open(login, ReadQuery::native(selection), default_bounds(row_cap, byte_cap)?)
    }

    /// Applies the source's explicit NUMBER representation to native dictionary admission.
    #[must_use]
    pub const fn with_unbounded_number(mut self, policy: Option<sutura_domain::warehouse::schema::UnboundedNumber>) -> Self {
        if let ReadQuery::Native { unbounded_number, .. } = &mut self.query {
            *unbounded_number = policy;
        }
        self
    }

    fn open(login: EncryptedOracleLogin, query: ReadQuery, bounds: DictionaryBounds) -> Result<Self, InvalidReaderConfig> {
        let EncryptedOracleLogin {
            login,
            anchors_pem,
            allow_legacy_verifiers,
        } = login;
        let channel = anchors_pem
            .as_deref()
            .map_or(Channel::NativeEncryption, |anchors_pem| Channel::Verified { anchors_pem });
        let dial = Dial::new(&login.host, login.port, &login.service_name, channel);
        let dial = if allow_legacy_verifiers {
            dial.allow_legacy_verifiers()
        } else {
            dial
        };
        let dial = dial.prepare().map_err(|refused| match refused {
            PrepareError::TrustAnchors(cause) => InvalidReaderConfig::TrustAnchors(cause.to_string()),
            PrepareError::Address(cause) => InvalidReaderConfig::Address(cause.to_string()),
        })?;
        Ok(Self {
            login,
            dial,
            query,
            bounds,
            relationships: Vec::new(),
            relationships_on_missing_endpoint: crate::MissingEndpointPolicy::Refuse,
        })
    }

    pub fn with_relationships_view(mut self, view: Option<&str>) -> Result<Self, InvalidReaderConfig> {
        self.query.with_relationships_view(view)?;
        Ok(self)
    }

    /// The policy a `relationships_view` row follows when its endpoint is absent or excluded from
    /// this reading identity's dictionary. Default `Refuse` - the behaviour before the policy
    /// existed, so a reader built with no call here reads unchanged.
    #[must_use]
    pub const fn with_relationships_on_missing_endpoint(mut self, policy: crate::MissingEndpointPolicy) -> Self {
        self.relationships_on_missing_endpoint = policy;
        self
    }

    #[must_use]
    pub fn with_relationships(mut self, relationships: Vec<crate::DeclaredRelationship>) -> Self {
        self.relationships = relationships;
        self
    }

    /// Selects a fixed prose-only projection on this reader's own read-only connection.
    pub fn with_description_mapping(
        mut self,
        mapping: crate::descriptions::MappedDescriptions,
        row_cap: Option<NonZeroU64>,
        byte_cap: Option<NonZeroU64>,
    ) -> Result<Self, InvalidReaderConfig> {
        self.bounds = checked_mapping_bounds(mapping.predicate_columns(), row_cap, byte_cap)?;
        self.query = ReadQuery::Descriptions(mapping);
        Ok(self)
    }

    #[must_use]
    pub const fn bounds(&self) -> DictionaryBounds {
        self.bounds
    }

    fn binds(&self) -> Vec<String> {
        self.query.binds()
    }

    /// The driver's configuration for the read's dial, with no credential, refused while the
    /// driver's packet trace is on.
    fn driver_config(&self) -> Result<oracledb::Config, RdbmsError> {
        self.dial.config().map_err(|on| RdbmsError::Read(Box::new(on)))
    }

    /// Opens the read's session, refused before it dials while the driver's packet trace is on.
    fn connect(&self) -> Result<oracledb::Connection, RdbmsError> {
        let config = self.driver_config()?;
        let login = &self.login;
        #[expect(
            clippy::disallowed_methods,
            reason = "the password's destination is the connection handshake, which is the one place the \
                      value itself is the payload"
        )]
        let password = login.password.expose_secret();
        #[expect(
            clippy::disallowed_methods,
            reason = "`PreparedDial::config` asked `sutura_oracle_connect::oracle_trace::refuse` first"
        )]
        let connection = oracledb::connect(config.set_credentials(&login.user, password));
        connection.map_err(read_err)
    }
}

impl DictionaryReader for OracleReader {
    fn read_dictionary(&self) -> Result<Dictionary, RdbmsError> {
        let connection = self.connect()?;
        connection.execute("SET TRANSACTION READ ONLY", &[]).map_err(read_err)?;
        if let Some((schema, column)) = self.query.predicate_column() {
            check_predicate_column(&connection, schema, column)?;
        }
        if let ReadQuery::Descriptions(mapping) = &self.query {
            check_description_columns(&connection, mapping)?;
        }
        let binds = self.binds();
        let params: Vec<&dyn oracledb::ToDbValue> = binds.iter().map(|value| value as &dyn oracledb::ToDbValue).collect();
        let rows = connection
            .query(&self.query.oracle_statement(self.bounds), &params)
            .map_err(read_err)?;
        let mut assembly = Assembly::new(self.query.environment(), self.bounds);
        for row in rows {
            let row = decode_row(&row.map_err(read_err)?)?;
            assembly.admit(row.decoded_len())?;
            assembly.push(row)?;
        }
        let mut constraints = crate::relationships::constraints::Constraints::default();
        let documented = self.query.documented_relationships();
        if let Some(sql) = self.query.relationships_statement(true, self.bounds) {
            for row in connection
                .query(
                    &sql,
                    if documented {
                        params.first().map_or(params.as_slice(), std::slice::from_ref)
                    } else {
                        &params
                    },
                )
                .map_err(read_err)?
            {
                let row = row.map_err(read_err)?;
                let values = (0..13)
                    .map(|index| row.get::<Option<String>>(index).map_err(read_err))
                    .collect::<Result<Vec<_>, _>>()?;
                assembly.admit(values.iter().flatten().map(|value| value.len() as u64).sum())?;
                let values: [Option<String>; 13] = values
                    .try_into()
                    .map_err(|_cause| RdbmsError::Read(Box::new(ConstraintColumns)))?;
                let origin_catalog = if documented { row.get(13).map_err(read_err)? } else { None };
                let target_catalog = if documented { row.get(14).map_err(read_err)? } else { None };
                assembly.bill(
                    origin_catalog.as_ref().map_or(0, |value: &String| value.len() as u64)
                        + target_catalog.as_ref().map_or(0, |value: &String| value.len() as u64),
                )?;
                constraints.push_with_catalogs(values, origin_catalog, target_catalog)?;
            }
        }
        let mut dictionary = assembly.finish();
        let documented_declarations = constraints.apply(&mut dictionary, self.relationships_on_missing_endpoint)?;
        let (dictionary, resolved_relationships) = self
            .query
            .finish(dictionary, sutura_domain::warehouse::schema::TypeDialect::Oracle)?
            .apply_relationship_declarations(
                &self.relationships,
                sutura_domain::warehouse::schema::TypeDialect::Oracle,
                self.query.unbounded_number(),
            )?;
        let (dictionary, _) = dictionary.apply_relationship_declarations(
            &documented_declarations,
            sutura_domain::warehouse::schema::TypeDialect::Oracle,
            self.query.unbounded_number(),
        )?;
        for declaration in &resolved_relationships {
            if let Some((sql, bounds)) = declaration.probe_statement(true).zip(declaration.check()) {
                let mut probe = crate::relationships::declared::Probe::new(bounds);
                for row in connection.query(&sql, &[]).map_err(read_err)? {
                    let row = row.map_err(read_err)?;
                    let multiplicity: String = row.get(0).map_err(read_err)?;
                    let bytes: String = row.get(1).map_err(read_err)?;
                    probe.admit(&multiplicity, &bytes)?;
                }
            }
        }
        connection.rollback().map_err(read_err)?;
        for declaration in &self.relationships {
            declaration.mark_checked();
        }
        Ok(dictionary)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("the native constraint projection has an unexpected column count")]
struct ConstraintColumns;

/// Gathers decoded rows under `bounds`, refusing at the first row that fails to decode or crosses
/// a cap - so the read abandons its cursor there rather than after it.
#[cfg(test)]
fn assemble(
    environment: &str,
    bounds: DictionaryBounds,
    rows: impl Iterator<Item = Result<DocumentationRow, RdbmsError>>,
) -> Result<Dictionary, RdbmsError> {
    let mut assembly = Assembly::new(environment, bounds);
    for row in rows {
        let row = row?;
        assembly.admit(row.decoded_len())?;
        assembly.push(row)?;
    }
    Ok(assembly.finish())
}

/// Quotes `identifier` the way Oracle stored it. A name made only of letters, digits, `_`, `$`
/// or `#` is indistinguishable from a valid unquoted identifier - which was folded to upper case
/// at `CREATE` - so it is folded here too, even where (as the module doc's limits say) it was
/// really created quoted and the fold is wrong. Any other name - `Zip Code` - can only exist
/// created quoted, so it is kept verbatim. An embedded `"` is doubled, so the quoting holds for
/// any input.
fn quoted(identifier: &str) -> String {
    let unquoted = !identifier.is_empty()
        && identifier
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '#'));
    let stored = if unquoted {
        identifier.to_ascii_uppercase()
    } else {
        identifier.to_owned()
    };
    format!("\"{}\"", stored.replace('"', "\"\""))
}

/// Checks a configured `live_row_predicate.column` against the physical documentation table or
/// view's columns in `ALL_TAB_COLUMNS`, bound as parameters so neither the already-validated
/// identifier nor this query itself is a vehicle for SQL (`telekom/sutura#2161`). The owner and
/// object name follow the same uppercase fold as the schema-qualified read. Synonyms are not
/// resolved: they have no row in `ALL_TAB_COLUMNS` under the synonym name.
fn check_predicate_column(connection: &oracledb::Connection, schema: &str, column: &str) -> Result<(), RdbmsError> {
    let owner = schema.to_ascii_uppercase();
    let table = DOCUMENTATION_VIEW.to_ascii_uppercase();
    let column_name = column.to_ascii_uppercase();
    let params: [&dyn oracledb::ToDbValue; 3] = [&owner, &table, &column_name];
    let rows = connection
        .query(
            "SELECT 1 FROM ALL_TAB_COLUMNS WHERE OWNER = :1 AND TABLE_NAME = :2 AND COLUMN_NAME = :3",
            &params,
        )
        .map_err(read_err)?;
    let mut found = false;
    for row in rows {
        row.map_err(read_err)?;
        found = true;
    }
    if found {
        Ok(())
    } else {
        Err(RdbmsError::UnknownPredicateColumn {
            schema: schema.to_owned(),
            view: DOCUMENTATION_VIEW.to_owned(),
            column: column.to_owned(),
        })
    }
}

fn check_description_columns(
    connection: &oracledb::Connection,
    mapping: &crate::descriptions::MappedDescriptions,
) -> Result<(), RdbmsError> {
    for (table, required) in mapping.required_columns() {
        let (owner, name) = crate::descriptions::schema_and_table(&table)?;
        let owner = String::from(owner);
        let name = String::from(name);
        let params: [&dyn oracledb::ToDbValue; 2] = [&owner, &name];
        let mut found = BTreeSet::new();
        for row in connection
            .query(
                "SELECT COLUMN_NAME FROM ALL_TAB_COLUMNS WHERE OWNER = :1 AND TABLE_NAME = :2",
                &params,
            )
            .map_err(read_err)?
        {
            let column: String = row.map_err(read_err)?.get(0).map_err(read_err)?;
            found.insert(column);
        }
        // Oracle filters ALL_TAB_COLUMNS by visibility. With no visible columns, let the mapped
        // SELECT report the authoritative ORA-00942 for an absent or inaccessible table. A
        // nonempty result permits exact missing-column checks only over the visible shape.
        if found.is_empty() {
            continue;
        }
        if let Some(column) = required.iter().find(|column| !found.contains(column.as_str())) {
            return Err(RdbmsError::DescriptionColumnMissing {
                table: table.to_string(),
                column: (*column).clone(),
            });
        }
    }
    Ok(())
}

pub(crate) fn statement(documentation_schema: &str, predicate: &RowPredicate) -> String {
    let predicate_sql = match predicate {
        RowPredicate::None => String::new(),
        RowPredicate::IsNull(column) => format!(" AND {} IS NULL", quoted(column)),
        RowPredicate::IsNotNull(column) => format!(" AND {} IS NOT NULL", quoted(column)),
        RowPredicate::Equals { column, .. } => format!(" AND {} = :2", quoted(column)),
    };
    format!(
        "SELECT environment, catalog_name, schema_name, table_name, model_name, table_description, \
                column_name, column_type, column_description, is_primary_key \
         FROM {}.{} \
         WHERE is_deleted = 0 AND environment = :1{predicate_sql} \
         ORDER BY catalog_name, schema_name, table_name, column_ordinal",
        quoted(documentation_schema),
        quoted(DOCUMENTATION_VIEW),
    )
}

/// `NUMBER(1)` as the contract spells a flag: `1` or `0`, and nothing else is evidence.
const fn flag(value: Option<i64>) -> Option<bool> {
    match value {
        Some(1) => Some(true),
        Some(0) => Some(false),
        _ => None,
    }
}

/// Reads one row's columns by position, in [`statement`]'s `SELECT` order.
fn decode_row(row: &oracledb::Row) -> Result<DocumentationRow, RdbmsError> {
    decode(|index| row.get(index), |index| row.get(index))
}

/// [`decode_row`] over any positional source of the driver's values: the driver cannot build a
/// row outside a session, so this is the seam a cell reaches without a server.
fn decode(
    text_at: impl Fn(usize) -> Result<Option<String>, oracledb::Error>,
    number_at: impl Fn(usize) -> Result<Option<i64>, oracledb::Error>,
) -> Result<DocumentationRow, RdbmsError> {
    let text = |index| text_at(index).map_err(read_err);
    Ok(DocumentationRow {
        environment: text(0)?,
        catalog_name: text(1)?,
        schema_name: text(2)?,
        table_name: text(3)?,
        model_name: text(4)?,
        table_description: text(5)?,
        column_name: text(6)?,
        column_type: text(7)?,
        column_description: text(8)?,
        is_primary_key: flag(number_at(9).map_err(read_err)?),
        // Oracle compares under the session's `NLS_SORT`, which no dictionary view records; the
        // search path checks it at run time.
        column_collation: sutura_domain::catalog::Collation::Unknown,
    })
}

fn read_err(cause: oracledb::Error) -> RdbmsError {
    if matches!(cause.kind(), oracledb::ErrorKind::RedirectNotAllowed) {
        return RdbmsError::RedirectRefused;
    }
    RdbmsError::Read(Box::new(DriverError(cause)))
}

/// [`oracledb::Error`] as a `std::error::Error`, which the driver's own type does not implement.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct DriverError(oracledb::Error);

#[cfg(test)]
mod tests;

#[cfg(test)]
mod dial_bound {
    use sutura_domain::identity::Secret;

    use super::{OracleLogin, OracleReader};
    use crate::postgres_reader::{InvalidReaderConfig, RowPredicate};

    /// A self-signed certificate's PEM: anchors the driver accepts.
    fn anchor() -> String {
        let key = rcgen::KeyPair::generate().expect("a key pair generates");
        let params = rcgen::CertificateParams::new([String::from("127.0.0.1")]).expect("an IP name parameterizes");
        params.self_signed(&key).expect("a self-signed leaf signs").pem()
    }

    /// **The reader's dial is bounded by [`sutura_oracle_connect::DIAL_DEADLINE`].** Without the
    /// bound, a connect nobody answers waits on the operating system's own retry schedule.
    #[test]
    fn the_oracle_reader_dials_within_the_dial_deadline() {
        let login = OracleLogin::new(
            String::from("127.0.0.1"),
            1521,
            String::from("FREEPDB1"),
            String::from("reader"),
            Secret::new("a-test-password"),
        )
        .verified(anchor());
        let reader = OracleReader::new(login, "dictionary", String::from("prod"), RowPredicate::None, None, None)
            .expect("a valid reader config");
        let config = reader.driver_config().expect("a verified loopback dial configures");
        assert_eq!(
            config.transport_connect_timeout(),
            Some(sutura_oracle_connect::DIAL_DEADLINE),
            "the reader's dial is not bounded by the dial deadline"
        );
    }

    /// **An address the driver cannot parse refuses the reader at build, before any dial.**
    #[test]
    fn the_oracle_reader_refuses_an_address_the_driver_cannot_parse() {
        let login = OracleLogin::new(
            String::from("not a host"),
            1521,
            String::from("FREEPDB1"),
            String::from("reader"),
            Secret::new("a-test-password"),
        )
        .verified(anchor());
        let refusal = OracleReader::new(login, "dictionary", String::from("prod"), RowPredicate::None, None, None);
        assert!(matches!(refusal, Err(InvalidReaderConfig::Address(_))), "{refusal:?}");
    }
}

#[cfg(test)]
mod anchors {
    use sutura_domain::identity::Secret;

    use super::{OracleLogin, OracleReader};
    use crate::postgres_reader::{InvalidReaderConfig, RowPredicate};

    /// **Anchors that hold no certificate refuse the reader at build, before any dial.**
    #[test]
    fn the_oracle_reader_refuses_anchors_that_hold_no_certificate() {
        let login = OracleLogin::new(
            String::from("127.0.0.1"),
            1521,
            String::from("FREEPDB1"),
            String::from("reader"),
            Secret::new("a-test-password"),
        )
        .verified(String::from("not a certificate"));
        let refusal = OracleReader::new(login, "dictionary", String::from("prod"), RowPredicate::None, None, None);
        assert!(
            matches!(refusal, Err(InvalidReaderConfig::TrustAnchors(ref cause)) if cause.contains("no certificates found")),
            "{refusal:?}"
        );
    }
}

#[cfg(test)]
mod redirect {
    use std::net::TcpStream;
    use std::sync::Arc;

    use sutura_domain::identity::Secret;

    use super::{OracleLogin, OracleReader};
    use crate::postgres_reader::RowPredicate;
    use crate::{DictionaryReader as _, RdbmsError};

    /// A leaf for `127.0.0.1`, self-signed, so the PEM of the leaf is the anchor that admits it.
    fn issue() -> (rcgen::Certificate, rcgen::KeyPair) {
        let params = rcgen::CertificateParams::new([String::from("127.0.0.1")]).expect("an IP name parameterizes");
        let key = rcgen::KeyPair::generate().expect("a key pair generates");
        let certificate = params.self_signed(&key).expect("a self-signed leaf signs");
        (certificate, key)
    }

    /// The TLS session the fake listener speaks TNS inside.
    type Tls = rustls::StreamOwned<rustls::ServerConnection, TcpStream>;

    /// Opens TLS presenting `certificate` on a connection the fake listener accepted, so it speaks TNS
    /// inside it.
    #[expect(deprecated, reason = "Keep the existing ring provider for this rustls transport")]
    fn tls(certificate: &rcgen::Certificate, key: &rcgen::KeyPair) -> impl FnOnce(TcpStream) -> Option<Tls> + Send + 'static {
        let key = rustls::pki_types::PrivateKeyDer::try_from(key.serialize_der()).expect("a generated key is a private key");
        let config = Arc::new(
            rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .expect("the default protocol versions are safe")
                .with_no_client_auth()
                .with_single_cert(vec![certificate.der().clone()], key)
                .expect("a generated chain and its own key are a pair"),
        );
        move |mut stream| {
            let mut server = rustls::ServerConnection::new(config).ok()?;
            while server.is_handshaking() {
                let _io = server.complete_io(&mut stream).ok()?;
            }
            Some(rustls::StreamOwned::new(server, stream))
        }
    }

    /// A listener that answers the login with a redirect is refused, typed, and the address it named is
    /// never dialled - so no login reaches it.
    #[test]
    fn the_oracle_reader_refuses_a_listener_redirect_before_authentication() {
        let (certificate, key) = issue();
        let listener =
            sutura_dev::tns_listener::RedirectingListener::start_over(tls(&certificate, &key)).expect("the fake listener binds");
        let login = OracleLogin::new(
            String::from("127.0.0.1"),
            listener.port(),
            String::from("FREEPDB1"),
            String::from("reader"),
            Secret::new("a-test-password"),
        )
        .verified(certificate.pem());
        let reader = OracleReader::new(login, "dictionary", String::from("prod"), RowPredicate::None, None, None)
            .expect("a valid reader config");
        let error = reader.read_dictionary().expect_err("a redirecting listener is refused");
        assert!(matches!(error, RdbmsError::RedirectRefused), "{error:?}");
        assert!(
            !listener.target_was_dialled(std::time::Duration::from_secs(2)),
            "the address the redirect named was dialled"
        );
    }
}
