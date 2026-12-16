//! Falsifiers for native work surviving its async receiver and for local physical-plan scope.

use std::sync::Arc;
use std::time::Duration;

use datafusion::arrow::array::Int64Array;
use datafusion::arrow::datatypes::{DataType, Field, Schema, SchemaRef};
use datafusion::arrow::record_batch::RecordBatch;
use datafusion::catalog::{Session, TableProvider};
use datafusion::datasource::MemTable;
use datafusion::error::DataFusionError;
use datafusion::logical_expr::{Expr, TableType};
use datafusion::physical_plan::ExecutionPlan;
use datafusion::physical_plan::empty::EmptyExec;
use datafusion::prelude::{SessionConfig, SessionContext};
use futures_util::{StreamExt as _, poll};
use sutura_domain::model::SourceName;
use sutura_domain::warehouse::ResultBatches;
use sutura_domain::warehouse::deadline::{Budget, Deadline};
use sutura_domain::warehouse::execution::{Execution, PlanStage};

use super::{CaptureDistributed, Stopped, SubmissionCapture, TaskReceiptBudget, completed, executing};
use crate::pool::WorkingSet;

/// A deadline opened now with `seconds` to spend.
fn within(seconds: u64) -> Deadline {
    Deadline::opened_at(
        std::time::Instant::now(),
        Budget::parse(Duration::from_secs(seconds)).expect("a positive budget"),
    )
}

fn facts(source: &str) -> ResultBatches {
    ResultBatches::none_under(Arc::new(Schema::empty())).with_execution(Execution::DataFusion {
        source: Some(SourceName::parse(source).expect("a fixture source is valid")),
        stage: PlanStage::Files,
        logical_plan: String::from("fixture zero-row native submission"),
    })
}

fn slot(source: &str, budget: Arc<TaskReceiptBudget>) -> SubmissionCapture {
    SubmissionCapture::new(SourceName::parse(source).expect("a fixture source is valid"), budget)
}

#[test]
fn worker_capture_waits_for_native_work_after_its_async_receiver_is_dropped() {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a fixture runtime builds")
        .block_on(async {
            let budget = Arc::new(TaskReceiptBudget::new(2, 4096));
            let capture = slot("native_source", Arc::clone(&budget));
            let reading = capture.for_read();
            let native_capture = reading.clone();
            let (started_tx, started_rx) = tokio::sync::oneshot::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            #[expect(
                clippy::disallowed_methods,
                reason = "a lifetime falsifier controls a blocking fake with no request span"
            )]
            let native = tokio::task::spawn_blocking(move || {
                let recording = native_capture.begin().expect("the native submission begins");
                started_tx.send(()).expect("the receiver waits for native start");
                release_rx.recv().expect("the fake source is released");
                recording.complete(&mut facts("native_source")).expect("the actual facts fit");
            });
            let receiver = tokio::spawn(native);
            started_rx.await.expect("the native closure is running");
            receiver.abort();
            assert!(receiver.await.expect_err("the async receiver was aborted").is_cancelled());
            capture.seal();
            let mut finished = Box::pin(capture.finish());
            let pending_before_release = poll!(&mut finished).is_pending();
            release_tx.send(()).expect("the blocking closure still holds its receiver");
            assert!(pending_before_release, "stream drop must not finalize running native work");
            let captured = tokio::time::timeout(Duration::from_secs(10), finished)
                .await
                .expect("released native work finishes")
                .expect("finalized capture succeeds");
            assert_eq!(captured, vec![(0, facts("native_source").take_executions())]);
            reading.require_recorded().expect("the successful read supplied its facts");
            assert!(
                capture.for_read().require_recorded().is_err(),
                "one read cannot cover another"
            );
            assert!(capture.begin().is_err(), "sealed capture admits no late native work");

            let abandoned = slot("source", Arc::new(TaskReceiptBudget::new(1, 4096)));
            drop(abandoned.begin().expect("a submission starts"));
            abandoned.seal();
            assert!(abandoned.finish().await.is_err(), "a dropped native guard is incomplete");
            let first = slot("other_source", Arc::clone(&budget));
            first
                .begin()
                .expect("one task record remains")
                .complete(&mut facts("other_source"))
                .expect("facts fit");
            let second = slot("source", budget);
            assert!(second.begin().is_err(), "all leaves share the task count bound");
            let foreign = slot("expected_source", Arc::new(TaskReceiptBudget::new(1, 4096)));
            assert!(
                foreign
                    .begin()
                    .expect("a submission starts")
                    .complete(&mut facts("foreign_source"))
                    .is_err()
            );
            foreign.seal();
            assert!(foreign.finish().await.is_err(), "foreign source facts cannot finalize");
            let too_small = slot("source", Arc::new(TaskReceiptBudget::new(1, 1)));
            assert!(
                too_small
                    .begin()
                    .expect("a submission starts")
                    .complete(&mut facts("source"))
                    .is_err()
            );
            too_small.seal();
            assert!(too_small.finish().await.is_err(), "overflow cannot produce an empty success");
        });
}

#[test]
fn worker_capture_refuses_a_stalled_leaf_rather_than_waiting_forever() {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("a fixture runtime builds")
        .block_on(async {
            let budget = Arc::new(TaskReceiptBudget::new(1, 4096));
            let capture = slot("stalled_source", budget);
            let recording = capture.begin().expect("a submission starts");
            capture.seal();
            let failure = tokio::time::timeout(Duration::from_secs(10), capture.finish())
                .await
                .expect("the stall bound must fire well inside this test's own outer timeout")
                .expect_err("a leaf whose native work never signals must not be waited on forever");
            assert!(format!("{failure}").contains("stalled"), "{failure}");
            drop(recording);
        });
}

#[test]
fn worker_capture_accepts_only_a_witnessed_local_plan_without_worker_receipts() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a fixture runtime builds")
        .block_on(async {
            let context = SessionContext::new_with_config(SessionConfig::new().with_extension(Arc::new(CaptureDistributed)));
            let frame = context.sql("SELECT 7 AS n").await.expect("a constant plans");
            let working_set = WorkingSet::of_bytes(core::num::NonZeroUsize::new(1 << 20).expect("a positive bound"));
            let (mut stream, capture) = executing(frame, working_set, within(60))
                .await
                .expect("the local physical plan is witnessed");
            assert!(capture.is_none());
            let mut rows = 0;
            while let Some(batch) = stream.next().await {
                rows += batch.expect("a constant executes").num_rows();
            }
            drop(stream);
            assert_eq!(rows, 1);
            assert_eq!(
                completed(capture, working_set).expect("a local plan has no worker facts"),
                Vec::new()
            );
            let incomplete = Arc::new(
                datafusion_distributed::QueryCompletion::new(1, 1, 4096, tokio::time::Instant::now() + Duration::from_secs(10))
                    .expect("a capture scope is bounded"),
            );
            assert!(
                completed(Some(incomplete), working_set).is_err(),
                "an unwitnessed missing barrier is an error"
            );
        });
}

#[test]
fn receipt_setup_preserves_registered_tables_for_later_queries() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a fixture runtime builds")
        .block_on(async {
            let context = SessionContext::new_with_config(SessionConfig::new().with_extension(Arc::new(CaptureDistributed)));
            let schema = Arc::new(Schema::new(vec![Field::new("n", DataType::Int64, false)]));
            let batch = RecordBatch::try_new(Arc::clone(&schema), vec![Arc::new(Int64Array::from(vec![7_i64]))])
                .expect("the fixture has one integer column");
            let table = MemTable::try_new(schema, vec![vec![batch]]).expect("the fixture table builds");
            context
                .register_table("fact", Arc::new(table))
                .expect("the fixture table is registered");
            let working_set = WorkingSet::of_bytes(core::num::NonZeroUsize::new(1 << 20).expect("a positive bound"));
            for _ in 0..2 {
                let frame = context.sql("SELECT n FROM fact").await.expect("the registered table plans");
                let (mut stream, capture) = executing(frame, working_set, within(60))
                    .await
                    .expect("the table plan is witnessed");
                let mut values = Vec::new();
                while let Some(batch) = stream.next().await {
                    let batch = batch.expect("the registered table executes");
                    let integers = batch
                        .column(0)
                        .as_any()
                        .downcast_ref::<Int64Array>()
                        .expect("the result retains the integer column");
                    values.extend(integers.values().iter().copied());
                }
                drop(stream);
                assert_eq!(values, vec![7]);
                assert!(
                    context.table_exist("fact").expect("the catalog can be read"),
                    "receipt setup replaced the registered catalog"
                );
                assert_eq!(
                    completed(capture, working_set).expect("a local table has no worker facts"),
                    Vec::new()
                );
            }
        });
}

/// A table whose physical planning waits `delay` on the runtime's clock before it answers.
#[derive(Debug)]
struct SlowToPlan {
    schema: SchemaRef,
    delay: Duration,
}

#[async_trait::async_trait]
impl TableProvider for SlowToPlan {
    fn schema(&self) -> SchemaRef {
        Arc::clone(&self.schema)
    }

    fn table_type(&self) -> TableType {
        TableType::Base
    }

    async fn scan(
        &self,
        _: &dyn Session,
        _: Option<&Vec<usize>>,
        _: &[Expr],
        _: Option<usize>,
    ) -> Result<Arc<dyn ExecutionPlan>, DataFusionError> {
        tokio::time::sleep(self.delay).await;
        Ok(Arc::new(EmptyExec::new(Arc::clone(&self.schema))))
    }
}

/// What `executing` answered, and how long it took on the paused clock.
type Timed = (Result<(), Stopped>, Duration);

/// What `executing` answered for a table that takes `planning` to plan under `deadline`, and how long
/// that took on the paused runtime clock, which a wait advances without spending any real time.
fn executed_under(deadline: Deadline, planning: Duration) -> Timed {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .expect("a fixture runtime builds")
        .block_on(async {
            let context = SessionContext::new_with_config(SessionConfig::new().with_extension(Arc::new(CaptureDistributed)));
            let schema = Arc::new(Schema::new(vec![Field::new("n", DataType::Int64, false)]));
            context
                .register_table("slow", Arc::new(SlowToPlan { schema, delay: planning }))
                .expect("the fixture table is registered");
            let frame = context.sql("SELECT n FROM slow").await.expect("the registered table plans");
            let working_set = WorkingSet::of_bytes(core::num::NonZeroUsize::new(1 << 20).expect("a positive bound"));
            let started = tokio::time::Instant::now();
            let outcome = executing(frame, working_set, deadline).await.map(|_stream| ());
            (outcome, started.elapsed())
        })
}

#[test]
fn a_short_caller_deadline_refuses_planning_at_that_deadline_not_at_a_cap_of_its_own() {
    let (outcome, waited) = executed_under(within(5), Duration::from_secs(3600));
    let stopped = outcome.expect_err("a plan that takes an hour cannot finish inside five seconds");
    assert!(matches!(stopped, Stopped::Deadline), "{stopped:?}");
    insta::assert_snapshot!(stopped.to_string(), @"the caller's deadline passed before the physical plan was ready");
    assert!(
        waited < Duration::from_secs(6),
        "refused after {waited:?}, not at the caller's five seconds"
    );
}

#[test]
fn a_spent_caller_deadline_refuses_before_any_planning_starts() {
    let opened = std::time::Instant::now()
        .checked_sub(Duration::from_secs(10))
        .expect("the monotonic clock is more than ten seconds old");
    let spent = Deadline::opened_at(opened, Budget::parse(Duration::from_secs(1)).expect("a positive budget"));
    let (outcome, waited) = executed_under(spent, Duration::from_secs(3600));
    assert!(matches!(outcome, Err(Stopped::Deadline)), "{outcome:?}");
    assert_eq!(waited, Duration::ZERO, "a spent deadline waited for planning");
}

/// What is left of a deadline opened ten seconds ago is its budget less those ten, not the budget.
#[test]
fn a_deadline_opened_in_the_past_has_only_what_is_left_of_its_budget() {
    let opened = std::time::Instant::now()
        .checked_sub(Duration::from_secs(10))
        .expect("the monotonic clock is more than ten seconds old");
    let partly_spent = Deadline::opened_at(opened, Budget::parse(Duration::from_secs(15)).expect("a positive budget"));
    let (outcome, waited) = executed_under(partly_spent, Duration::from_secs(3600));
    assert!(matches!(outcome, Err(Stopped::Deadline)), "{outcome:?}");
    assert!(
        waited < Duration::from_secs(6),
        "waited {waited:?} of a budget with five seconds left"
    );
}

#[test]
fn a_long_caller_deadline_does_not_cut_planning_that_takes_the_measured_tail_of_a_question() {
    const MEASURED_TAIL: Duration = Duration::from_secs(36);
    let (outcome, waited) = executed_under(within(300), MEASURED_TAIL);
    assert!(
        outcome.is_ok(),
        "a plan that takes {MEASURED_TAIL:?} inside a 300 s deadline was refused: {outcome:?}"
    );
    assert!(waited >= MEASURED_TAIL, "{waited:?}");
}
