//! A result set, and the rows one anchor's plan produced at boot.
//!
//! Its own module because the shape of a result is a concept of its own: the ragged-row refusal,
//! the one-cell read an anchor makes, and the wrapper that stops a boot result being handed back as
//! an answer. **What it does NOT hold: any decision about who ran the query** - that belongs to the
//! port in [`crate::warehouse`].
//!
//! `pub mod` for [`cell`](crate::warehouse::cell)'s reason, with the same re-export beside it.

use super::cell::Value;

/// A result set: the column labels, and the rows.
///
/// Labels are `String` rather than [`crate::model::ColumnName`] because a generated projection names
/// things a model did not - the truncated time bucket, and the measure under the metric's own name -
/// so constraining them would mean lying about what they are or refusing to name them.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct RowSet {
    columns: Vec<String>,
    rows: Vec<Vec<Value>>,
}

/// Why a result set could not be built.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MalformedRowSet {
    /// A row has a different number of cells than there are columns.
    ///
    /// Checked once here rather than trusted: every consumer downstream indexes by column position,
    /// and under the `indexing_slicing` ban each would otherwise need its own fallback for a case
    /// that must not exist.
    #[error("row {row} has {cells} cells, and there are {columns} columns")]
    RowWidth { row: usize, cells: usize, columns: usize },
}

impl RowSet {
    /// Builds a result set, rejecting a ragged one.
    pub fn new(columns: Vec<String>, rows: Vec<Vec<Value>>) -> Result<Self, MalformedRowSet> {
        for (index, row) in rows.iter().enumerate() {
            if row.len() != columns.len() {
                return Err(MalformedRowSet::RowWidth {
                    row: index,
                    cells: row.len(),
                    columns: columns.len(),
                });
            }
        }
        Ok(Self { columns, rows })
    }

    #[inline]
    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    #[inline]
    pub fn rows(&self) -> &[Vec<Value>] {
        &self.rows
    }

    /// The columns and rows, for an adapter that re-reads cells before handing them on.
    #[must_use]
    pub fn into_parts(self) -> super::raw::RawColumnsAndRows {
        (self.columns, self.rows)
    }

    /// Where a column with this label sits, if there is exactly one.
    ///
    /// `None` for a label that appears twice, not the first match: two columns under one label means
    /// the projection is not what we think, and returning either answers with a number from a column
    /// nobody chose. `Definitions::assemble` refuses the catalog shapes that cause it, so this is the
    /// second line rather than the first.
    pub fn column_index(&self, label: &str) -> Option<usize> {
        let mut found = None;
        for (index, name) in self.columns.iter().enumerate() {
            if name == label {
                if found.is_some() {
                    return None;
                }
                found = Some(index);
            }
        }
        found
    }

    /// One cell, by row and column position.
    ///
    /// `Option` rather than indexing: `indexing_slicing` is denied for library crates here, and a
    /// caller holding a position from `column_index` still must not be able to panic on a result set
    /// that came back a different shape.
    pub fn cell(&self, row: usize, column: usize) -> Option<&Value> {
        let cells = self.rows.get(row)?;
        cells.get(column)
    }

    /// The single cell of a single-row, single-column result, which is what an anchor check reads.
    ///
    /// `None` for any other shape rather than a panic or a silent first cell: an anchor query coming
    /// back with three rows means the statement is not the one we thought, and reading its first cell
    /// would turn that into a wrong number.
    pub const fn scalar(&self) -> Option<&Value> {
        match (self.columns.as_slice(), self.rows.as_slice()) {
            ([_], [row]) => match row.as_slice() {
                [cell] => Some(cell),
                _ => None,
            },
            _ => None,
        }
    }

    /// The total bytes every cell would occupy once rendered (via
    /// [`Value::rendered_len`](crate::warehouse::cell::Value::rendered_len), so a wide `Text` cell
    /// is counted rather than cloned) - a proxy for the encoded response size, not the wire size:
    /// the same canonical text an anchor compares against, not the JSON or tab-delimited bytes a
    /// transport wraps it in. Column labels are not counted.
    pub fn rendered_byte_len(&self) -> u64 {
        self.rows.iter().flatten().map(|cell| cell.rendered_len() as u64).sum()
    }
}

// `Budgeted` has no production caller today. Oracle, the one adapter that turns domain rows into
// Arrow through `of_row_set`, bounds them by the row limit it hands its driver, and ClickHouse,
// Postgres and DuckDB answer over ADBC and hand on its batches. The collector stays for an adapter
// that decodes rows itself and wants them refused at the row that crosses the budget. One incoming
// row is decoded before `push` can refuse it.

/// How many copies of a row's estimate are charged: the collected row and the Arrow array cell that
/// `of_row_set` builds from it.
///
/// **An approximation, not a measurement.** The estimate leaves out spare `String` capacity,
/// allocator rounding, the outer `Vec`'s slack and each column's fixed overhead, and it sizes the
/// arrays by the width of a `Value` rather than by their own layout. Two holds only because a
/// `Value` is wider than the array cell it becomes.
const ROW_COPIES: usize = 2;

/// Why a row-collecting stream was refused under a byte budget.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RowBudgetExceeded {
    /// The rows collected so far, plus this one, would cost more to hold than the caller's budget
    /// allows.
    ///
    /// Carries the BUDGET and never the demand, for the same reason
    /// [`UnannouncedBatch::OverBudget`](super::arrow::UnannouncedBatch::OverBudget) does: the budget
    /// is the number an operator configured and can act on.
    #[error("a result would cost more than the {most_bytes}-byte materialisation budget to hold")]
    OverBudget { most_bytes: usize },
}

impl RowBudgetExceeded {
    /// The ceiling that was crossed, for an adapter's own error variant to carry to the caller.
    #[inline]
    #[must_use]
    pub const fn most_bytes(&self) -> usize {
        match *self {
            Self::OverBudget { most_bytes } => most_bytes,
        }
    }
}

/// One result stream collected against a byte budget, so a result that will not fit is refused at
/// the row that crosses the line rather than after every row has been collected.
///
/// An adapter decodes its driver's rows into the domain [`Value`]s fitting this collector's
/// [`Self::push`], and refuses when the budget would be crossed - before the `RowSet` the whole
/// result would be held as exists.
#[derive(Debug)]
pub struct Budgeted {
    most_bytes: usize,
    rows: Vec<Vec<Value>>,
    bytes: usize,
}

impl Budgeted {
    /// Starts reading a row stream, refusing past `budget` bytes of materialisation.
    #[must_use]
    pub const fn collecting(budget: super::arrow::ResultBudget) -> Self {
        Self {
            most_bytes: budget.bytes(),
            rows: Vec::new(),
            bytes: 0,
        }
    }

    /// How many rows have been accepted so far, which a completeness check compares against.
    #[inline]
    #[must_use]
    pub const fn delivered(&self) -> usize {
        self.rows.len()
    }

    /// What the accepted rows have already spent of the budget.
    #[inline]
    #[must_use]
    pub const fn spent_bytes(&self) -> usize {
        self.bytes
    }

    /// Keeps one row, refusing where it would take the stream past the budget.
    ///
    /// # Errors
    ///
    /// [`RowBudgetExceeded::OverBudget`] where this row would take the collected result over the
    /// ceiling.
    pub fn push(&mut self, cells: Vec<Value>) -> Result<(), RowBudgetExceeded> {
        let rendered = cells
            .iter()
            .fold(0_usize, |bytes, cell| bytes.saturating_add(cell.rendered_len()));
        let row = core::mem::size_of::<Vec<Value>>()
            .saturating_add(cells.len().saturating_mul(core::mem::size_of::<Value>()))
            .saturating_add(rendered);
        let spending = self.bytes.saturating_add(row.saturating_mul(ROW_COPIES));
        if spending > self.most_bytes {
            return Err(RowBudgetExceeded::OverBudget {
                most_bytes: self.most_bytes,
            });
        }
        self.bytes = spending;
        self.rows.push(cells);
        Ok(())
    }

    /// The checked result, under `columns`.
    ///
    /// # Errors
    ///
    /// [`MalformedRowSet::RowWidth`] for a ragged result, propagated from
    /// [`RowSet::new`].
    pub fn finish(self, columns: Vec<String>) -> Result<RowSet, MalformedRowSet> {
        RowSet::new(columns, self.rows)
    }
}

/// The rows one anchor's plan produced at boot.
///
/// **A wrapper with a private field, so a boot result cannot be handed back as an answer without a
/// named conversion somebody wrote.** The anchor path and the request path are two ways into a data
/// system running as different identities: `execute` takes the asking subject's credential and
/// cannot be called without one, while
/// [`Warehouse::verify_anchor`](crate::warehouse::Warehouse::verify_anchor) takes none at all and
/// runs as
/// whatever identity the deployment configured - `docs/adr/0008` part 1 decides that for a path with
/// no caller. Two types rather than one so the separation is visible at a call site rather than in a
/// comment, and [`Self::verified_at_boot`] is named to be conspicuous in review and in a grep, the
/// way `crate::identity::Secret::expose_secret` is.
#[derive(Debug, Clone, PartialEq)]
pub struct AnchorRows(RowSet);

impl AnchorRows {
    /// What an adapter returns from a verification run.
    #[inline]
    #[must_use]
    pub const fn of(rows: RowSet) -> Self {
        Self(rows)
    }

    /// The rows, for the boot path that compares them against what an author certified.
    #[inline]
    #[must_use]
    pub const fn verified_at_boot(&self) -> &RowSet {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::{Budgeted, RowBudgetExceeded};
    use crate::warehouse::ResultBudget;

    fn budget(bytes: usize) -> ResultBudget {
        ResultBudget::of_bytes(core::num::NonZeroUsize::new(bytes).expect("a test budget is positive"))
    }

    #[test]
    fn a_collection_under_budget_delivers_every_row() {
        // THE GRACEFUL LIMB, so the refusal assertion below is not passing against a collector that
        // refuses everything. A roomy budget takes every row and renders them under the given
        // columns, with the spent bytes counted as what the rows would cost to hold.
        let mut collected = Budgeted::collecting(budget(1024));
        for cells in [
            vec![crate::warehouse::Value::Integer(1)],
            vec![crate::warehouse::Value::Integer(2)],
        ] {
            collected.push(cells).expect("a roomy budget takes every row");
        }
        assert_eq!(collected.delivered(), 2);
        let set = collected
            .finish(vec![String::from("id")])
            .expect("a rectangular result renders");
        assert_eq!(set.rows().len(), 2);
    }

    #[test]
    fn a_collection_that_would_cross_the_budget_is_refused_at_the_row() {
        // THE MECHANISM a row-collecting adapter would charge by; no adapter uses it today. A budget
        // too small to hold the second row refuses ON that push - so the collector
        // answers the rows that fitted and stops at the one that would cross, rather than
        // collecting the whole result and checking afterwards. Sized from the collector's own cost
        // model so it adapts to `size_of::<Value>` instead of pinning a magic number. The second row
        // is the same size as the first, so the budget of two copies of one row admits one row and
        // refuses a second only at exactly two copies: one copy would admit it, three would refuse
        // the first.
        let single = vec![crate::warehouse::Value::Integer(1)];
        let one_row_cost = core::mem::size_of::<Vec<crate::warehouse::Value>>()
            .saturating_add(single.len().saturating_mul(core::mem::size_of::<crate::warehouse::Value>()))
            .saturating_add(single.iter().map(crate::warehouse::Value::rendered_len).sum::<usize>())
            .saturating_mul(2);
        let mut collected = Budgeted::collecting(budget(one_row_cost));
        collected
            .push(single)
            .expect("the first row, at most the budget in cost, fits");
        assert_eq!(collected.delivered(), 1);
        let error = collected
            .push(vec![crate::warehouse::Value::Integer(1)])
            .expect_err("a second row is charged on top of the first, so it crosses a budget of two copies of one row");
        assert_eq!(
            error,
            RowBudgetExceeded::OverBudget {
                most_bytes: one_row_cost
            },
            "the refusal names the BUDGET and never the demand, the same rule UnannouncedBatch::OverBudget follows"
        );
        assert_eq!(collected.delivered(), 1, "the row that crossed the line is not held");
    }
}
