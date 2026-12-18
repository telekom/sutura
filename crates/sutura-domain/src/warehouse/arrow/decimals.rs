//! A whole decimal is an integer exactly where it fits an `i64`.
//!
//! Its own file, not a test appended to `tests.rs`: the new test ends with the same lines as the one
//! before it, so `git diff` can print it shifted up over that test's closing braces, which the
//! causality gate reads as an edit of that test.

use std::sync::Arc;

use arrow_array::{ArrayRef, Decimal128Array, Decimal256Array};
use arrow_buffer::i256;

use super::cell;
use crate::warehouse::Value;

type Case = (&'static str, ArrayRef, Value);

fn whole(value: i128) -> ArrayRef {
    Arc::new(
        Decimal128Array::from(vec![value])
            .with_precision_and_scale(38, 0)
            .expect("a test whole decimal has a width and no scale"),
    )
}

fn wide(value: i256) -> ArrayRef {
    Arc::new(
        Decimal256Array::from(vec![value])
            .with_precision_and_scale(76, 0)
            .expect("a test wide decimal has a width and no scale"),
    )
}

#[test]
fn a_whole_decimal_is_an_integer_exactly_where_it_fits_an_i64() {
    // Both edges of `i64`, in both signs, and a `Decimal256` of 2^128 + 5, past even `i128`, where
    // keeping only the low 128 bits would answer the integer 5 for a number that is not 5.
    let below_min = "-9223372036854775809";
    let cases: Vec<Case> = vec![
        ("negative Decimal128", whole(-42), Value::Integer(-42)),
        (
            "Decimal128 at i64::MIN",
            whole(i128::from(i64::MIN)),
            Value::Integer(i64::MIN),
        ),
        (
            "Decimal128 below i64::MIN",
            whole(i128::from(i64::MIN) - 1),
            Value::Text(String::from(below_min)),
        ),
        (
            "Decimal256 at i64::MIN",
            wide(i256::from_i128(i128::from(i64::MIN))),
            Value::Integer(i64::MIN),
        ),
        (
            "Decimal256 below i64::MIN",
            wide(i256::from_i128(i128::from(i64::MIN) - 1)),
            Value::Text(String::from(below_min)),
        ),
        (
            "Decimal256 past i128",
            wide(i256::from_parts(5, 1)),
            Value::Text(String::from("340282366920938463463374607431768211461")),
        ),
    ];
    for (name, array, expected) in cases {
        let read = cell(name, array.as_ref(), 0).expect(name);
        assert_eq!(read, expected, "{name}");
    }
}
