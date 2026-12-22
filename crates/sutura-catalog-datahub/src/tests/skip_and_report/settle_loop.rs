//! The settle loop's bound and its three ways out, over an assembly that names what a test says.

use std::cell::Cell;

use sutura_domain::catalog::Definitions;
use sutura_domain::knowledge::{Knowledge, KnowledgeInput};

use super::*;
use crate::settle::{Exclusions, settle_with};
use crate::{Content, DataHubError};

type Cause = InconsistentDefinitions;

fn metric(index: usize) -> MetricName {
    MetricName::parse(format!("metric_{index}")).expect("a test name is a name")
}

fn names(index: usize) -> DataHubError {
    DataHubError::Inconsistent {
        cause: Cause::NoGrains { metric: metric(index) },
    }
}

fn empty_content() -> Content {
    let definitions = Definitions::assemble(Vec::new(), Vec::new(), Vec::new()).expect("no definitions assemble");
    let knowledge = Knowledge::assemble(&definitions, KnowledgeInput::none()).expect("no knowledge assembles");
    (definitions, knowledge)
}

/// Every call names a metric not named before, so each round makes progress until `allowed` is spent.
#[test]
fn a_load_is_refused_once_it_has_left_out_all_it_may() {
    let calls = Cell::new(0);
    let outcome = settle_with(false, 3, |_| {
        calls.set(calls.get() + 1);
        Err(names(calls.get()))
    });
    assert_eq!(calls.get(), 4, "one assembly more than the names it may leave out");
    assert!(matches!(outcome, Err(DataHubError::Reassembly { .. })), "{outcome:?}");
}

#[test]
fn a_load_that_settles_inside_its_bound_loads() {
    let calls = Cell::new(0);
    let outcome = settle_with(false, 3, |excluded| {
        calls.set(calls.get() + 1);
        if excluded.metric(&metric(3)).is_some() {
            return Ok((empty_content(), Vec::new()));
        }
        Err(names(calls.get()))
    });
    assert_eq!(calls.get(), 4);
    assert!(outcome.is_ok(), "{outcome:?}");
}

#[test]
fn a_cause_that_repeats_is_a_stalled_load_and_not_another_round() {
    let calls = Cell::new(0);
    let outcome = settle_with(false, 100, |_| {
        calls.set(calls.get() + 1);
        Err(names(0))
    });
    assert_eq!(calls.get(), 2, "the second assembly names what the first left out");
    assert!(matches!(outcome, Err(DataHubError::Reassembly { .. })), "{outcome:?}");
}

#[test]
fn a_cause_no_record_explains_refuses_the_load_with_itself() {
    let calls = Cell::new(0);
    let outcome = settle_with(false, 100, |_| {
        calls.set(calls.get() + 1);
        Err(DataHubError::Inconsistent {
            cause: Cause::DefinitionsTooLarge {
                bytes: 2,
                limit: 1,
                columns: 1,
                descriptions: 1,
                metric_prose: 0,
            },
        })
    });
    assert_eq!(calls.get(), 1);
    assert!(
        matches!(
            outcome,
            Err(DataHubError::Inconsistent {
                cause: Cause::DefinitionsTooLarge { .. }
            })
        ),
        "{outcome:?}"
    );
}

#[test]
fn strict_assembles_once_and_returns_the_first_cause() {
    let calls = Cell::new(0);
    let outcome = settle_with(true, 100, |_| {
        calls.set(calls.get() + 1);
        Err(names(0))
    });
    assert_eq!(calls.get(), 1);
    assert!(
        matches!(
            outcome,
            Err(DataHubError::Inconsistent {
                cause: Cause::NoGrains { .. }
            })
        ),
        "{outcome:?}"
    );
}

/// What a load may leave out is what it holds: one name per metric and per relationship.
#[test]
fn a_load_may_leave_out_as_many_names_as_it_holds_metrics_and_relationships() {
    let base = corpus();
    let snapshot = Snapshot::new(
        base.datasets().to_vec(),
        base.relationships().to_vec(),
        vec![revenue_metric(), revenue_metric()],
    );
    assert_eq!(Exclusions::allowed(&snapshot), 3);
}
