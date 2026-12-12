//! PostgreSQL UUID arrives from ADBC as sixteen tagged binary bytes. Convert only that tagged type
//! to its canonical textual representation; arbitrary binary columns remain binary.

use std::sync::Arc;

use arrow_array::{Array as _, ArrayRef, BinaryArray, RecordBatch, StringArray};
use arrow_schema::{DataType, FieldRef, Schema};
use sutura_domain::warehouse::{Accumulating, ResultBatches, ResultBudget};

use super::{AdbcError, session::MOST_RESULT_BYTES};
use crate::PostgresError;

const TYPNAME: &str = "ADBC:postgresql:typname";

pub(super) fn batches(mut batches: ResultBatches) -> Result<ResultBatches, PostgresError> {
    let indexes: Vec<_> = batches
        .schema()
        .fields()
        .iter()
        .enumerate()
        .filter(|(_, field)| {
            field
                .metadata()
                .get(TYPNAME)
                .is_some_and(|kind| kind.eq_ignore_ascii_case("uuid"))
        })
        .map(|(index, _)| index)
        .collect();
    if indexes.is_empty() {
        return Ok(batches);
    }
    let announced = batches.schema();
    let fields: Vec<FieldRef> = announced
        .fields()
        .iter()
        .enumerate()
        .map(|(index, field)| {
            if indexes.contains(&index) {
                Arc::new(field.as_ref().clone().with_data_type(DataType::Utf8))
            } else {
                Arc::clone(field)
            }
        })
        .collect();
    let schema = Arc::new(Schema::new_with_metadata(fields, announced.metadata().clone()));
    let mut output = Accumulating::announcing(Arc::clone(&schema), usize::MAX, ResultBudget::of_bytes(MOST_RESULT_BYTES));
    for batch in batches.batches() {
        let columns: Vec<ArrayRef> = batch
            .columns()
            .iter()
            .enumerate()
            .map(|(index, column)| {
                if !indexes.contains(&index) {
                    return Ok(Arc::clone(column));
                }
                let values = column
                    .as_any()
                    .downcast_ref::<BinaryArray>()
                    .ok_or_else(|| PostgresError::UuidEncoding {
                        column: String::from(batch.schema().field(index).name()),
                    })?;
                let strings = values
                    .iter()
                    .map(|value| value.map(uuid_text).transpose())
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|()| PostgresError::UuidEncoding {
                        column: String::from(batch.schema().field(index).name()),
                    })?;
                Ok(Arc::new(StringArray::from(strings)) as ArrayRef)
            })
            .collect::<Result<_, PostgresError>>()?;
        let converted = RecordBatch::try_new(Arc::clone(&schema), columns).map_err(AdbcError::Batch)?;
        output.push(converted).map_err(AdbcError::Unannounced)?;
    }
    Ok(output.finish().with_prior_executions(batches.take_executions()))
}

fn uuid_text(bytes: &[u8]) -> Result<String, ()> {
    if bytes.len() != 16 {
        return Err(());
    }
    let mut text = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        if matches!(index, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        text.push(nibble(byte >> 4));
        text.push(nibble(byte & 0x0f));
    }
    Ok(text)
}

fn nibble(value: u8) -> char {
    match value {
        0..=9 => char::from(b'0' + value),
        10..=15 => char::from(b'a' + (value - 10)),
        _ => '0',
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn uuid_bytes_are_rendered_as_canonical_lowercase_text() {
        assert_eq!(
            super::uuid_text(&[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]),
            Ok(String::from("00010203-0405-0607-0809-0a0b0c0d0e0f"))
        );
        assert_eq!(super::uuid_text(&[0; 15]).unwrap_err(), ());
    }
}
