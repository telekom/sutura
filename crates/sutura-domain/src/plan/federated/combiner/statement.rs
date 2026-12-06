//! The SQL tool's question to the combiner: one caller statement over the tables of the sources
//! `tools.run_sql` lists, planned by the engine, each source's part run through the raw port.
//!
//! A port beside [`super::FederationCombiner::combine`] and not a second trait, because the engine
//! that cuts a statement is the one that joins its legs, and a deployment holds one. The combiner
//! holds no credential and runs no leg itself: it hands each leg's statement to [`StatementLegs`],
//! which the application implements over `Warehouse::execute_raw`, and plans over the rows that came
//! back.

use std::collections::BTreeSet;

use arrow_schema::SchemaRef;

use crate::catalog::PrefilterIneligible;
use crate::model::{ModelName, QualifiedTable, SourceName};
use crate::raw::{RawStatement, SqlConstruct};
use crate::warehouse::RawRows;
use crate::warehouse::deadline::Deadline;
use crate::warehouse::schema::TypeDialect;

/// One table a statement may read: a model's table on a listed source, typed by its pinned schema.
#[derive(Debug, Clone)]
pub struct StatementTable {
    source: SourceName,
    table: QualifiedTable,
    dialect: TypeDialect,
    schema: SchemaRef,
}

/// A caller-visible table name retained for discovery but deliberately absent from execution.
#[derive(Debug, Clone)]
pub struct MetadataOnlyTable {
    model: ModelName,
    table: QualifiedTable,
}

impl MetadataOnlyTable {
    /// The visible model and physical path that has no executable source.
    #[must_use]
    pub const fn new(model: ModelName, table: QualifiedTable) -> Self {
        Self { model, table }
    }

    /// The visible model name.
    #[must_use]
    pub const fn model(&self) -> &ModelName {
        &self.model
    }

    /// The physical path the SQL statement may name.
    #[must_use]
    pub const fn table(&self) -> &QualifiedTable {
        &self.table
    }
}

impl StatementTable {
    /// A table at `source`, read in that source's `dialect`, with the columns `schema` pins.
    #[must_use]
    pub const fn new(source: SourceName, table: QualifiedTable, dialect: TypeDialect, schema: SchemaRef) -> Self {
        Self {
            source,
            table,
            dialect,
            schema,
        }
    }

    /// The source the table lives at.
    #[must_use]
    pub const fn source(&self) -> &SourceName {
        &self.source
    }

    /// The table's path at its source, which is the name a caller writes.
    #[must_use]
    pub const fn table(&self) -> &QualifiedTable {
        &self.table
    }

    /// The source's dialect, which a leg's statement is written in.
    #[must_use]
    pub const fn dialect(&self) -> TypeDialect {
        self.dialect
    }

    /// The table's pinned columns.
    #[must_use]
    pub const fn schema(&self) -> &SchemaRef {
        &self.schema
    }
}

/// What the SQL tool asks the combiner.
#[derive(Debug, Clone, Copy)]
pub struct StatementQuestion<'a> {
    statement: &'a RawStatement,
    tables: &'a [StatementTable],
    metadata_only: &'a [MetadataOnlyTable],
    federation_allowed: bool,
    working_set_bytes: u64,
    deadline: Deadline,
}

impl<'a> StatementQuestion<'a> {
    /// `statement` over `tables`, the local part of its plan under `working_set_bytes`, planning and
    /// the local part both stopped at `deadline`.
    #[must_use]
    pub const fn new(
        statement: &'a RawStatement,
        tables: &'a [StatementTable],
        federation_allowed: bool,
        working_set_bytes: u64,
        deadline: Deadline,
    ) -> Self {
        Self {
            statement,
            tables,
            metadata_only: &[],
            federation_allowed,
            working_set_bytes,
            deadline,
        }
    }

    /// Carries caller-visible discovery-only names for a typed refusal when raw SQL names one.
    #[must_use]
    pub const fn with_metadata_only(mut self, tables: &'a [MetadataOnlyTable]) -> Self {
        self.metadata_only = tables;
        self
    }

    /// The caller's statement.
    #[must_use]
    pub const fn statement(&self) -> &'a RawStatement {
        self.statement
    }

    /// Every table the caller may read.
    #[must_use]
    pub const fn tables(&self) -> &'a [StatementTable] {
        self.tables
    }

    /// Caller-visible discovery-only table names; never executable tables.
    #[must_use]
    pub const fn metadata_only(&self) -> &'a [MetadataOnlyTable] {
        self.metadata_only
    }

    /// `tools.run_sql.federation_allowed`. `false` refuses a plan over more than one source before
    /// any leg runs.
    #[must_use]
    pub const fn federation_allowed(&self) -> bool {
        self.federation_allowed
    }

    /// The working-set ceiling the local part of the plan runs under.
    #[must_use]
    pub const fn working_set_bytes(&self) -> u64 {
        self.working_set_bytes
    }

    /// The request's deadline, which planning and the local part stop at as each leg does.
    #[must_use]
    pub const fn deadline(&self) -> Deadline {
        self.deadline
    }
}

/// Whether a source part reads a column under a text policy, and where that policy runs.
///
/// Decides what a leg that ran past the deadline means: one that never read masked text is a slow
/// statement, and a filter on another column can narrow masking at its source ([`Self::AtSource`])
/// or the rows entering a local policy at Cube ([`Self::Locally`]). **The limit:** the engine reads it off the planned scans' projected
/// columns, so a column the planner pruned is not read, and a part that reads a policy column only to
/// project it is read all the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyRead {
    /// No column under a text policy is read.
    Unread,
    /// A column under a text policy is read and the source applies the policy, so the rows it
    /// answers are already masked and filtered.
    AtSource,
    /// A column under a text policy is read and the engine applies the policy to the rows after the
    /// leg answers, as at a Cube source. Supported conjuncts on columns without a policy reach Cube;
    /// the row cap counts the rows entering local masking and filtering.
    Locally,
}

impl PolicyRead {
    /// Whether the part reads a column under a text policy, wherever the policy runs.
    #[must_use]
    pub const fn is_read(self) -> bool {
        !matches!(self, Self::Unread)
    }
}

/// Runs the part of a statement one source answers, under the caller, through the raw port.
pub trait StatementLegs {
    /// Why a leg did not answer. The runner's own, and opaque to the combiner.
    type Stop;

    /// Readies every source the plan names, once, before any leg runs: the one mint of the call.
    ///
    /// # Errors
    ///
    /// [`Self::Stop`], and no leg runs.
    fn open(&mut self, sources: &BTreeSet<SourceName>) -> Result<(), Self::Stop>;

    /// Runs one leg's statement at its source.
    ///
    /// # Errors
    ///
    /// [`Self::Stop`], which ends the answer.
    fn run(&mut self, source: &SourceName, statement: &RawStatement) -> Result<RawRows, Self::Stop>;

    /// Runs one query-only plan's unparsed statement and its actual scan tables, with whether it
    /// reads a column under a text policy.
    ///
    /// The planner must have resolved every table and column against the request's scoped pinned
    /// schemas, with DDL, DML, other statements and table functions unavailable. This is a library
    /// trust contract; arbitrary text must use [`Self::run`] instead.
    ///
    /// # Errors
    ///
    /// [`Self::Stop`], which ends the answer.
    fn run_planned(
        &mut self,
        source: &SourceName,
        statement: &RawStatement,
        _tables: &BTreeSet<QualifiedTable>,
        _policy: PolicyRead,
        _ineligible: Option<PrefilterIneligible>,
    ) -> Result<RawRows, Self::Stop> {
        self.run(source, statement)
    }
}

/// Why a statement got no answer from the combiner.
#[derive(Debug)]
pub enum StatementStopped<S> {
    /// No table in the caller's admitted table set resolves the path.
    UnknownTable,
    /// The resolved name is a visible metadata-only model with no executable source.
    MetadataOnlyModel { model: ModelName },
    /// The caller's admitted schemas have no resolving column.
    UnknownColumn,
    /// A closed unsupported construct, without engine or source text.
    UnsupportedSyntax(SqlConstruct),
    /// A leg did not answer.
    Leg(S),
    /// The plan reads more than one source, and the tool does not federate. No leg ran.
    SpansMoreThanOneSource,
    /// The statement did not plan, was not a query, or a leg's rows did not fit its table. The
    /// engine's words name columns, so they reach the log and never this value.
    NotPlanned,
    /// A reference named its source explicitly (`source.schema.table`) and the statement still did
    /// not plan. The application answers this like [`Self::NotPlanned`] except for one thing it
    /// must refuse: falling back to the caller's original text against a single source, because
    /// that source-prefixed reference is not admission-checked text - sent verbatim, it would read
    /// `source.X` at a source that has no notion of `source` being a sutura concept.
    SourcePrefixRefused,
    /// The local part of the plan outgrew the working set.
    AnswerTooLarge,
    /// Planning or the local part of the plan ran past the request's deadline.
    DeadlineExceeded,
}

/// The combiner's answer to a statement: `None` where it plans none.
pub type StatementAnswer<S> = Option<Result<RawRows, StatementStopped<S>>>;
