//! Pins for statements that must come out unchanged while the allocations behind them shrink.

#[cfg(test)]
mod guarded_plan;
#[cfg(test)]
mod numbered_binds_by_index;
#[cfg(test)]
mod top_ranks_by_an_unguarded_measure_in_place;
