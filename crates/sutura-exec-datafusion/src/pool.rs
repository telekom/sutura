//! The working-set ceiling.
//!
//! The pool the engine's operators reserve against, and how a refused reservation is recognised on
//! the way back out.
//!
//! # Why this file exists at all
//!
//! **There was no memory pool.** Nothing in the workspace constructed a `RuntimeEnv`, so
//! `DataFusion` installed its `UnboundedMemoryPool` at both `SessionContext` construction sites -
//! and shipped profiles compile `panic = "abort"`, so a hash join or an aggregate wide enough to
//! outgrow the machine was not an error for the caller who asked. It was the process ending for every
//! caller in flight. A bounded pool turns that into a reservation that fails, which
//! `sutura_app::answer` turns into `RefusalReason::ResourcesExhausted`.
//!
//! # What the pool counts, and what it does not
//!
//! It counts what the engine's own operators reserve: a hash-join build side, aggregate state, a
//! sort. **It counts nothing else.** Not what a driver buffers, not the batches a result is held as,
//! not the `Vec<Vec<Value>>` built while a result is converted into domain rows.
//!
//! **Two of those three are now bounded, by a different mechanism, and this is where the boundary
//! between them is stated.** `docs/adr/0009` puts a byte budget at the execution boundary rather
//! than here, and it is built: [`WorkingSet::result_budget`] converts this ceiling into a
//! [`ResultBudget`](sutura_domain::warehouse::ResultBudget) that
//! `sutura_domain::warehouse::Accumulating::push` spends as each batch arrives, charging both the
//! batches held and the row conversion to come. So a result wide enough to end the process is
//! refused rather than materialised, and `collect()` is gone from this crate - the engine's own
//! output is streamed into that guard.
//!
//! **What is still not bounded, so this pool is still not a bound on the process's memory:** a
//! driver's own buffering, which is a foreign adapter's business rather than this engine's, and the
//! per-batch peak - one batch arrives whole before it can be charged, so the budget is exceeded
//! transiently by whatever the engine's largest single batch costs. And the two are separate
//! budgets sized from one number, so for a single-source query the two together reach twice the
//! configured ceiling rather than once. Neither is alertable as process memory.
//!
//! # Greedy, and never spilling
//!
//! [`GreedyMemoryPool`](datafusion::execution::memory_pool::GreedyMemoryPool) rather than
//! `FairSpillPool`: first come, first served, and a reservation over the ceiling fails immediately.
//! `docs/adr/0009` Decision 3 decides the policy and the second of its two reasons is what settles
//! it - spilling writes the **asking subject's rows** to the pod's local disk, a data-at-rest
//! surface nothing in this design governs, on the one path whose whole purpose is that a query
//! executes as the person who asked. A bound that protects memory by making an ungoverned copy of
//! the data has not protected anything.
//!
//! So temporary files are **disabled** rather than left at the engine's default of an OS temporary
//! directory. That is belt and braces on purpose: the pool alone would still let a spilling operator
//! react to a refused reservation by writing, and `DiskManagerMode::Disabled` is what makes there be
//! nowhere to write to. No spill directory, no disk sizing, and a refusal that does not depend on
//! disk state.
//!
//! Not wrapped in `TrackConsumersPool` either, though it would improve the engine's own message: what
//! reaches a caller is [`sutura_domain::query::RefusalReason::ResourcesExhausted`],
//! which carries the configured ceiling and deliberately nothing about what the question demanded.
//!
//! **No production gauge reads the `DataFusion` pool.** ADR 0015 specifies that absence because an
//! operator-reservation reading is narrower than process memory. The opt-in measurement feature is
//! a gauge whose absence it currently specifies for production: it observes a separate recording
//! pool in fresh test children and exposes no accessor on the ordinary adapter.

use std::sync::Arc;

use datafusion::execution::disk_manager::{DiskManagerBuilder, DiskManagerMode};
#[cfg(any(test, feature = "measurement"))]
use datafusion::execution::memory_pool::PeakRecordingPool;
use datafusion::execution::memory_pool::{GreedyMemoryPool, MemoryPool};
use datafusion::execution::runtime_env::{RuntimeEnv, RuntimeEnvBuilder};

use crate::DataFusionError;

/// How many bytes the engine's operators may reserve at once.
///
/// **A newtype for the unit rather than for a range**, and that is the whole of its job:
/// [`DataFusionWarehouse::with_worker_threads`](crate::DataFusionWarehouse::with_worker_threads)
/// already takes a `NonZeroUsize` for a thread count, so a second bare `NonZeroUsize` beside it would
/// be two arguments of one type whose meanings are a width and a quantity of memory. Swapping them
/// compiles and installs a three-byte pool. Wrapped, the swap does not build.
///
/// It parses nothing beyond non-zero, which the inner type already carries - the range that matters is
/// parsed once, in `sutura_config::WorkingSetCeiling`, against the memory the process can actually
/// reach. This crate does not depend on that one and must not: an adapter does not call another
/// adapter, so the composition root converts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkingSet(core::num::NonZeroUsize);

impl WorkingSet {
    /// The ceiling, in bytes.
    ///
    /// The one constructor, named for the unit so a call site reads as bytes at the point of the call
    /// rather than at the declaration it came from.
    #[inline]
    #[must_use]
    pub const fn of_bytes(bytes: core::num::NonZeroUsize) -> Self {
        Self(bytes)
    }

    /// The ceiling, for whatever sizes the pool.
    #[inline]
    #[must_use]
    pub const fn bytes(self) -> usize {
        self.0.get()
    }

    /// The same number, as the budget one result's materialisation is charged against.
    ///
    /// **The configured ceiling and not a second key**, which is the decision and it is sized by
    /// what a wrong value costs. `runtime.working_set_max_bytes` is already mandatory and already
    /// checked at boot against the memory this process can reach, so deriving from it cannot be
    /// unset, cannot default to unlimited, and cannot disagree with the number an operator tuned. A
    /// second key could be all three.
    ///
    /// **The limit, next to the claim:** two budgets sized from one number are still two budgets.
    /// The operators may reserve up to the ceiling and one result may cost up to the ceiling, so a
    /// single-source query's worst case is twice it - not once, which is what a reader of one number would assume.
    /// `docs/adr/0009`'s amendment carries the arithmetic.
    #[inline]
    #[must_use]
    pub const fn result_budget(self) -> sutura_domain::warehouse::ResultBudget {
        sutura_domain::warehouse::ResultBudget::of_bytes(self.0)
    }
}

/// A runtime environment that can only be minted around this module's bounded, never-spilling pool.
///
/// Its field is private so [`DataFusionWarehouse`](crate::DataFusionWarehouse) cannot accidentally
/// construct a session around `DataFusion`'s unbounded default. The environment is consumed once by
/// the session constructor; the runtime itself retains the pool.
pub(crate) struct Bounded(Arc<RuntimeEnv>);

impl Bounded {
    pub(crate) fn into_runtime(self) -> Arc<RuntimeEnv> {
        self.0
    }

    #[cfg(test)]
    fn runtime(&self) -> &RuntimeEnv {
        &self.0
    }
}

/// The execution environment one session runs in: a bounded pool, and nowhere to spill.
///
/// Returned behind [`Bounded`] so no session constructor can substitute `DataFusion`'s unbounded
/// default. `RuntimeEnv` retains the pool; the ordinary adapter deliberately retains no second live
/// reading of it.
pub(crate) fn environment(working_set: WorkingSet) -> Result<Bounded, DataFusionError> {
    bounded_with_pool(Arc::new(GreedyMemoryPool::new(working_set.bytes())))
}

/// A bounded environment plus its recorder, available only to the measurement feature.
#[cfg(feature = "measurement")]
pub(crate) type RecordingEnvironment = (Bounded, Arc<PeakRecordingPool>);

#[cfg(feature = "measurement")]
pub(crate) fn recording_environment(working_set: WorkingSet) -> Result<RecordingEnvironment, DataFusionError> {
    let recorder = Arc::new(PeakRecordingPool::new(Arc::new(GreedyMemoryPool::new(working_set.bytes()))));
    let bounded = bounded_with_pool(Arc::clone(&recorder) as Arc<dyn MemoryPool>)?;
    Ok((bounded, recorder))
}

fn bounded_with_pool(pool: Arc<dyn MemoryPool>) -> Result<Bounded, DataFusionError> {
    let environment = RuntimeEnvBuilder::new()
        .with_memory_pool(pool)
        // The other half of "never spill". Without this the engine keeps its default OS temporary
        // directory, and an operator can answer a refused reservation by writing the asking
        // subject's rows to an ungoverned data-at-rest surface.
        .with_disk_manager_builder(DiskManagerBuilder::default().with_mode(DiskManagerMode::Disabled))
        .build_arc()
        .map_err(|cause| DataFusionError::Environment { cause })?;
    Ok(Bounded(environment))
}

/// Was this the pool refusing a reservation?
///
/// **`find_root` and not a match on the outermost variant**, because a reservation is refused deep
/// inside an operator and the error arrives wrapped: the engine adds `Context`, and a plan executed
/// across partitions can hand it back as `External` or `Shared`. Matching the outermost variant would
/// classify almost every real exhaustion as something else, and the direction that mistake falls in
/// is the one that reports a governance refusal as a transport failure.
///
/// One variant and no string matching. The engine has a `ResourcesExhausted` variant and the pool
/// raises exactly it, so nothing here reads a message - a text test would be this function depending
/// on wording the engine is free to change, and it would also match a message that merely mentions
/// memory.
pub(crate) fn exhausted(error: &datafusion::error::DataFusionError) -> bool {
    matches!(error.find_root(), datafusion::error::DataFusionError::ResourcesExhausted(_))
}

/// Was this adapter's failure the pool refusing a reservation?
///
/// **Exhaustive, with no `_` arm.** A variant added to [`DataFusionError`] would otherwise be
/// classified silently, and the direction that mistake falls in is the one that tells a caller not to
/// retry something a retry would have answered.
///
/// [`DataFusionError::Analyze`] is deliberately in the `false` group even though it wraps the same
/// engine error type: it is raised where a plan is resolved, before any operator has reserved
/// anything, so an exhaustion arriving through it would be an engine defect rather than this bound
/// biting. [`DataFusionError::Environment`] likewise - that is the pool failing to be *built*, which
/// is a deployment that never started rather than a question that was refused.
pub(crate) fn refused_a_reservation(error: &DataFusionError) -> bool {
    match *error {
        DataFusionError::Execute { ref cause } => exhausted(cause),
        DataFusionError::Runtime { .. }
        | DataFusionError::Environment { .. }
        | DataFusionError::Attach { .. }
        // A codec suffix this build cannot read is refused while the file is being registered, so
        // there is no plan and nothing reserved.
        | DataFusionError::UnknownCodec { .. }
        | DataFusionError::UnknownFormat { .. }
        | DataFusionError::Build { .. }
        | DataFusionError::Analyze { .. }
        // Both are read AFTER the batches came back, so the reservation they needed was granted.
        | DataFusionError::Unreadable { .. }
        | DataFusionError::Unannounced { .. }
        | DataFusionError::SchemaMismatch { .. }
        // A probe's result that is not two counts is read AFTER the batches came back, so the
        // reservation it needed was granted.
        | DataFusionError::KeyCounts { .. }
        | DataFusionError::MissingParam { .. }
        | DataFusionError::NoPredicate
        // A qualified model table is refused before the registry is even consulted, so nothing was
        // planned and nothing reserved.
        | DataFusionError::QualifiedTableUnreachable { .. }
        // The same shape one step earlier: credential material this adapter cannot use is refused
        // before anything is planned, so nothing reserved anything.
        | DataFusionError::NoPlaceForASubject { .. }
        // And the same for a leg that disagrees with the declared posture: refused in the same place,
        // before a session is built, so there is no reservation for a ceiling to have refused.
        | DataFusionError::PresentedDisagreesWithPosture { .. }
        // The deadline stopping a question is a different bound entirely - `Warehouse::deadline_exceeded`
        // is what a caller asks instead, and answering `true` here would tell `working_set_exhausted`
        // to name a byte ceiling for a question the clock stopped, not the pool.
        | DataFusionError::DeadlineExceeded { .. } => false,
    }
}

/// The bound, biting on a real operator rather than on the pool alone. Its own file for the reason
/// `width_tests.rs` is: `lib.rs` is at the length gate and needs the room more than this does.
#[cfg(test)]
mod ceiling_tests;

/// The pool boundary and error classifier, separate from the real-operator tests above.
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use datafusion::execution::memory_pool::MemoryConsumer;

    use super::{WorkingSet, environment, exhausted};
    use datafusion::error::DataFusionError as EngineError;
    use datafusion::execution::memory_pool::{GreedyMemoryPool, MemoryLimit, MemoryPool, PeakRecordingPool};

    fn bytes(count: usize) -> WorkingSet {
        WorkingSet::of_bytes(core::num::NonZeroUsize::new(count).expect("a test ceiling is positive"))
    }

    #[test]
    fn a_reservation_over_the_ceiling_is_refused_and_one_under_it_is_not() {
        // The pool itself, at the boundary, without an engine in the way. The adapter's own suite
        // asserts that a real operator reaches this; this asserts the exact configured boundary.
        let bounded = environment(bytes(1024)).expect("a bounded environment builds");
        let pool = &bounded.runtime().memory_pool;
        // `MemoryLimit` implements neither `PartialEq` nor `Debug`. `Finite` says a bound was
        // installed rather than defaulted away to a pool whose limit is unknown.
        assert!(
            matches!(pool.memory_limit(), MemoryLimit::Finite(1024)),
            "the pool reports no finite ceiling, so nothing was bounded"
        );
        assert!(
            PeakRecordingPool::from_pool(&**pool).is_none(),
            "ordinary construction installs no recorder"
        );

        let held = MemoryConsumer::new("a test operator").register(pool);
        held.try_grow(1024).expect("the ceiling itself is reservable");
        assert_eq!(pool.reserved(), 1024);
        let refused = held.try_grow(1).expect_err("one byte past the ceiling is not reservable");
        assert!(matches!(refused, EngineError::ResourcesExhausted(_)), "{refused:?}");
        // A refused growth does not disturb another operator's granted reservation.
        assert_eq!(pool.reserved(), 1024);
    }

    #[test]
    fn there_is_nowhere_to_spill() {
        let bounded = environment(bytes(1024)).expect("a bounded environment builds");
        assert!(
            !bounded.runtime().disk_manager.tmp_files_enabled(),
            "a spill directory exists, so a refusal can write the caller's rows to disk"
        );
    }

    #[test]
    fn exhaustion_is_recognised_through_the_wrapping_the_engine_adds() {
        // `find_root` is necessary: a real operator's refusal arrives wrapped. Matching only the
        // outer error would report a governance refusal as a retryable transport failure.
        let bare = EngineError::ResourcesExhausted(String::from("a pool refused"));
        assert!(exhausted(&bare));
        assert!(exhausted(
            &EngineError::ResourcesExhausted(String::from("x")).context("while joining")
        ));
        assert!(exhausted(&EngineError::External(Box::new(EngineError::ResourcesExhausted(
            String::from("x")
        )))));
        assert!(!exhausted(&EngineError::Execution(String::from("something else"))));
        assert!(!exhausted(&EngineError::Plan(String::from(
            "a message that mentions memory and is not an exhaustion"
        ))));
    }

    #[test]
    fn recording_preserves_bounded_growth_and_isolates_windows() {
        let pool = Arc::new(PeakRecordingPool::new(Arc::new(GreedyMemoryPool::new(1024))));
        let pool: Arc<dyn MemoryPool> = pool;
        let recording = PeakRecordingPool::from_pool(&*pool).expect("the recorder is installed");
        let held = MemoryConsumer::new("a measured test operator").register(&pool);

        held.try_grow(1024).expect("the recording pool grants its ceiling");
        let refused = held
            .try_grow(1)
            .expect_err("the recording pool refuses one byte above its ceiling");
        assert!(matches!(refused, EngineError::ResourcesExhausted(_)), "{refused:?}");
        assert_eq!(recording.peak_reserved(), 1024, "a rejected growth must not alter the peak");

        held.shrink(512);
        assert_eq!(recording.peak_reserved(), 1024, "a peak persists after reservation release");
        recording.reset_peak();
        assert_eq!(recording.peak_reserved(), 512, "a new window starts at its live reservation");
        held.try_grow(256).expect("a growth below the remaining ceiling is granted");
        assert_eq!(
            recording.peak_reserved(),
            768,
            "the new window records only post-reset growth"
        );
        assert_eq!(pool.reserved(), 768, "recording retains greedy pool reservation semantics");
    }
}
