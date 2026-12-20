//! The bytes each leg of a combine was charged, logged beside the combine's own total.

use sutura_domain::plan::federated::{Legs, LookupRead};

/// Logs what each leg was charged against a source's byte budget and what the combine holds in
/// all, so an operator reads how close a leg came to the ceiling it was opened under.
///
/// Walks every leg's batches, so it does nothing unless info events are recorded.
pub(super) fn log(legs: &Legs<'_>, ceiling_bytes: u64) {
    if !tracing::enabled!(tracing::Level::INFO) {
        return;
    }
    let lookups: Vec<Option<usize>> = legs
        .lookups()
        .iter()
        .map(|&(_, read)| match read {
            LookupRead::Rows(parts) => Some(
                parts
                    .iter()
                    .map(sutura_domain::warehouse::ResultBatches::materialised_bytes)
                    .sum(),
            ),
            LookupRead::Granted(_) => None,
        })
        .collect();
    tracing::info!(
        fact_charged = legs.fact().materialised_bytes(),
        second_fact_charged = ?legs.second_fact().map(sutura_domain::warehouse::ResultBatches::materialised_bytes),
        lookups_charged = ?lookups,
        legs_bytes = super::legs_held(legs),
        ceiling_bytes,
        "the combine's legs were charged against the source budget"
    );
}
