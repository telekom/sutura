use std::cell::{Cell, RefCell};

use super::{Arm, DrillAcrossPlan, joined, joined_over_two_facts, local};
use crate::plan::federated::{ExecuteError, FederationCombiner, LegRunner, Legs};
use crate::plan::{ArmLegs, DrillAcrossCombiner, LegPlan, NothingCombined, RefusingCombiner};
use crate::warehouse::deadline::{Budget, Deadline};
use crate::warehouse::{ResultBatches, arrow::of_rows};

/// A deadline no test here comes near: none of them is about time.
fn deadline() -> Deadline {
    Deadline::opened_at(
        std::time::Instant::now(),
        Budget::parse(std::time::Duration::from_secs(60)).expect("sixty seconds is a budget"),
    )
}

fn batches() -> ResultBatches {
    of_rows(&[String::from("x")], &[]).expect("an empty result of one column is well formed")
}

/// Records each leg it runs, and fails `fail_on` when there is one, whatever its place in the run.
struct Runner {
    ran: RefCell<Vec<LegPlan>>,
    fail_on: Option<LegPlan>,
}

impl Runner {
    fn answering() -> Self {
        Self {
            ran: RefCell::default(),
            fail_on: None,
        }
    }

    /// Fails the leg equal to `leg`, so a leg both arms hold, as their lookup, cannot be targeted.
    fn failing_on(leg: &LegPlan) -> Self {
        Self {
            fail_on: Some(leg.clone()),
            ..Self::answering()
        }
    }
}

impl LegRunner for Runner {
    type Error = usize;

    fn run(&self, leg: &LegPlan) -> Result<ResultBatches, Self::Error> {
        let mut ran = self.ran.borrow_mut();
        ran.push(leg.clone());
        if self.fail_on.as_ref() == Some(leg) {
            return Err(ran.len());
        }
        Ok(batches())
    }
}

/// Records the shape of every arm it is handed, and the ceiling.
#[derive(Default)]
struct Recording {
    shapes: RefCell<Vec<&'static str>>,
    merges: Cell<usize>,
    ceiling: Cell<u64>,
}
impl FederationCombiner for Recording {
    type Error = NothingCombined;
    fn combine(&self, _: &super::FederatedPlan, _: Legs<'_>, _: u64, _: Deadline) -> Result<ResultBatches, Self::Error> {
        Err(NothingCombined)
    }
    fn working_set_exhausted(&self, _: &Self::Error) -> Option<u64> {
        None
    }
    fn answer_not_well_formed(&self, _: &Self::Error) -> Option<crate::plan::FederatedAnswerRefusal> {
        None
    }
    fn workers_not_ready(&self, _: &Self::Error) -> Option<crate::plan::WorkersShort> {
        None
    }
    fn node_lost(&self, _: &Self::Error) -> bool {
        false
    }
}
impl DrillAcrossCombiner for Recording {
    fn merge(
        &self,
        _: &DrillAcrossPlan,
        arms: &[ArmLegs<'_>],
        working_set_bytes: u64,
        _: Deadline,
    ) -> Result<ResultBatches, Self::Error> {
        self.merges.set(self.merges.get() + 1);
        self.ceiling.set(working_set_bytes);
        self.shapes.borrow_mut().extend(arms.iter().map(|arm| match arm {
            ArmLegs::Joined(legs) if legs.second_fact().is_some() => "joined with a second fact",
            ArmLegs::Joined(_) => "joined",
            ArmLegs::Local { .. } => "local",
        }));
        Ok(batches())
    }
}

fn joined_arm(plan: &DrillAcrossPlan, at: usize) -> &super::FederatedPlan {
    match plan.arms().iter().nth(at).expect("the plan has the arm") {
        Arm::Joined(joined) => joined,
        Arm::Local(_) => panic!("arm {at} is joined"),
    }
}

fn two_facts_twice() -> DrillAcrossPlan {
    DrillAcrossPlan::new(
        joined_over_two_facts("revenue", "2026-01-01", "2026-02-01"),
        joined_over_two_facts("usage", "2026-01-01", "2026-02-01"),
        Vec::new(),
    )
    .expect("two arms over one key set")
}

#[test]
fn every_leg_runs_once_in_the_plans_order_and_the_merge_gets_each_arm_in_its_own_shape() {
    let plan = DrillAcrossPlan::new(joined("revenue"), local("usage"), Vec::new()).expect("two arms over one key set");
    let (runner, combiner) = (Runner::answering(), Recording::default());
    combiner
        .execute_across(&plan, &runner, 4096, deadline())
        .expect("every leg answers");
    let expected: Vec<LegPlan> = plan.legs().into_iter().cloned().collect();
    assert_eq!(*runner.ran.borrow(), expected);
    assert_eq!(*combiner.shapes.borrow(), ["joined", "local"]);
    assert_eq!((combiner.merges.get(), combiner.ceiling.get()), (1, 4096));
}

#[test]
fn a_second_fact_runs_in_its_arms_legs_order_and_reaches_the_merge() {
    let plan = two_facts_twice();
    let (runner, combiner) = (Runner::answering(), Recording::default());
    combiner
        .execute_across(&plan, &runner, 1, deadline())
        .expect("every leg answers");
    let expected: Vec<LegPlan> = plan.legs().into_iter().cloned().collect();
    assert_eq!(expected.len(), 6);
    assert_eq!(*runner.ran.borrow(), expected);
    assert_eq!(*combiner.shapes.borrow(), ["joined with a second fact"; 2]);
}

#[test]
fn the_first_leg_to_fail_ends_the_run_before_a_later_leg_or_the_merge() {
    let plan = DrillAcrossPlan::new(joined("revenue"), local("usage"), Vec::new()).expect("two arms over one key set");
    let runner = Runner::failing_on(joined_arm(&plan, 0).lookups().legs()[0].leg());
    let combiner = Recording::default();
    let failure = combiner
        .execute_across(&plan, &runner, 1, deadline())
        .expect_err("the second leg fails");
    assert!(matches!(failure, ExecuteError::Leg(2)), "{failure:?}");
    assert_eq!(runner.ran.borrow().len(), 2);
    assert_eq!(combiner.merges.get(), 0);
}

#[test]
fn a_failing_second_fact_ends_the_run_before_a_later_arm_or_the_merge() {
    let plan = two_facts_twice();
    let second_fact = joined_arm(&plan, 0).second_fact().expect("the first arm has a second fact");
    let runner = Runner::failing_on(second_fact);
    let combiner = Recording::default();
    let failure = combiner
        .execute_across(&plan, &runner, 1, deadline())
        .expect_err("the second fact fails");
    assert!(matches!(failure, ExecuteError::Leg(2)), "{failure:?}");
    assert_eq!(runner.ran.borrow().len(), 2);
    assert_eq!(combiner.merges.get(), 0);
}

#[test]
fn a_failing_fact_of_a_later_arm_ends_the_run_before_its_lookup_and_second_fact_or_the_merge() {
    let plan = two_facts_twice();
    let runner = Runner::failing_on(joined_arm(&plan, 1).fact());
    let combiner = Recording::default();
    let failure = combiner
        .execute_across(&plan, &runner, 1, deadline())
        .expect_err("the later arm's fact fails");
    assert!(matches!(failure, ExecuteError::Leg(4)), "{failure:?}");
    assert_eq!(runner.ran.borrow().len(), 4);
    assert_eq!(combiner.merges.get(), 0);
}

#[test]
fn a_merge_that_fails_is_the_combine_error_after_every_leg_ran() {
    let plan = DrillAcrossPlan::new(joined("revenue"), local("usage"), Vec::new()).expect("two arms over one key set");
    let runner = Runner::answering();
    let failure = RefusingCombiner
        .execute_across(&plan, &runner, 1, deadline())
        .expect_err("the refusing combiner merges nothing");
    assert!(matches!(failure, ExecuteError::Combine(NothingCombined)), "{failure:?}");
    assert_eq!(runner.ran.borrow().len(), 3);
}
