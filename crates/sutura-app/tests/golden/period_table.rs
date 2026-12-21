//! A catalog whose source table is named `period`, loaded, planned and answered.
//!
//! `table_alias.rs` runs a hand-built plan over such a table. This runs the path a deployment takes:
//! a catalog document naming the table is loaded, a question is compiled against it, and the plan
//! executes on the data system. The table holds a column of its own named `period` too, read as the
//! dimension `tier`, so a qualifier that resolved to the time bucket would answer dates under `tier`.
//!
//! **Which data systems run it.** `DataFusion` and `DuckDB` run it anywhere; Postgres and `ClickHouse`
//! skip offline under a named exemption and run in the nix tiers of `just validate`. `BigQuery` and
//! Oracle have no cell here: each runs only in its own CI job, and `table_alias.rs` is the cell that
//! ran there. Foundry renders SQL and has no registered data system, so no cell executes it. Cube
//! takes no table and renders no SQL.
//!
//! **The limit:** a green row proves that the catalog loads and that the statement is accepted and
//! reads the right rows on that data system. It does not prove the alias was needed there; see
//! `table_alias.rs` for the one run that could show it.

use std::path::PathBuf;

use sutura_app::{SpendLedger, Warehouses, answer, verify_and_validate};
use sutura_domain::model::TableName;
use sutura_domain::plan::Ceilings;
use sutura_domain::query::{Query, ToolOutcome};

use crate::adapters::{DataSystemUnderTest, a_caller, deadline, runs_here, shared_credential, source};
use crate::shared::{chain, stable};

/// The two spellings a table may take against the label `period`: the label's own and one that
/// differs in case only, which the catalog and the generator both fold.
const SPELLINGS: [&str; 2] = ["period", "Period"];

const ROWS: &str = "day,period,amount\n2026-05-30,beta,1000.0\n2026-06-03,alpha,10.5\n2026-06-20,alpha,5.0\n\
                    2026-06-25,beta,7.25\n2026-07-02,alpha,100.0\n";

const QUESTION: &str = "metrics: [revenue]\ngrain: month\nrange:\n  start: 2026-06-01\n  end: 2026-07-01\ndimensions: [tier]\n";

/// June, grouped by the table's own `period` column read as `tier`, then the bucket and the sum.
const ANSWER: &str = "tier\tperiod\trevenue\n\
                      Text(alpha)\tText(2026-06-01)\tReal(1.550000000000e1)\n\
                      Text(beta)\tText(2026-06-01)\tReal(7.250000000000e0)";

fn model(table: &str) -> String {
    format!(
        "---\nkind: model\nname: sales\nsource: local\ntable: {table}\ncolumns:\n  \
         - {{ name: day, type: DATE, description: The day of the sale., nullable: false }}\n  \
         - {{ name: period, type: VARCHAR, description: The sales period's own name., nullable: false }}\n  \
         - {{ name: amount, type: DOUBLE, description: The amount sold., nullable: false }}\n---\nOne row per sale.\n"
    )
}

const METRIC: &str = "---\nkind: metric\nname: revenue\nmodel: sales\nmeasure:\n  simple: { aggregate: sum, column: amount }\n\
                      time_column: day\ngrains: [month]\ndimensions:\n  - name: tier\n    column: period\n    \
                      description: The sales period's own name.\naudience: open\n---\nThe amount sold.\n";

/// A catalog over a table named `spelling`, and the CSV that backs it, in a directory of their own.
fn on_disk(system: &str, spelling: &str) -> (PathBuf, PathBuf) {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("period-table-{system}-{spelling}-{}", std::process::id()));
    let catalog = dir.join("catalog");
    for (path, text) in [
        (catalog.join("models/sales.md"), model(spelling)),
        (catalog.join("metrics/revenue.md"), String::from(METRIC)),
        (dir.join("rows.csv"), String::from(ROWS)),
    ] {
        let parent = path.parent().expect("a fixture file has a directory");
        std::fs::create_dir_all(parent).unwrap_or_else(|e| panic!("could not create {}: {e}", parent.display()));
        std::fs::write(&path, text).unwrap_or_else(|e| panic!("could not write {}: {e}", path.display()));
    }
    (catalog, dir.join("rows.csv"))
}

/// The answer to [`QUESTION`] over a catalog naming a table `spelling` on `W`, as rows in the suite's
/// stable text, or `None` where `W` has no venue here.
fn answers_over_a_table_named<W>(spelling: &str) -> Option<String>
where
    W: DataSystemUnderTest + Sync,
    W::Error: Send,
{
    if !runs_here::<W>() {
        return None;
    }
    let (catalog, csv) = on_disk(W::NAME, spelling);
    let pinned = W::bundle_over(&catalog);
    let table = TableName::parse(spelling).expect("a fixture table is a table");
    let warehouse = Warehouses::of(W::open_on(source(), vec![(table, csv)]));
    let validated =
        verify_and_validate(pinned, &warehouse).unwrap_or_else(|e| panic!("the bundle was not fit to serve: {}", chain(&e)));
    let asked: Query = serde_norway::from_str(QUESTION).expect("the fixture question is a question");
    let answered = answer(
        &validated,
        &asked,
        &a_caller(),
        &shared_credential(),
        &warehouse,
        &sutura_exec_datafusion::DataFusionCombiner::new().expect("a combiner builds"),
        1 << 30,
        deadline(),
        &SpendLedger::no_budget(),
        Ceilings::DEFAULT,
    )
    .unwrap_or_else(|e| panic!("the question failed on {}: {}", W::NAME, chain(&e)));
    match answered.into_outcome() {
        ToolOutcome::Answer { ref rows, .. } => Some(stable(rows)),
        refused @ ToolOutcome::Refusal { .. } => panic!("the question was refused on {}: {refused:?}", W::NAME),
    }
}

/// One cell of the data-system axis, for the data systems that run here. Each arm names its test.
macro_rules! data_system {
    // Their live runs are `table_alias.rs`'s cells, which run only in their own CI jobs.
    (oracle, $warehouse:ty) => {};
    (bigquery, $warehouse:ty) => {};
    // Cube computes each metric from its own model and takes no table: there is nothing to alias.
    (cube, $warehouse:ty) => {};
    ($name:ident, $warehouse:ty) => {
        mod $name {
            #[test]
            fn a_catalog_naming_a_table_period_loads_and_answers() {
                for spelling in super::SPELLINGS {
                    let Some(answered) = super::answers_over_a_table_named::<$warehouse>(spelling) else {
                        return;
                    };
                    assert_eq!(
                        answered,
                        super::ANSWER,
                        "{} answered wrongly over a table named {spelling}",
                        <$warehouse as crate::adapters::DataSystemUnderTest>::NAME
                    );
                }
            }
        }
    };
}

crate::adapters::registered!(data_systems: data_system);
