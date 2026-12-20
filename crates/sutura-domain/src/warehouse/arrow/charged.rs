//! What a finished result reports as its charge is what the accumulator spent reading it.

use std::sync::Arc;

use arrow_array::{ArrayRef, Int64Array, RecordBatch};
use arrow_schema::{DataType, Field, Schema};

use super::{Accumulating, ResultBudget};

fn batch(values: &[i64]) -> RecordBatch {
    let schema = Arc::new(Schema::new(vec![Field::new("n", DataType::Int64, false)]));
    let column: ArrayRef = Arc::new(Int64Array::from(values.to_vec()));
    RecordBatch::try_new(schema, vec![column]).expect("one column is a batch")
}

#[test]
fn a_finished_results_charge_is_what_the_accumulator_spent() {
    let first = batch(&[1, 2, 3]);
    let budget = ResultBudget::of_bytes(core::num::NonZeroUsize::new(1024 * 1024).expect("a mebibyte is positive"));
    let mut accumulating = Accumulating::announcing(first.schema(), usize::MAX, budget);
    accumulating.push(first).expect("a small batch fits");
    accumulating.push(batch(&[4, 5])).expect("a second small batch fits");
    let spent = accumulating.spent_bytes();
    assert!(spent > 0, "{spent}");
    assert_eq!(accumulating.finish().materialised_bytes(), spent);
}
