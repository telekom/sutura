//! A source table named like the answer's `period` column, executed.
//!
//! Each cell builds its plan by hand and runs it through the data system's own port: the same
//! generator and the same adapter an answer takes. `period_table.rs` runs the same table from a
//! catalog document. The table holds a column of its own named `period` too, read as the dimension
//! `tier`, so a reference that resolved to the time bucket instead of the table would answer dates
//! under `tier`.
//!
//! **Which engines read the aliased statement.** `DataFusion` builds a logical plan and renders no
//! SQL, so its row is the reference the literal rows were written against, not a test of the alias.
//! `DuckDB`, Postgres and `ClickHouse` render it, and run it where a tier or the embedded engine
//! exists. `BigQuery` and Oracle run only in their CI jobs, each under a `Live-Cell:` trailer. Cube
//! renders no SQL and reads its own model, so it has no row. Foundry has no registered data system, so
//! its aliased text is checked by `sutura-sql` and never executed.
//!
//! **The limit:** a green row proves that the aliased statement is accepted and reads the right rows
//! on that engine. It does not prove the alias was needed there: with the pass switched off the
//! `DuckDB` row stays green, because `DuckDB` resolves the bare table name. Only an engine that lets a
//! select-list alias win over a table qualifier needs the alias. A green row for one shows the aliased
//! text works there. It shows the alias was needed only next to a red run with the pass switched off,
//! and no such run has happened.

use std::path::PathBuf;

use sutura_domain::calendar::{Date, TimeRange};
use sutura_domain::model::{Aggregate, ColumnName, DimensionName, Grain, MetricName, QualifiedTable, TableName, TableQualifier};
use sutura_domain::plan::{
    Executable, PlanBindings, PlanBucket, PlanColumn, PlanFilter, PlanKey, PlanMeasure, PlanPredicate, PlanTerm, PredicateOrigin,
    QueryPlan, ResultLabel, StatementTables,
};
use sutura_domain::warehouse::{ParamValue, Real, RowSet, Value, Warehouse};

use crate::adapters::{DataSystemUnderTest, deadline, presented, runs_here, source};
use crate::shared::chain;

/// The two spellings a table may take against the label `period`: the label's own and one that
/// differs in case only, which the generator folds the same way.
const SPELLINGS: [&str; 2] = ["period", "Period"];

/// A day outside June on each side of it, and the table's own `period` column beside the date.
const ROWS: &str = "day,period,amount\n2026-05-30,beta,1000.0\n2026-06-03,alpha,10.5\n2026-06-20,alpha,5.0\n\
                    2026-06-25,beta,7.25\n2026-07-02,alpha,100.0\n";

fn table(spelling: &str) -> TableName {
    TableName::parse(spelling).expect("a fixture table is a table")
}

fn csv(system: &str, spelling: &str) -> PathBuf {
    let dir =
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("table-alias-{system}-{spelling}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("could not create {}: {e}", dir.display()));
    let file = dir.join("rows.csv");
    std::fs::write(&file, ROWS).unwrap_or_else(|e| panic!("could not write {}: {e}", file.display()));
    file
}

/// June, summed by the table's own `period` column, read under the label `tier`.
fn plan(table: &TableName, qualifier: Option<TableQualifier>) -> QueryPlan {
    let column = |name: &str| PlanColumn::new(table.clone(), ColumnName::parse(name).expect("a fixture column is a column"));
    let date = |raw: &str| Date::parse(raw).expect("a fixture date is a date");
    let metric = MetricName::parse("revenue").expect("a fixture metric is a metric");
    let bindings = PlanBindings::parse(
        vec![
            PlanFilter::new(
                PredicateOrigin::Definition,
                PlanPredicate::AtOrAfter {
                    column: column("day"),
                    param: 0,
                },
            ),
            PlanFilter::new(
                PredicateOrigin::Definition,
                PlanPredicate::Before {
                    column: column("day"),
                    param: 1,
                },
            ),
        ],
        vec![ParamValue::Date(date("2026-06-01")), ParamValue::Date(date("2026-07-01"))],
    )
    .expect("two range bounds bind in placeholder order");
    QueryPlan::new(
        source(),
        metric.clone(),
        StatementTables::only(QualifiedTable::new(qualifier, table.clone())),
        PlanBucket::new(ResultLabel::bucket(), Grain::Month, column("day")),
        vec![PlanKey::new(
            ResultLabel::dimension(&DimensionName::parse("tier").expect("a fixture dimension is a dimension")),
            column("period"),
        )],
        PlanMeasure::Simple {
            term: PlanTerm::Aggregate {
                aggregate: Aggregate::Sum,
                column: column("amount"),
            },
        },
        ResultLabel::measure(&metric),
        bindings,
        TimeRange::new(date("2026-06-01"), date("2026-07-01")).expect("a fixture range is a range"),
    )
}

/// The answer to [`plan`]: the table's own value under `tier`, the bucket's date under `period`.
fn expected() -> RowSet {
    let tier = |name: &str| Value::Text(String::from(name));
    let june = || Value::Text(String::from("2026-06-01"));
    let sum = |value: f64| Value::Real(Real::parse(value).expect("a fixture sum is finite"));
    RowSet::new(
        ["tier", "period", "revenue"].map(String::from).to_vec(),
        vec![vec![tier("alpha"), june(), sum(15.5)], vec![tier("beta"), june(), sum(7.25)]],
    )
    .expect("the fixture rows are rectangular")
}

fn read<W>(warehouse: &W, plan: &QueryPlan) -> Result<RowSet, String>
where
    W: Warehouse,
{
    warehouse
        .execute(Executable::Query(plan), &presented(), deadline())
        .map_err(|e| chain(&e))?
        .to_rows()
        .map_err(|e| chain(&e))
}

/// `plan` over a table of that name on `W`, or `None` where `W` has no venue here.
fn reads_a_table_named<W>(spelling: &str) -> Option<Result<RowSet, String>>
where
    W: DataSystemUnderTest,
{
    if !runs_here::<W>() {
        return None;
    }
    let table = table(spelling);
    let warehouse = W::open_on(source(), vec![(table.clone(), csv(W::NAME, spelling))]);
    Some(read(&warehouse, &plan(&table, None)))
}

/// [`reads_a_table_named`] for `BigQuery`, which resolves no bare path and holds only the tables its
/// provisioning loaded.
///
/// So this loads the two tables itself, under their fixed names: a name carrying the run's suffix
/// would not fold to `period`. **The limit:** the dataset is shared, so a concurrent run replaces
/// the same two tables with the same rows, and each is left to the importer's 24-hour expiry.
fn reads_a_table_named_at_bigquery(spelling: &str) -> Option<Result<RowSet, String>> {
    type BigQuery = sutura_exec_bigquery::BigQueryWarehouse<sutura_exec_bigquery::adbc::AdbcBigQuery>;
    if !runs_here::<BigQuery>() {
        return None;
    }
    let (warehouse, qualifier) = crate::adapters::bigquery::bigquery_provisioned(source());
    let table = table(spelling);
    let path = QualifiedTable::new(Some(qualifier.clone()), table.clone());
    warehouse
        .load_fixture(&path, &csv(<BigQuery as DataSystemUnderTest>::NAME, spelling))
        .unwrap_or_else(|e| panic!("{path} did not load:\n{}", chain(&e)));
    Some(read(&warehouse, &plan(&table, Some(qualifier))))
}

/// One cell of the data-system axis. Each arm names its test, because a `Live-Cell:` trailer takes a
/// bare name and one shared name would take every system's row out of the offline run.
macro_rules! data_system {
    (oracle, $warehouse:ty) => {
        mod oracle {
            type Warehouse = $warehouse;
            include!("table_alias/oracle_engine.rs");
        }
    };
    (bigquery, $warehouse:ty) => {
        mod bigquery {
            include!("table_alias/bigquery_engine.rs");
        }
    };
    // Cube computes each metric from its own model and takes no table: there is nothing to alias.
    (cube, $warehouse:ty) => {};
    ($name:ident, $warehouse:ty) => {
        mod $name {
            type Warehouse = $warehouse;
            include!("table_alias/native_engine.rs");
        }
    };
}

crate::adapters::registered!(data_systems: data_system);
