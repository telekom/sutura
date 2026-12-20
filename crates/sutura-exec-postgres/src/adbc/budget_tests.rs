//! Each read function in `session` (`answer`, `raw`, `export`'s two streams, `partition`, `boot`),
//! and each re-read of a result (`numeric`, `uuid`), refuses at the byte budget it is given.
//!
//! What these cells do not hold is that the adapter passes its configured budget to them: that is
//! the field read in `adbc.rs` and `split.rs`, covered by `tests/budget.rs` for one path on a tier.

use core::num::NonZeroUsize;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use arrow_array::{ArrayRef, BinaryArray, Int8Array, RecordBatch, StringArray};
use arrow_schema::{Field, Schema};
use sutura_domain::warehouse::{ResultBatches, ResultBudget, UnannouncedBatch};

use super::AdbcError;
use super::session::{SnapshotId, answer, boot, export, partition, raw};
use super::tests::{CEILING_MS, FakeConnection, a_number, budget, one_column, open_for};
use crate::PostgresError;

const SMALL: usize = 1024;
const ROWS: usize = 10_000;

fn small() -> ResultBudget {
    ResultBudget::of_bytes(NonZeroUsize::new(SMALL).expect("a kibibyte is positive"))
}

fn tagged(column: ArrayRef, typname: &str) -> RecordBatch {
    let field = Field::new("v", column.data_type().clone(), true).with_metadata(HashMap::from([(
        String::from("ADBC:postgresql:typname"),
        String::from(typname),
    )]));
    RecordBatch::try_new(Arc::new(Schema::new(vec![field])), vec![column]).expect("one column is a batch")
}

fn read_under(batch: RecordBatch) -> ResultBatches {
    answer(
        &mut FakeConnection::replying(batch),
        "SELECT 1",
        None,
        CEILING_MS,
        budget(),
        open_for(Duration::from_secs(60)),
    )
    .expect("the default budget holds the stream")
}

fn over_budget(error: &AdbcError) -> Option<usize> {
    match *error {
        AdbcError::Unannounced(UnannouncedBatch::OverBudget { most_bytes }) => Some(most_bytes),
        _ => None,
    }
}

#[test]
fn a_certified_stream_is_refused_at_the_configured_budget() {
    let stream = one_column("n", Arc::new(Int8Array::from(vec![0_i8; ROWS])));
    let refused = answer(
        &mut FakeConnection::replying(stream),
        "SELECT 1",
        None,
        CEILING_MS,
        small(),
        open_for(Duration::from_secs(60)),
    )
    .expect_err("ten thousand rows cost more than a kibibyte");
    assert_eq!(over_budget(&refused), Some(SMALL), "{refused:?}");
}

#[test]
fn a_raw_stream_is_refused_at_the_configured_budget() {
    let stream = one_column("n", Arc::new(Int8Array::from(vec![0_i8; ROWS])));
    let refused = raw(
        &mut FakeConnection::replying(stream),
        "SELECT 1",
        CEILING_MS,
        small(),
        open_for(Duration::from_secs(60)),
    )
    .expect_err("ten thousand rows cost more than a kibibyte");
    assert_eq!(over_budget(&refused), Some(SMALL), "{refused:?}");
}

fn many() -> RecordBatch {
    one_column("n", Arc::new(Int8Array::from(vec![0_i8; ROWS])))
}

#[test]
fn a_partition_is_refused_at_the_configured_budget() {
    let snapshot = SnapshotId::parse("00000003-0000001B-1").expect("a server-shaped id");
    let refused = partition(
        &mut FakeConnection::replying(many()),
        &snapshot,
        "SELECT 1",
        None,
        CEILING_MS,
        small(),
        open_for(Duration::from_secs(60)),
    )
    .expect_err("ten thousand rows cost more than a kibibyte");
    assert_eq!(over_budget(&refused), Some(SMALL), "{refused:?}");
}

#[test]
fn a_boot_statement_is_refused_at_the_configured_budget() {
    let refused = boot(&mut FakeConnection::replying(many()), "SELECT 1", None, CEILING_MS, small())
        .expect_err("ten thousand rows cost more than a kibibyte");
    assert_eq!(over_budget(&refused), Some(SMALL), "{refused:?}");
}

/// The export reads two streams, the snapshot id (statement 1) and the pages (statement 2), and each
/// is held to the budget on its own: the other answers one row.
#[test]
fn an_exports_snapshot_stream_is_refused_at_the_configured_budget() {
    let mut connection = FakeConnection::replying(many()).with_statement(2, a_number());
    let refused = export(
        &mut connection,
        Some(a_number()),
        CEILING_MS,
        small(),
        open_for(Duration::from_secs(60)),
    )
    .expect_err("ten thousand rows cost more than a kibibyte");
    assert_eq!(over_budget(&refused), Some(SMALL), "{refused:?}");
}

#[test]
fn an_exports_pages_stream_is_refused_at_the_configured_budget() {
    let mut connection = FakeConnection::replying(a_number()).with_statement(2, many());
    let refused = export(
        &mut connection,
        Some(a_number()),
        CEILING_MS,
        small(),
        open_for(Duration::from_secs(60)),
    )
    .expect_err("ten thousand rows cost more than a kibibyte");
    assert_eq!(over_budget(&refused), Some(SMALL), "{refused:?}");
}

#[test]
fn the_numeric_re_read_is_held_to_the_configured_budget() {
    let cells = StringArray::from(vec!["1"; ROWS]);
    let read = read_under(tagged(Arc::new(cells), "numeric"));
    let refused = super::numeric::batches(read, small()).expect_err("the rebuilt column costs more than a kibibyte");
    assert!(
        matches!(&refused, PostgresError::Adbc { cause } if over_budget(cause) == Some(SMALL)),
        "{refused:?}"
    );
}

#[test]
fn the_uuid_re_read_is_held_to_the_configured_budget() {
    let cells = BinaryArray::from_iter_values(vec![[0_u8; 16]; ROWS]);
    let read = read_under(tagged(Arc::new(cells), "uuid"));
    let refused = super::uuid::batches(read, small()).expect_err("the rebuilt column costs more than a kibibyte");
    assert!(
        matches!(&refused, PostgresError::Adbc { cause } if over_budget(cause) == Some(SMALL)),
        "{refused:?}"
    );
}
