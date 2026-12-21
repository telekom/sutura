//! A local catalog that declares `answer_label:`, answered on each data system that can run it.
//!
//! The catalog holds a metric and a dimension that are both named `period` and answer under other
//! labels, and a metric and a dimension that declare none. A question asks for each by its name. The
//! answer carries the label, beside the time bucket's own `period` column, and a name that declares
//! no label answers under itself as before.
//!
//! Each cell asserts the exact columns and rows, so a column named by the entry's name where the
//! label belongs, or the bucket where an entry's `period` belongs, fails the cell.
//!
//! **Where it runs.** Seven data systems are registered. `DataFusion` and `DuckDB` have a row, offline.
//! The other five arms are empty: no tier is provisioned on the host that wrote this, so a Postgres or
//! `ClickHouse` row would have been unmeasured, and the other engines' rows belong to a later
//! conformance run. `BigQuery` and Oracle read only the tables their CI jobs provision, and Cube takes
//! no table of its own.
//!
//! **The limit:** a green row shows that the label reaches the answer through the plan and the
//! generator on that engine. It does not show that every engine accepts every label the grammar
//! allows: a label is an identifier of at most 63 ASCII bytes, and these two are short.

use std::path::{Path, PathBuf};

use sutura_app::{Answered, SpendLedger, Warehouses, answer, verify_and_validate};
use sutura_domain::model::TableName;
use sutura_domain::plan::Ceilings;
use sutura_domain::query::{Query, ToolOutcome};
use sutura_domain::warehouse::{Real, RowSet, Value};

use crate::adapters::{DataSystemUnderTest, a_caller, deadline, runs_here, shared_credential, source};
use crate::shared::chain;

const MODEL: &str =
    "---\nkind: model\nname: sales\nsource: local\ntable: sales\ncolumns: [day, region, kind, amount]\n---\nSales.\n";

/// Two metrics over one model with the same two dimensions. The `period` dimension answers as
/// `period_kind` on both, as one dimension name has one label catalog-wide.
fn metric(name: &str, label: Option<&str>) -> String {
    let label = label.map_or_else(String::new, |label| format!("answer_label: {label}\n"));
    format!(
        "---\nkind: metric\nname: {name}\n{label}model: sales\nmeasure:\n  simple: {{ aggregate: sum, column: amount }}\ntime_column: day\n\
         grains: [month]\ndimensions:\n  - name: period\n    column: kind\n    answer_label: period_kind\n  - name: region\n    column: region\n\
         audience: open\n---\nTotal sold.\n"
    )
}

const ROWS: &str = "day,region,kind,amount\n2026-05-30,east,a,1000.0\n2026-06-03,east,a,10.5\n2026-06-10,east,b,5.0\n\
                    2026-06-15,west,a,7.25\n2026-07-02,east,a,100.0\n";

fn question(metrics: &str, dimensions: &str) -> Query {
    serde_norway::from_str(&format!(
        "metrics: [{metrics}]\ngrain: month\nrange:\n  start: 2026-06-01\n  end: 2026-07-01\ndimensions: [{dimensions}]\n"
    ))
    .expect("a fixture question is a question")
}

fn scratch(system: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("answer-label-{system}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&dir));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("could not create {}: {e}", dir.display()));
    dir
}

fn write(dir: &Path, file: &str, text: &str) -> PathBuf {
    let path = dir.join(file);
    std::fs::write(&path, text).unwrap_or_else(|e| panic!("could not write {}: {e}", path.display()));
    path
}

/// `query` over the labelled catalog on `W`, in a scratch directory of the cell's own, or `None` where
/// `W` has no venue here.
fn answered_on<W>(cell: &str, query: &Query) -> Option<Result<RowSet, String>>
where
    W: DataSystemUnderTest + Sync,
    W::Error: Send,
{
    if !runs_here::<W>() {
        return None;
    }
    let dir = scratch(&format!("{}-{cell}", W::NAME));
    write(&dir, "sales.md", MODEL);
    write(&dir, "period.md", &metric("period", Some("period_value")));
    write(&dir, "revenue.md", &metric("revenue", None));
    let csv = write(&dir, "sales.csv", ROWS);
    let pinned = W::bundle_over(&dir);
    let table = TableName::parse("sales").expect("a fixture table is a table");
    let warehouses = Warehouses::of(W::open_on(source(), vec![(table, csv)]));
    let validated = verify_and_validate(pinned, &warehouses).expect("a catalog with no anchor validates");
    let outcome = answer(
        &validated,
        query,
        &a_caller(),
        &shared_credential(),
        &warehouses,
        &sutura_exec_datafusion::DataFusionCombiner::new().expect("a combiner builds"),
        1 << 30,
        deadline(),
        &SpendLedger::no_budget(),
        Ceilings::DEFAULT,
    )
    .map(Answered::into_outcome);
    drop(std::fs::remove_dir_all(&dir));
    Some(match outcome {
        Ok(ToolOutcome::Answer { rows, .. }) => Ok(rows),
        Ok(refused @ ToolOutcome::Refusal { .. }) => Err(format!("{refused:?}")),
        Err(error) => Err(chain(&error)),
    })
}

fn rows(columns: [&str; 3], cells: [(&str, f64); 2]) -> RowSet {
    let text = |raw: &str| Value::Text(String::from(raw));
    let sum = |value: f64| Value::Real(Real::parse(value).expect("a fixture sum is finite"));
    RowSet::new(
        columns.map(String::from).to_vec(),
        cells
            .iter()
            .map(|&(key, total)| vec![text(key), text("2026-06-01"), sum(total)])
            .collect(),
    )
    .expect("the fixture rows are rectangular")
}

/// A metric and a dimension that are both named `period`, answered under their labels.
fn expected_labelled() -> RowSet {
    rows(["period_kind", "period", "period_value"], [("a", 17.75), ("b", 5.0)])
}

/// An entry that declares no label, answered under its name.
fn expected_unlabelled() -> RowSet {
    rows(["region", "period", "revenue"], [("east", 15.5), ("west", 7.25)])
}

/// One cell of the data-system axis: an empty arm per system that has no row, and one `mod` per system
/// that has, so each test carries the system's name.
macro_rules! data_system {
    (postgres, $warehouse:ty) => {};
    (clickhouse, $warehouse:ty) => {};
    (oracle, $warehouse:ty) => {};
    (bigquery, $warehouse:ty) => {};
    (cube, $warehouse:ty) => {};
    ($name:ident, $warehouse:ty) => {
        mod $name {
            type Warehouse = $warehouse;

            #[test]
            fn a_metric_and_a_dimension_named_period_answer_under_their_labels_at_the_native_engine() {
                let Some(read) = super::answered_on::<Warehouse>("labelled", &super::question("period", "period")) else {
                    return;
                };
                assert_eq!(read, Ok(super::expected_labelled()));
            }

            #[test]
            fn an_entry_that_declares_no_label_answers_under_its_name_at_the_native_engine() {
                let Some(read) = super::answered_on::<Warehouse>("unlabelled", &super::question("revenue", "region")) else {
                    return;
                };
                assert_eq!(read, Ok(super::expected_unlabelled()));
            }
        }
    };
}

crate::adapters::registered!(data_systems: data_system);
