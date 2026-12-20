#![forbid(unsafe_code)]
//! The byte budget an adapter is opened with reaches the read path of a real server's stream.
//!
//! Same tier and absence handling as `tests/raw.rs`: a venue that provisions the tier runs the cell,
//! and a machine with none writes `NOT RUN` and the reason to stderr.
//!
//! **What it holds:** a stream past the budget `AdbcPostgres::new` was given is refused through the
//! port's `execute_raw`. **What it does not hold:** the certified `execute` and the partition reads,
//! which read the same field; those are covered by the unit cells in `src/adbc/budget_tests.rs` and
//! by reading, not by a tier cell.

#[cfg(test)]
mod budget {
    use core::num::NonZeroUsize;
    use std::path::Path;

    use sutura_conformance::corpus;
    use sutura_dev::provisioned::{self, Provisioned};
    use sutura_domain::raw::RawStatement;
    use sutura_domain::warehouse::{ResultBudget, UnannouncedBatch, Warehouse as _};
    use sutura_exec_postgres::PostgresError;
    use sutura_exec_postgres::adbc::{AdbcError, AdbcPostgres, Channel, PostgresDriver};
    use sutura_exec_postgres::fixture::FixtureCredential;

    const BUDGET_BYTES: usize = 1024;

    fn open(budget: ResultBudget) -> Option<AdbcPostgres> {
        let endpoint = match provisioned::here(Path::new(env!("CARGO_MANIFEST_DIR")), "postgres") {
            Provisioned::At(endpoint) => endpoint,
            Provisioned::Skipped(absent) => {
                eprintln!("budget: NOT RUN - {absent}");
                return None;
            }
        };
        let credential = FixtureCredential::from_env().unwrap_or_else(|unconfigured| panic!("{unconfigured}"));
        let conninfo = credential
            .conninfo(&corpus::source(), endpoint.host(), endpoint.port(), Channel::Plaintext)
            .unwrap_or_else(|e| panic!("no connection string for the tier at {endpoint}: {e}"));
        Some(
            AdbcPostgres::new(
                corpus::source(),
                corpus::posture(),
                PostgresDriver::from_host().expect("the tier is up, so a driver is named"),
                conninfo,
                budget,
            )
            .unwrap_or_else(|e| panic!("postgres did not open at {endpoint}: {e}")),
        )
    }

    #[test]
    fn a_stream_past_the_budget_the_adapter_was_opened_with_is_refused() {
        let budget = ResultBudget::of_bytes(NonZeroUsize::new(BUDGET_BYTES).expect("a kibibyte is positive"));
        let Some(warehouse) = open(budget) else { return };
        let statement = RawStatement::parse("select generate_series(1, 20000)").expect("a test statement is a statement");
        let refused = warehouse
            .execute_raw(&statement, &corpus::presented(), corpus::deadline())
            .expect("this adapter accepts a raw statement")
            .expect_err("twenty thousand rows cost more than a kibibyte");
        assert!(
            matches!(
                refused,
                PostgresError::Adbc {
                    cause: AdbcError::Unannounced(UnannouncedBatch::OverBudget {
                        most_bytes: BUDGET_BYTES
                    })
                }
            ),
            "{refused:?}"
        );
    }
}
