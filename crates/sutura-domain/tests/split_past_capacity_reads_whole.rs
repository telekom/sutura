#![forbid(unsafe_code)]
//! An estimate past what the ready workers can split under the per-stream bound reads whole.
//!
//! The estimate is of the root table, not of the rows the leg's filter and the caller's row policy
//! keep, so the decision neither refuses the leg nor carries the estimate anywhere.

#[cfg(test)]
mod split_past_capacity {
    use core::num::{NonZeroU64, NonZeroUsize};

    use sutura_domain::plan::{EstimatedRows, SplitDecision, decide};
    use sutura_domain::warehouse::estimate::EstimatedBytes;

    fn decided(rows: u64, per_stream_bound: usize, ready_workers: usize) -> SplitDecision {
        decide(
            EstimatedBytes::parse(2_000),
            EstimatedRows::parse(rows),
            NonZeroU64::new(1_000).expect("a literal is not zero"),
            NonZeroUsize::new(per_stream_bound).expect("a literal is not zero"),
            NonZeroUsize::new(ready_workers).expect("a literal is not zero"),
        )
    }

    #[test]
    fn an_estimate_one_worker_short_of_the_bound_reads_whole() {
        let decision = decided(500, 125, 3);
        assert!(matches!(decision, SplitDecision::Whole), "{decision:?}");
    }

    #[test]
    fn an_estimate_at_the_widest_value_reads_whole() {
        let decision = decided(u64::MAX, 2, 1);
        assert!(matches!(decision, SplitDecision::Whole), "{decision:?}");
    }

    #[test]
    fn an_estimate_the_workers_can_split_is_still_split() {
        assert_eq!(format!("{:?}", decided(500, 125, 4)), "Split(4)");
    }
}
