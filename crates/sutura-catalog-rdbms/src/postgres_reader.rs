//! The live Postgres documentation-schema reader, behind the default-off `live` feature.
//!
//! This is the reader the crate's module header has said, since #151, "a real implementor" would
//! be: one that speaks to a Postgres socket, reads a documentation schema, decodes into
//! [`crate::Dictionary`], and maps its own failures into [`crate::RdbmsError::Read`]. It is the
//! companion to [`crate::fixture::FixtureReader`] - the fake is the recorded corpus this port was
//! tested against, and this is the live implementor over a real connection.
//!
//! # The documentation-schema contract
//!
//! A **documented fixed schema** - one column per documented dictionary row, so the reader never
//! guesses at structure, named `columns` inside the declared documentation schema:
//!
//! | Column | Meaning |
//! | --- | --- |
//! | `environment` | The deployment environment key this row's descriptions apply to. |
//! | `catalog_name` | The physical catalog above the schema, when generated statements need one. |
//! | `schema_name` | The physical schema the described table lives in. |
//! | `table_name` | The physical table. |
//! | `model_name` | The semantic model name to bind the table to. |
//! | `table_description` | Authored table prose; `NULL` for none. |
//! | `column_name` | The physical column. |
//! | `column_ordinal` | The column's stable order within the table. |
//! | `column_type` | The physical data type, as `information_schema` reports it. |
//! | `column_description` | Authored column prose; `NULL` for none. |
//! | `is_primary_key` | A `boolean`: is this column the sole column of a primary or unique key. |
//! | `is_deleted` | A soft-delete marker: `false` selects live rows on every read. |
//!
//! The reader selects `is_deleted = false` unconditionally and binds the declared `environment` and
//! the equals-predicate value as SQL parameters - **never interpolating configuration values into
//! the statement**. The schema and predicate column are checked as identifiers at the reader's
//! constructor, then quoted as such, so neither can be the vehicle for SQL. A configured predicate
//! column names an **extra** column on the view beyond the fixed row shape above (a soft-delete
//! marker, say), so its existence is checked against the source's own column metadata on first
//! load, not at the constructor. The predicate operator comes from a closed set rendered as fixed
//! text.
//!
//! # Relationships
//!
//! Native mode reads complete enforced primary/unique-key evidence in the same transaction.
//! Documentation mode reads authored relationships only from an explicitly selected second view.
//! Both metadata streams share the column read's row/byte budget; declarations are checked after
//! selection, with an optional bounded data probe on the reader's first successful load.
//!
//! # Read-only, bounded
//!
//! One read is one connection and one transaction: autocommit off (the driver issues `BEGIN` before
//! the first statement), [`TRANSACTION_MODE`] as that first statement, the select, and a rollback
//! whatever happened - nothing this reader sends commits. The select asks for one row past the row
//! cap (`LIMIT`), so the server never sends more rows than the cap can refuse, and each Arrow batch
//! is billed WHOLE against the byte cap (`RecordBatch::get_array_memory_size`) before its rows are
//! counted against the row cap and decoded. The converter's separate post-decode guard bounds the
//! assembled dictionary.
//!
//! **The limits.** With bound parameters the pinned driver (`apache-arrow-adbc-24`) executes through
//! `PQexecPrepared` and hands the whole result back as one batch (`bind_stream.h`,
//! `result_reader.cc`), so the byte cap refuses a result libpq already holds: what bounds the read
//! itself is the `LIMIT`, in rows and not in bytes. Neither bound limits elapsed read time. That the
//! driver's `BEGIN` precedes [`TRANSACTION_MODE`] is read off its source; `tests/provisioned.rs`
//! observes the effect - a documentation view that writes is refused `25006`.
//!
//! # Connection and transport policy
//!
//! The reader dials the [`Conninfo`] a composition root built from the catalog's own declared
//! connection, through the shared connector `sutura_adbc_postgres` - the one `sutura-exec-postgres`
//! dials a source through, so both refuse the same declarations and libpq is told the same posture:
//! `sslmode=verify-full` for a `verified` or `mutual` channel, `disable` only for a declared
//! `plaintext` one, which the settings refuse for a remote host. A connection opens per read.
//!
//! # Feature gating
//!
//! This module is `#[cfg(feature = "live")]`. A build without the feature links no ADBC stack, and
//! the composition root refuses the catalog by name.
use std::collections::BTreeSet;
use std::num::NonZeroU64;

use adbc_core::options::{OptionConnection, OptionValue};
use adbc_core::{Connection, Statement as _};
use arrow_array::cast::AsArray as _;
use arrow_array::{Array as _, RecordBatch, StringArray};
use sutura_adbc_postgres::{AdbcError, Conninfo, PostgresDriver};
use sutura_domain::catalog::Collation;
use sutura_domain::warehouse::ParamValue;

use crate::documentation::{
    Assembly, ReadQuery, Row as DocumentationRow, checked_bounds, checked_mapping_bounds, default_bounds,
};
use crate::{Dictionary, DictionaryBounds, DictionaryReader, RdbmsError};

/// The documented default documentation schema, used when no `dictionary_schema` is configured.
pub const DEFAULT_DOCUMENTATION_SCHEMA: &str = "sutura_dictionary";

/// The documented default row cap on one dictionary read.
pub const DEFAULT_MAX_DICTIONARY_ROWS: u64 = 10_000;

/// The documented default byte cap on one dictionary read.
pub const DEFAULT_MAX_DICTIONARY_BYTES: u64 = 8 * 1024 * 1024;

/// The first statement of every read's transaction - a fixed literal, sent through the simple
/// protocol (`clippy.toml`'s `execute_update` row).
const TRANSACTION_MODE: &str = "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidReaderConfig {
    #[error("the dictionary schema is not a nonempty SQL identifier")]
    Schema,
    #[error("the live-row predicate column is not a nonempty SQL identifier")]
    PredicateColumn,
    #[error("a default dictionary bound is zero")]
    DefaultBound,
    /// An Oracle login's anchors hold no certificate, or one the driver cannot verify a server
    /// against; the driver's own reason.
    #[error("the declared trust anchors are not usable certificates: {0}")]
    TrustAnchors(String),
    /// The driver cannot parse the reader's address.
    #[error("the driver cannot parse the reader's address: {0}")]
    Address(String),
}

/// A live-row predicate rendered into the dictionary query and bound as parameters.
///
/// [`PostgresReader::new`] validates the column identifier before it can reach SQL text. The
/// operator is from a fixed set rendered as fixed text; an `equals` value is bound as a parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowPredicate {
    /// No live-row filter beyond the soft-delete marker.
    None,
    /// `column IS NULL`.
    IsNull(String),
    /// `column IS NOT NULL`.
    IsNotNull(String),
    /// `column = $N`, value bound as a parameter.
    Equals { column: String, value: String },
}

/// A documentation-view column that did not arrive as the type the contract names - a driver or
/// view defect, since the statement names every column it reads.
#[derive(Debug, thiserror::Error)]
#[error("the documentation view's `{column}` did not arrive as {expected}")]
struct UnexpectedColumn {
    column: &'static str,
    expected: &'static str,
}

/// The constraint statement named a different number of columns than the reader decodes - a
/// statement defect, not evidence about any relationship.
#[derive(Debug, thiserror::Error)]
#[error("the constraint statement returned {found} columns where {expected} are decoded")]
struct ConstraintColumnCount {
    found: usize,
    expected: usize,
}

/// A live [`crate::DictionaryReader`] over a Postgres documentation schema.
///
/// Owns the driver and the connection string a composition root built from the declared channel,
/// plus the environment key, the optional live-row predicate and the read bounds. The read-only
/// transaction, parameter binding and caps are all this reader's own.
///
/// Not `Clone`: the connection string is a secret, and the one long-lived holder - the serve
/// refresh loop - takes the opened catalog by value.
#[derive(Debug)]
pub struct PostgresReader {
    driver: PostgresDriver,
    conninfo: Conninfo,
    query: ReadQuery,
    bounds: DictionaryBounds,
    relationships: Vec<crate::DeclaredRelationship>,
    relationships_on_missing_endpoint: crate::MissingEndpointPolicy,
}

impl PostgresReader {
    /// Builds the reader over `driver` and `conninfo`, which already carries the declared channel.
    /// `documentation_schema` and `environment` are validated identifiers supplied by the
    /// composition root. An absent `row_cap`/`byte_cap` selects the reader's own documented
    /// defaults.
    pub fn new(
        driver: PostgresDriver,
        conninfo: Conninfo,
        documentation_schema: String,
        environment: String,
        predicate: RowPredicate,
        row_cap: Option<NonZeroU64>,
        byte_cap: Option<NonZeroU64>,
    ) -> Result<Self, InvalidReaderConfig> {
        let bounds = checked_bounds(&documentation_schema, &predicate, row_cap, byte_cap)?;
        Ok(Self {
            driver,
            conninfo,
            query: ReadQuery::View {
                schema: documentation_schema,
                environment,
                predicate,
                relationships_view: None,
            },
            bounds,
            relationships: Vec::new(),
            relationships_on_missing_endpoint: crate::MissingEndpointPolicy::Refuse,
        })
    }

    /// Opens only visible native metadata under the catalog's own login.
    pub fn native(
        driver: PostgresDriver,
        conninfo: Conninfo,
        selection: &sutura_domain::catalog::DictionarySelection,
        row_cap: Option<NonZeroU64>,
        byte_cap: Option<NonZeroU64>,
    ) -> Result<Self, InvalidReaderConfig> {
        Ok(Self {
            driver,
            conninfo,
            query: ReadQuery::native(selection),
            bounds: default_bounds(row_cap, byte_cap)?,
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
        self.query = ReadQuery::Descriptions(Box::new(mapping));
        Ok(self)
    }

    #[must_use]
    pub const fn bounds(&self) -> DictionaryBounds {
        self.bounds
    }

    /// Selects the documentation rows and assembles [`crate::Table`]s under the caps. The schema
    /// name and predicate column are validated identifiers quoted as such; the environment and any
    /// equals value are bound parameters, and the `LIMIT` is the row cap's own number.
    fn select<C>(&self, connection: &mut C) -> Result<Dictionary, RdbmsError>
    where
        C: Connection,
    {
        if let ReadQuery::Descriptions(mapping) = &self.query {
            check_description_columns(connection, mapping)?;
        } else if let Some((schema, column)) = self.query.predicate_column() {
            check_predicate_column(connection, schema, column)?;
        }
        let params: Vec<_> = self.query.binds().into_iter().map(ParamValue::Text).collect();
        let statement = self.query.postgres_statement(self.bounds);

        let mut select = connection.new_statement().map_err(adbc)?;
        select.set_sql_query(statement).map_err(adbc)?;
        if let Some(bound) = sutura_adbc::parameter_batch(&params).map_err(|cause| read_err(AdbcError::Parameters(cause)))? {
            select.bind(bound).map_err(adbc)?;
        }
        let mut assembly = Assembly::new(self.query.environment(), self.bounds);
        for batch in select.execute().map_err(adbc)? {
            admit(&mut assembly, &batch.map_err(|cause| read_err(AdbcError::Batch(cause)))?)?;
        }
        let mut constraints = crate::relationships::constraints::Constraints::default();
        let documented = self.query.documented_relationships();
        if let Some(sql) = self.query.relationships_statement(false, self.bounds) {
            let mut select = connection.new_statement().map_err(adbc)?;
            select.set_sql_query(sql).map_err(adbc)?;
            if let Some(bound) = sutura_adbc::parameter_batch(if documented {
                params.first().map_or(params.as_slice(), std::slice::from_ref)
            } else {
                &params
            })
            .map_err(|cause| read_err(AdbcError::Parameters(cause)))?
            {
                select.bind(bound).map_err(adbc)?;
            }
            for batch in select.execute().map_err(adbc)? {
                let batch = batch.map_err(|cause| read_err(AdbcError::Batch(cause)))?;
                assembly.bill(u64::try_from(batch.get_array_memory_size()).unwrap_or(u64::MAX))?;
                let arrays = crate::relationships::constraints::FIELDS.map(|column| {
                    batch
                        .column_by_name(column)
                        .and_then(|array| array.as_string_opt::<i32>())
                        .ok_or_else(|| {
                            read_err(UnexpectedColumn {
                                column,
                                expected: "text",
                            })
                        })
                });
                let arrays = arrays.into_iter().collect::<Result<Vec<_>, _>>()?;
                for row in 0..batch.num_rows() {
                    assembly.count_row()?;
                    let values: [Option<String>; 13] = arrays
                        .iter()
                        .map(|array| array.is_valid(row).then(|| array.value(row).to_owned()))
                        .collect::<Vec<_>>()
                        .try_into()
                        .map_err(|values: Vec<_>| {
                            read_err(ConstraintColumnCount {
                                found: values.len(),
                                expected: crate::relationships::constraints::FIELDS.len(),
                            })
                        })?;
                    let catalog = |name| -> Result<Option<String>, RdbmsError> {
                        if !documented {
                            return Ok(None);
                        }
                        let array = batch
                            .column_by_name(name)
                            .and_then(|array| array.as_string_opt::<i32>())
                            .ok_or_else(|| {
                                read_err(UnexpectedColumn {
                                    column: name,
                                    expected: "text",
                                })
                            })?;
                        Ok(array.is_valid(row).then(|| array.value(row).to_owned()))
                    };
                    constraints.push_with_catalogs(values, catalog("origin_catalog")?, catalog("target_catalog")?)?;
                }
            }
        }
        let mut dictionary = assembly.finish();
        let documented_declarations = constraints.apply(&mut dictionary, self.relationships_on_missing_endpoint)?;
        let (dictionary, resolved_relationships) = self
            .query
            .finish(dictionary, sutura_domain::warehouse::schema::TypeDialect::Postgres)?
            .apply_relationship_declarations(
                &self.relationships,
                sutura_domain::warehouse::schema::TypeDialect::Postgres,
                self.query.unbounded_number(),
            )?;
        let (dictionary, _) = dictionary.apply_relationship_declarations(
            &documented_declarations,
            sutura_domain::warehouse::schema::TypeDialect::Postgres,
            self.query.unbounded_number(),
        )?;
        for declaration in &resolved_relationships {
            if let Some((sql, bounds)) = declaration.probe_statement(false).zip(declaration.check()) {
                let mut probe = crate::relationships::declared::Probe::new(bounds);
                let mut select = connection.new_statement().map_err(adbc)?;
                select.set_sql_query(sql).map_err(adbc)?;
                for batch in select.execute().map_err(adbc)? {
                    let batch = batch.map_err(|cause| read_err(AdbcError::Batch(cause)))?;
                    let text = |column| {
                        batch
                            .column_by_name(column)
                            .and_then(|array| array.as_string_opt::<i32>())
                            .ok_or_else(|| {
                                read_err(UnexpectedColumn {
                                    column,
                                    expected: "text",
                                })
                            })
                    };
                    let multiplicity = text("multiplicity")?;
                    let bytes = text("key_bytes")?;
                    for row in 0..batch.num_rows() {
                        if multiplicity.is_null(row) || bytes.is_null(row) {
                            return Err(crate::DeclarationError::ProbeEvidence.into());
                        }
                        probe.admit(multiplicity.value(row), bytes.value(row))?;
                    }
                }
            }
        }
        Ok(dictionary)
    }
}

impl DictionaryReader for PostgresReader {
    fn read_dictionary(&self) -> Result<Dictionary, RdbmsError> {
        let mut connection = self.driver.connect(&self.conninfo).map_err(read_err)?;
        let dictionary = read_only(&mut connection, |connection| self.select(connection))?;
        for declaration in &self.relationships {
            declaration.mark_checked();
        }
        Ok(dictionary)
    }
}

/// `step` inside the transaction the driver opens once autocommit is off, put in
/// [`TRANSACTION_MODE`] first, and always rolled back.
fn read_only<C, T>(connection: &mut C, step: impl FnOnce(&mut C) -> Result<T, RdbmsError>) -> Result<T, RdbmsError>
where
    C: Connection,
{
    connection
        .set_option(OptionConnection::AutoCommit, OptionValue::from(false))
        .map_err(adbc)?;
    let outcome = transaction_mode(connection).and_then(|()| step(connection));
    // A failed rollback leaves a transaction the connection's drop discards anyway, so its error is
    // not the caller's.
    drop(connection.rollback());
    outcome
}

fn transaction_mode<C>(connection: &mut C) -> Result<(), RdbmsError>
where
    C: Connection,
{
    let mut statement = connection.new_statement().map_err(adbc)?;
    statement.set_sql_query(TRANSACTION_MODE).map_err(adbc)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "the reader's one execute_update: its text is `TRANSACTION_MODE`, a fixed literal"
    )]
    let set = statement.execute_update();
    set.map(drop).map_err(adbc)
}

/// Bills `batch` whole against the byte cap, then counts and decodes its rows; the row contract is
/// [`Assembly::push`]'s to check.
fn admit(assembly: &mut Assembly<'_>, batch: &RecordBatch) -> Result<(), RdbmsError> {
    assembly.bill(u64::try_from(batch.get_array_memory_size()).unwrap_or(u64::MAX))?;
    let unexpected = |column, expected| read_err(UnexpectedColumn { column, expected });
    let text = |column: &'static str| -> Result<&StringArray, RdbmsError> {
        batch
            .column_by_name(column)
            .and_then(|array| array.as_string_opt::<i32>())
            .ok_or_else(|| unexpected(column, "text"))
    };
    let environment = text("environment")?;
    let catalog_name = text("catalog_name")?;
    let schema_name = text("schema_name")?;
    let table_name = text("table_name")?;
    let model_name = text("model_name")?;
    let table_description = text("table_description")?;
    let column_name = text("column_name")?;
    let column_type = text("column_type")?;
    let column_description = text("column_description")?;
    let is_primary_key = batch
        .column_by_name("is_primary_key")
        .and_then(|array| array.as_boolean_opt())
        .ok_or_else(|| unexpected("is_primary_key", "boolean"))?;
    // Only the native read selects it; a documentation view carries no collation evidence.
    let column_collation = batch
        .column_by_name("column_collation")
        .map(|array| {
            array
                .as_string_opt::<i32>()
                .ok_or_else(|| unexpected("column_collation", "text"))
        })
        .transpose()?;
    for row in 0..batch.num_rows() {
        assembly.count_row()?;
        let cell = |array: &StringArray| array.is_valid(row).then(|| array.value(row).to_owned());
        assembly.push(DocumentationRow {
            environment: cell(environment),
            catalog_name: cell(catalog_name),
            schema_name: cell(schema_name),
            table_name: cell(table_name),
            model_name: cell(model_name),
            table_description: cell(table_description),
            column_name: cell(column_name),
            column_type: cell(column_type),
            column_description: cell(column_description),
            is_primary_key: is_primary_key.is_valid(row).then(|| is_primary_key.value(row)),
            column_collation: collation(
                column_collation
                    .filter(|array| array.is_valid(row))
                    .map(|array| array.value(row)),
            ),
        })?;
    }
    Ok(())
}

/// The collation of one native `column_collation` cell: `NULL` for a type that has none,
/// `default` for the database default, else the schema-qualified collation name.
///
/// The database default is always deterministic, so `LIKE` on it compares the stored text
/// character for character, and the built-in `pg_catalog.C` and `pg_catalog.POSIX` order by byte:
/// all three are [`Collation::Binary`]. Any other collation is named and never treated as binary,
/// including a deterministic one and a user schema's own `C`, and a name this crate cannot hold
/// is [`Collation::Unknown`].
/// Limit: this is the column's collation as of the read; a statement's own `COLLATE` is outside it.
fn collation(raw: Option<&str>) -> Collation {
    match raw {
        None => Collation::Unknown,
        Some("default" | "pg_catalog.C" | "pg_catalog.POSIX") => Collation::Binary,
        Some(name) => Collation::named(name),
    }
}

/// Checks a configured `live_row_predicate.column` against the documentation view's actual
/// columns in `information_schema.columns`, bound as parameters so neither the already-validated
/// identifier nor this query itself is a vehicle for SQL (`telekom/sutura#2161`).
fn check_predicate_column<C>(connection: &mut C, schema: &str, column: &str) -> Result<(), RdbmsError>
where
    C: Connection,
{
    let mut select = connection.new_statement().map_err(adbc)?;
    select
        .set_sql_query(
            "SELECT 1 FROM information_schema.columns WHERE table_schema = $1 AND table_name = $2 AND column_name = $3",
        )
        .map_err(adbc)?;
    let params = [
        ParamValue::Text(schema.to_owned()),
        ParamValue::Text(crate::documentation::DOCUMENTATION_VIEW.to_owned()),
        ParamValue::Text(column.to_owned()),
    ];
    if let Some(bound) = sutura_adbc::parameter_batch(&params).map_err(|cause| read_err(AdbcError::Parameters(cause)))? {
        select.bind(bound).map_err(adbc)?;
    }
    let mut found = false;
    for batch in select.execute().map_err(adbc)? {
        if batch.map_err(|cause| read_err(AdbcError::Batch(cause)))?.num_rows() > 0 {
            found = true;
        }
    }
    if found {
        Ok(())
    } else {
        Err(RdbmsError::UnknownPredicateColumn {
            schema: schema.to_owned(),
            view: crate::documentation::DOCUMENTATION_VIEW.to_owned(),
            column: column.to_owned(),
        })
    }
}

fn check_description_columns<C>(connection: &mut C, mapping: &crate::descriptions::MappedDescriptions) -> Result<(), RdbmsError>
where
    C: Connection,
{
    for (table, required) in mapping.required_columns() {
        let parts = postgres_table_parts(&table)?;
        if let Some(catalog) = parts.catalog {
            let database = current_database(connection)?;
            if catalog != database {
                return Err(RdbmsError::DescriptionDatabaseMismatch {
                    table: table.to_string(),
                    catalog: catalog.to_owned(),
                    database,
                });
            }
        }
        let mut select = connection.new_statement().map_err(adbc)?;
        // `information_schema` filters columns by the current role's access. Check relation shape
        // independently so the mapped query below remains the authority for read privileges.
        select
            .set_sql_query(
                "SELECT a.attname::text AS column_name \
                 FROM pg_catalog.pg_attribute a \
                 JOIN pg_catalog.pg_class t ON t.oid = a.attrelid \
                 JOIN pg_catalog.pg_namespace n ON n.oid = t.relnamespace \
                 WHERE n.nspname = $1 AND t.relname = $2 \
                   AND a.attnum > 0 AND NOT a.attisdropped",
            )
            .map_err(adbc)?;
        let params = [
            ParamValue::Text(parts.schema.to_owned()),
            ParamValue::Text(parts.name.to_owned()),
        ];
        if let Some(bound) = sutura_adbc::parameter_batch(&params).map_err(|cause| read_err(AdbcError::Parameters(cause)))? {
            select.bind(bound).map_err(adbc)?;
        }
        let mut found = BTreeSet::new();
        for batch in select.execute().map_err(adbc)? {
            let batch = batch.map_err(|cause| read_err(AdbcError::Batch(cause)))?;
            let names = batch
                .column_by_name("column_name")
                .and_then(|array| array.as_string_opt::<i32>())
                .ok_or_else(|| {
                    read_err(UnexpectedColumn {
                        column: "column_name",
                        expected: "text",
                    })
                })?;
            for row in 0..batch.num_rows() {
                if names.is_valid(row) {
                    found.insert(names.value(row).to_owned());
                }
            }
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

struct PostgresTableParts<'a> {
    catalog: Option<&'a str>,
    schema: &'a str,
    name: &'a str,
}

fn postgres_table_parts(table: &sutura_domain::model::QualifiedTable) -> Result<PostgresTableParts<'_>, RdbmsError> {
    let Some(qualifier) = table.qualifier() else {
        return Err(RdbmsError::DescriptionTablePath {
            table: table.to_string(),
        });
    };
    let catalog = qualifier.project().map(sutura_domain::model::ProjectName::as_str);
    Ok(PostgresTableParts {
        catalog,
        schema: qualifier.dataset().as_str(),
        name: table.name().as_str(),
    })
}

fn current_database<C>(connection: &mut C) -> Result<String, RdbmsError>
where
    C: Connection,
{
    let mut select = connection.new_statement().map_err(adbc)?;
    select
        .set_sql_query("SELECT current_database() AS database_name")
        .map_err(adbc)?;
    for batch in select.execute().map_err(adbc)? {
        let batch = batch.map_err(|cause| read_err(AdbcError::Batch(cause)))?;
        let names = batch
            .column_by_name("database_name")
            .and_then(|array| array.as_string_opt::<i32>())
            .ok_or_else(|| {
                read_err(UnexpectedColumn {
                    column: "database_name",
                    expected: "text",
                })
            })?;
        if batch.num_rows() > 0 && names.is_valid(0) {
            return Ok(names.value(0).to_owned());
        }
    }
    Err(read_err(UnexpectedColumn {
        column: "database_name",
        expected: "one non-null text value",
    }))
}

fn adbc(cause: adbc_core::error::Error) -> RdbmsError {
    read_err(AdbcError::Adbc(cause))
}

fn read_err(cause: impl std::error::Error + Send + Sync + 'static) -> RdbmsError {
    RdbmsError::Read(Box::new(cause))
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;
    use std::sync::Arc;

    use arrow_array::{ArrayRef, BooleanArray, RecordBatch, StringArray};

    use sutura_domain::catalog::Collation;

    use crate::DictionaryBounds;
    use crate::documentation::Assembly;

    /// Two documentation rows of one table as the driver delivers them, one with NULL prose.
    fn batch() -> RecordBatch {
        batch_with(None)
    }

    fn text(values: [Option<&str>; 2]) -> ArrayRef {
        Arc::new(StringArray::from(values.to_vec()))
    }

    /// [`batch`], with the native read's `column_collation` column when given.
    fn batch_with(collation: Option<ArrayRef>) -> RecordBatch {
        let mut columns = vec![
            ("environment", text([Some("test"), Some("test")])),
            ("catalog_name", text([None, None])),
            ("schema_name", text([Some("public"), Some("public")])),
            ("table_name", text([Some("orders"), Some("orders")])),
            ("model_name", text([Some("orders"), Some("orders")])),
            (
                "table_description",
                text([Some("Customer orders."), Some("Customer orders.")]),
            ),
            ("column_name", text([Some("order_id"), Some("amount")])),
            ("column_type", text([Some("bigint"), None])),
            ("column_description", text([None, None])),
            ("is_primary_key", Arc::new(BooleanArray::from(vec![true, false])) as ArrayRef),
        ];
        columns.extend(collation.map(|array| ("column_collation", array)));
        RecordBatch::try_from_iter(columns).expect("a documentation batch builds")
    }

    fn admitted(bytes: NonZeroU64) -> Result<crate::Dictionary, crate::RdbmsError> {
        let mut assembly = Assembly::new("test", DictionaryBounds::new(NonZeroU64::MAX, bytes));
        super::admit(&mut assembly, &batch())?;
        Ok(assembly.finish())
    }

    fn read_collations(batch: &RecordBatch) -> [Option<Collation>; 2] {
        let mut assembly = Assembly::new("test", DictionaryBounds::new(NonZeroU64::MAX, NonZeroU64::MAX));
        super::admit(&mut assembly, batch).expect("the batch is admitted");
        let dictionary = assembly.finish();
        let [orders] = dictionary.tables() else {
            panic!("one table: {dictionary:?}")
        };
        ["order_id", "amount"].map(|column| orders.column_metadata(column).map(|metadata| metadata.collation().clone()))
    }

    #[test]
    fn the_native_collation_cell_maps_default_to_binary_a_name_to_a_name_and_the_rest_to_unknown() {
        assert_eq!(
            read_collations(&batch_with(Some(text([Some("default"), Some("pg_catalog.C")])))),
            [Some(Collation::Binary), Some(Collation::Binary)]
        );
        assert_eq!(
            read_collations(&batch_with(Some(text([Some("pg_catalog.POSIX"), Some("public.C")])))),
            [Some(Collation::Binary), Some(Collation::named("public.C"))],
            "only the built-in C and POSIX are binary; a user schema's collation named C is not"
        );
        assert_eq!(
            read_collations(&batch_with(Some(text([
                Some("pg_catalog.und-x-icu"),
                Some("pg_catalog.\"x\"")
            ])))),
            [Some(Collation::named("pg_catalog.und-x-icu")), None]
        );
        assert_eq!(
            read_collations(&batch_with(Some(text([Some("public.\"x y\""), None])))),
            [Some(Collation::Unknown), None],
            "a name this crate cannot hold, and a NULL, are Unknown"
        );
        assert_eq!(
            read_collations(&batch()),
            [Some(Collation::Unknown), None],
            "a documentation view has no collation column"
        );
    }

    #[test]
    fn a_collation_column_that_is_not_text_is_refused_rather_than_read_as_unknown() {
        let wrong = batch_with(Some(Arc::new(BooleanArray::from(vec![true, false]))));
        let mut assembly = Assembly::new("test", DictionaryBounds::new(NonZeroU64::MAX, NonZeroU64::MAX));
        assert!(super::admit(&mut assembly, &wrong).is_err());
    }

    #[test]
    fn a_batch_is_billed_whole_against_the_byte_cap_before_a_row_is_read() {
        let size = u64::try_from(batch().get_array_memory_size()).expect("a batch size fits a u64");
        let cap = |bytes| NonZeroU64::new(bytes).expect("a batch is more than one byte");
        let dictionary = admitted(cap(size)).expect("a cap of exactly the batch's size admits it");
        let [orders] = dictionary.tables() else {
            panic!("one table: {dictionary:?}")
        };
        assert_eq!(orders.columns(), ["order_id", "amount"]);
        assert_eq!(orders.primary_key(), ["order_id"]);
        assert_eq!(
            admitted(cap(size - 1)).expect_err("one byte short refuses").to_string(),
            format!(
                "reading the dictionary failed: the dictionary stream reached the declared maximum of {} bytes",
                size - 1
            ),
        );

        let mut assembly = Assembly::new("test", DictionaryBounds::new(cap(1), cap(size - 1)));
        assert_eq!(
            super::admit(&mut assembly, &batch())
                .expect_err("the batch is billed before its rows are counted")
                .to_string(),
            format!(
                "reading the dictionary failed: the dictionary stream reached the declared maximum of {} bytes",
                size - 1
            ),
        );
    }
}
