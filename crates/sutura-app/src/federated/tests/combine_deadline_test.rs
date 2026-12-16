//! The served question's deadline reaches the combiner, and a combine that ran out of it is the
//! deadline refusal naming that budget - not an internal failure and not a data-system outage.

use core::cell::Cell;
use core::time::Duration;

use super::*;
use sutura_domain::plan::federated::{FederatedAnswerRefusal, FederatedPlan, FederationCombiner, Legs};

/// Why [`RunsOut`] did not answer.
#[derive(Debug, thiserror::Error)]
#[error("the combine waited past the caller's deadline")]
struct Waited;

/// A combiner that keeps the deadline it was handed and fails reading as that deadline passing.
#[derive(Default)]
struct RunsOut {
    handed: Cell<Option<Deadline>>,
}

impl FederationCombiner for RunsOut {
    type Error = Waited;

    fn combine(
        &self,
        _plan: &FederatedPlan,
        _legs: Legs<'_>,
        _working_set_bytes: u64,
        deadline: Deadline,
    ) -> Result<ResultBatches, Self::Error> {
        self.handed.set(Some(deadline));
        Err(Waited)
    }

    fn deadline_exceeded(&self, _error: &Self::Error) -> bool {
        true
    }

    fn working_set_exhausted(&self, _error: &Self::Error) -> Option<u64> {
        None
    }

    fn answer_not_well_formed(&self, _error: &Self::Error) -> Option<FederatedAnswerRefusal> {
        None
    }

    fn workers_not_ready(&self, _error: &Self::Error) -> Option<sutura_domain::plan::WorkersShort> {
        None
    }

    fn node_lost(&self, _error: &Self::Error) -> bool {
        false
    }
}

/// `federated_plan()` answered through `combiner` under `deadline`, over the two leg fakes.
fn answered_under(combiner: &RunsOut, deadline: Deadline) -> ToolOutcome {
    let source = |name| SourceName::parse(name).expect("a test source");
    let warehouses = Warehouses::of(crate::tests_support::LegsWarehouse::answering(
        source("facts"),
        shared(),
        federated_fact_rows(),
    ))
    .and(crate::tests_support::LegsWarehouse::answering(
        source("geo"),
        shared(),
        federated_lookup_rows(),
    ))
    .expect("two sources, one registry");
    answer_federated(
        (&bundle(), PinnedSchemas::default().digest()),
        &federated_plan(),
        &asked_by_a_person(),
        &crate::tests_support::CountingBroker::default(),
        &warehouses,
        combiner,
        FEDERATED_BUDGET,
        deadline,
        &SpendLedger::no_budget(),
        sutura_domain::plan::Ceilings::DEFAULT,
    )
    .expect("a combine that ran out of time is a refusal, never an error")
    .into_outcome()
}

#[test]
fn a_combine_that_ran_out_of_the_deadline_is_refused_naming_its_budget() {
    let deadline = Deadline::opened_at(
        Instant::now(),
        Budget::parse(Duration::from_secs(7)).expect("seven seconds is a budget"),
    );
    let outcome = answered_under(&RunsOut::default(), deadline);
    insta::assert_debug_snapshot!(outcome, @"
    Refusal {
        reason: DeadlineExceeded {
            budget_seconds: 7,
        },
    }
    ");
}

#[test]
fn the_combiner_is_handed_the_very_deadline_the_question_runs_under() {
    let deadline = test_deadline();
    let combiner = RunsOut::default();
    drop(answered_under(&combiner, deadline));
    assert_eq!(combiner.handed.get(), Some(deadline));
}
