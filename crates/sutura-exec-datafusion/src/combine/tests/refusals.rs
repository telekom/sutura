//! What a combine declines to answer, and which side of the port's split each refusal falls on.
//!
//! Split out of `super` for that file's own `max-lines` reason, along the seam the module header
//! draws: what a combine answers, and what it refuses. `use super::*` reaches every fixture.

use super::*;
use std::sync::Arc;
use sutura_domain::plan::{FederatedAnswerRefusal, FederationCombiner as _};

use crate::combine::CombineError;
use datafusion::arrow::array::{ArrayRef, Decimal128Array, Int64Array, StringArray};
use datafusion::arrow::datatypes::DataType;
use sutura_domain::plan::LinkKind;
use sutura_domain::warehouse::ResultBatches;

#[test]
fn a_float_link_key_is_refused() {
    // `docs/adr/0007`'s float-key rule: formatting a float into an equality lets distinct values
    // collide, so a floating-point link column is refused rather than joined. From the TYPE now,
    // which is why the lookup leg's own link column can be anything at all.
    let plan = sum_plan(true);
    let fact = fact(vec![fact_row("A", real(1.5), Value::Integer(100))]);
    let lookup = lookup(vec![vec![real(1.5), text("north")]]);
    assert_eq!(refusal(&plan, &fact, &lookup), FederatedAnswerRefusal::FloatLinkKey);
}

#[test]
fn an_integer_link_and_a_text_link_are_refused_not_silently_unmatched() {
    // `telekom/sutura#138`. Two legs whose link columns disagree in KIND miss on every row by
    // construction, and the combine used to return that silently: an empty inner answer, or a left
    // answer whose every fact row survived with a null remote side. Both are a wrong answer that
    // looks like a right one.
    let fact = fact(vec![fact_row("A", Value::Integer(1), Value::Integer(100))]);
    let lookup = lookup(vec![vec![text("1"), text("north")]]);
    assert_eq!(
        refusal(&sum_plan(true), &fact, &lookup),
        FederatedAnswerRefusal::LinkTypeMismatch,
        "a left join must not answer a null remote side for a mismatch"
    );
    assert_eq!(
        refusal(&sum_plan(false), &fact, &lookup),
        FederatedAnswerRefusal::LinkTypeMismatch,
        "an inner join must not answer no rows for a mismatch"
    );
}

#[test]
fn two_empty_legs_whose_link_kinds_disagree_are_refused() {
    // **The refusal the Arrow port made reachable, and it was not before.** The hand-written
    // combine decided a link column's kind from the first non-null CELL it found, so with no rows
    // on either side it decided nothing, joined anyway, and answered *no rows* - a right-looking
    // answer to a question that can never have one. An Arrow column carries a declared type whether
    // it has rows or not, so the same mismatch is refused from the schema.
    let plan = sum_plan(true);
    let fact = typed(
        vec![
            ("product_family", DataType::Utf8),
            (link().as_str(), DataType::Utf8),
            (sutura_domain::catalog::TIME_BUCKET_LABEL, DataType::Utf8),
            (leaf(0).as_str(), DataType::Int64),
        ],
        Vec::new(),
        0,
    );
    let lookup = typed(
        vec![(link().as_str(), DataType::Int64), ("region", DataType::Utf8)],
        Vec::new(),
        0,
    );
    assert_eq!(refusal(&plan, &fact, &lookup), FederatedAnswerRefusal::LinkTypeMismatch);
}

#[test]
fn two_empty_legs_whose_link_kinds_agree_answer_no_rows() {
    // The negative control for the cell above, and it is what makes that one a statement about the
    // KINDS rather than about emptiness: the same two empty legs, link columns agreeing, answer an
    // empty result instead of refusing.
    let plan = sum_plan(true);
    let fact = typed(
        vec![
            ("product_family", DataType::Utf8),
            (link().as_str(), DataType::Utf8),
            (sutura_domain::catalog::TIME_BUCKET_LABEL, DataType::Utf8),
            (leaf(0).as_str(), DataType::Int64),
        ],
        Vec::new(),
        0,
    );
    let lookup = typed(
        vec![(link().as_str(), DataType::Utf8), ("region", DataType::Utf8)],
        Vec::new(),
        0,
    );
    let combined = combined(&plan, &fact, &lookup, UNBOUNDED);
    assert!(combined.rows().is_empty(), "{:?}", combined.rows());
    assert_eq!(combined.columns(), &["product_family", "region", "period", "revenue"]);
}

#[test]
fn a_non_numeric_leaf_is_refused_not_counted_as_zero() {
    // A row-speaking adapter returns an exact `DECIMAL` money column as text to keep it exact, and
    // the row builder gives a column of such text `Utf8`. A sum over it cannot certify a number, so
    // it is refused rather than counted as zero.
    let plan = sum_plan(true);
    let fact = fact(vec![fact_row("A", text("c1"), text("11.50"))]);
    assert_eq!(refusal(&plan, &fact, &one_lookup()), FederatedAnswerRefusal::NonNumericLeaf);
}

#[test]
fn a_leaf_mixing_integers_with_exact_integral_text_is_answered_rather_than_refused() {
    // The negative control for the cell above, and it is the behaviour the interior's own row
    // builder buys: a column that mixes a fitting integer with an exact wide one arrives as a
    // zero-scale decimal, which IS numeric - so the total is exact where a text column is refused.
    // The hand-written combine refused this shape as `MixedNumericLeaf`.
    let plan = sum_plan(true);
    let wide = "10000000000000000006";
    let fact = fact(vec![
        fact_row("A", text("c1"), text(wide)),
        fact_row("A", text("c1"), Value::Integer(4)),
    ]);
    let combined = combined(&plan, &fact, &one_lookup(), UNBOUNDED);
    let exact = (wide.parse::<i128>().expect("the fixture is an integer") + 4).to_string();
    assert_eq!(
        combined.rows(),
        &[vec![text("A"), text("north"), text("2026-06"), text(&exact)]]
    );
}

#[test]
fn a_failing_ratio_guard_refuses_a_zero_denominator() {
    // A definition that declared `fails` asked for exactly this, and the refusal is the combine's
    // rather than the presentation edge's: `ResultBatches::to_rows` would refuse the non-finite
    // double too, but as a data-system failure - which invites a retry that refuses again.
    let plan = failing_ratio_plan();
    let fact = two_leaf_fact(vec![vec![
        text("A"),
        text("c1"),
        text("2026-06"),
        Value::Integer(100),
        Value::Integer(0),
    ]]);
    assert_eq!(refusal(&plan, &fact, &one_lookup()), FederatedAnswerRefusal::NonFinite);
}

#[test]
fn a_failing_ratio_over_a_nonzero_denominator_answers() {
    // The negative control: the same plan with a denominator answers, so the cell above is about
    // the ZERO and not about the guard refusing every ratio.
    let plan = failing_ratio_plan();
    let fact = two_leaf_fact(vec![vec![
        text("A"),
        text("c1"),
        text("2026-06"),
        Value::Integer(100),
        Value::Integer(4),
    ]]);
    let combined = combined(&plan, &fact, &one_lookup(), UNBOUNDED);
    assert_eq!(
        combined.rows(),
        &[vec![text("A"), text("north"), text("2026-06"), real(25.0)]]
    );
}

#[test]
fn an_ambiguous_lookup_link_is_refused() {
    // Two lookup rows for one link value double every measure joined to it, so it is refused rather
    // than certified. The probe is its own `DataFusion` plan over the lookup leg and reads no cell -
    // what it learns is whether a group past one exists.
    let plan = sum_plan(true);
    let fact = fact(vec![fact_row("A", text("c1"), Value::Integer(100))]);
    let lookup = lookup(vec![vec![text("c1"), text("north")], vec![text("c1"), text("south")]]);
    assert_eq!(refusal(&plan, &fact, &lookup), FederatedAnswerRefusal::AmbiguousLink);
}

#[test]
fn two_null_linked_lookup_rows_are_not_ambiguous() {
    // The negative control the probe needs, and it is a real case rather than a symmetry: a null
    // link never joins, so two null-linked lookup rows duplicate nothing. The probe excludes nulls
    // before it counts, and without that this is refused.
    let plan = sum_plan(true);
    let fact = fact(vec![fact_row("A", text("c1"), Value::Integer(100))]);
    let lookup = lookup(vec![
        vec![text("c1"), text("north")],
        vec![Value::Null, text("nowhere")],
        vec![Value::Null, text("elsewhere")],
    ]);
    let combined = combined(&plan, &fact, &lookup, UNBOUNDED);
    assert_eq!(
        combined.rows(),
        &[vec![text("A"), text("north"), text("2026-06"), Value::Integer(100)]]
    );
}

#[test]
fn a_duplicate_leaf_label_is_refused() {
    // Two columns under one label is the one shape a combine cannot disambiguate, and Arrow permits
    // it: `RecordBatch` validates positionally and never reads a field name against its siblings.
    let plan = sum_plan(true);
    let duplicated = typed(
        vec![
            ("product_family", DataType::Utf8),
            (link().as_str(), DataType::Utf8),
            (sutura_domain::catalog::TIME_BUCKET_LABEL, DataType::Utf8),
            (leaf(0).as_str(), DataType::Int64),
            (leaf(0).as_str(), DataType::Int64),
        ],
        vec![
            Arc::new(StringArray::from(vec!["A"])) as ArrayRef,
            Arc::new(StringArray::from(vec!["c1"])) as ArrayRef,
            Arc::new(StringArray::from(vec!["2026-06"])) as ArrayRef,
            Arc::new(Int64Array::from(vec![100_i64])) as ArrayRef,
            Arc::new(Int64Array::from(vec![200_i64])) as ArrayRef,
        ],
        1,
    );
    let error = try_combine(&plan, &duplicated, &one_lookup(), UNBOUNDED).expect_err("a duplicate label is refused");
    assert!(
        matches!(error, CombineError::DuplicateLabels { side: "fact", .. }),
        "{error:?}"
    );
    assert_eq!(
        combiner().answer_not_well_formed(&error),
        None,
        "a duplicate label is this workspace's own wiring, never a refusal about the question"
    );
}

#[test]
fn a_missing_leaf_label_is_a_wiring_defect_and_not_a_refusal() {
    // The splitter and the combiner read the label scheme from ONE function, so a fact result with
    // no leaf column is a defect between the two halves rather than anything a caller asked for.
    let plan = sum_plan(true);
    let without_the_leaf = batches_of(
        vec![
            String::from("product_family"),
            link(),
            String::from(sutura_domain::catalog::TIME_BUCKET_LABEL),
        ],
        vec![vec![text("A"), text("c1"), text("2026-06")]],
    );
    let error = try_combine(&plan, &without_the_leaf, &one_lookup(), UNBOUNDED).expect_err("a missing leaf is refused");
    assert!(matches!(error, CombineError::MissingColumn { side: "fact", .. }), "{error:?}");
    assert_eq!(combiner().answer_not_well_formed(&error), None);
    assert_eq!(combiner().working_set_exhausted(&error), None);
}

#[test]
fn an_answer_that_crosses_the_working_set_ceiling_is_refused_not_truncated() {
    // **The bound, biting on a real operator.** The ceiling sizes this call's own memory pool, so
    // the join build side and the aggregate state reserve against it - and a reservation over it
    // fails immediately with nowhere to spill. A refusal is honest in the way a truncated answer is
    // not: a caller sees that the question is too wide rather than a result that stopped early.
    let plan = sum_plan(true);
    let rows: Vec<Vec<Value>> = (0..2_000_i64)
        .map(|n| fact_row("A", Value::Text(format!("c{n}")), Value::Integer(n)))
        .collect();
    let lookup_rows: Vec<Vec<Value>> = (0..2_000_i64)
        .map(|n| vec![Value::Text(format!("c{n}")), Value::Text(format!("r{n}"))])
        .collect();
    let error =
        try_combine(&plan, &fact(rows), &lookup(lookup_rows), 1).expect_err("a one-byte ceiling refuses the first reservation");
    assert_eq!(
        combiner().working_set_exhausted(&error),
        Some(1),
        "the refusal carries the ceiling that fired: {error:?}"
    );
    assert_eq!(
        combiner().answer_not_well_formed(&error),
        None,
        "the ceiling has its own refusal and must not be classified as one about the data"
    );
}

#[test]
fn the_same_question_under_a_generous_ceiling_answers() {
    // The negative control for the ceiling, and it is not decoration: without it that cell passes
    // just as well against a combine that cannot answer anything at all.
    let plan = sum_plan(true);
    let rows: Vec<Vec<Value>> = (0..2_000_i64)
        .map(|n| fact_row("A", Value::Text(format!("c{n}")), Value::Integer(n)))
        .collect();
    let lookup_rows: Vec<Vec<Value>> = (0..2_000_i64)
        .map(|n| vec![Value::Text(format!("c{n}")), Value::Text(format!("r{n}"))])
        .collect();
    let combined = combined(&plan, &fact(rows), &lookup(lookup_rows), UNBOUNDED);
    assert_eq!(combined.rows().len(), 2_000, "one answer row per remote key");
}

#[test]
fn a_non_finite_leaf_total_is_refused() {
    // The other half of the non-finite check: a float total that leaves the finite range is refused
    // under the metric's own name rather than rendered as `inf` into an answer.
    let plan = sum_plan(true);
    let huge = real(f64::MAX);
    let fact = fact(vec![fact_row("A", text("c1"), huge.clone()), fact_row("A", text("c1"), huge)]);
    assert_eq!(refusal(&plan, &fact, &one_lookup()), FederatedAnswerRefusal::NonFinite);
}

/// A combine of `sum_plan` over `fact` and `lookup` with the link declared as `declared`, un-judged.
fn declared_combine(
    declared: LinkKind,
    include_unmatched: bool,
    fact: &ResultBatches,
    lookup: &ResultBatches,
) -> Result<ResultBatches, CombineError> {
    let plan = sum_plan(include_unmatched).with_link_comparison(Some(declared));
    try_combine(&plan, fact, lookup, UNBOUNDED)
}

fn texts(keys: &[&str]) -> ArrayRef {
    Arc::new(StringArray::from(keys.to_vec()))
}

fn integers(keys: &[i64]) -> ArrayRef {
    Arc::new(Int64Array::from(keys.to_vec()))
}

#[test]
fn a_text_key_that_is_not_an_integer_is_refused_not_dropped() {
    // `telekom/sutura#138`'s defect, one level down: a value that does not cast must not become a
    // NULL, which an inner join drops and a left join parks in the unmatched group. The whole answer
    // is refused, whichever leg carries the text and whichever join kind asks, and the refusal names
    // the two kinds and never the value.
    for include_unmatched in [true, false] {
        let text_fact = fact_linked(DataType::Utf8, texts(&["12", "not-a-number"]));
        let integer_lookup = lookup_linked(DataType::Int64, integers(&[12]));
        let integer_fact = fact_linked(DataType::Int64, integers(&[12]));
        let text_lookup = lookup_linked(DataType::Utf8, texts(&["12", "not-a-number"]));
        for (error, side) in [
            (
                declared_combine(LinkKind::ExactInteger, include_unmatched, &text_fact, &integer_lookup),
                "fact",
            ),
            (
                declared_combine(LinkKind::ExactInteger, include_unmatched, &integer_fact, &text_lookup),
                "lookup",
            ),
        ] {
            let error = error.expect_err("a value that does not cast refuses the answer");
            assert!(
                matches!(error, CombineError::LinkValueNotCast { side: found, from: "text", to: "an exact integer" } if found == side),
                "{error:?}"
            );
            assert_eq!(
                combiner().answer_not_well_formed(&error),
                Some(FederatedAnswerRefusal::LinkValueNotCast)
            );
            assert!(
                !format!("{error} {error:?}").contains("not-a-number"),
                "a join key is caller data"
            );
        }
    }
}

#[test]
fn a_key_past_a_scale_nine_decimal_is_refused() {
    // 10^30 fits `Decimal128(38, 0)` and does not fit `Decimal128(38, 9)`: widened to the other leg's
    // scale it would wrap, so the cast refuses it instead.
    let fact: ArrayRef = Arc::new(
        Decimal128Array::from(vec![10_i128.pow(30)])
            .with_precision_and_scale(38, 0)
            .expect("an integral decimal"),
    );
    let lookup: ArrayRef = Arc::new(
        Decimal128Array::from(vec![7_000_000_000_i128])
            .with_precision_and_scale(38, 9)
            .expect("a scale-nine decimal"),
    );
    let error = declared_combine(
        LinkKind::ExactDecimal,
        true,
        &fact_linked(DataType::Decimal128(38, 0), fact),
        &lookup_linked(DataType::Decimal128(38, 9), lookup),
    )
    .expect_err("a value past the declared scale refuses the answer");
    assert!(
        matches!(
            error,
            CombineError::LinkValueNotCast {
                side: "fact",
                from: "an exact integer",
                to: "an exact decimal"
            }
        ),
        "{error:?}"
    );
}

#[test]
fn two_text_legs_declared_exact_integer_are_refused() {
    // A cast needs an anchor of the declared kind. Two text legs have none, and they would join
    // on text equality, which is what the declaration says they do not: it is the declaration that
    // no longer fits the data, so it is not `LinkTypeMismatch`.
    let fact = fact_linked(DataType::Utf8, texts(&["1001"]));
    let lookup = lookup_linked(DataType::Utf8, texts(&["1001"]));
    let error = declared_combine(LinkKind::ExactInteger, true, &fact, &lookup).expect_err("no anchor leg");
    assert!(
        matches!(
            error,
            CombineError::LinkKindsNotJoined {
                declared: "an exact integer",
                fact: "text",
                lookup: "text"
            }
        ),
        "{error:?}"
    );
    assert_eq!(
        combiner().answer_not_well_formed(&error),
        Some(FederatedAnswerRefusal::LinkKindsNotJoined)
    );
}

#[test]
fn a_decimal_leg_declared_exact_integer_is_refused() {
    // The decimal's fraction would drop in a cast to an integer and join a row the values do not
    // equal, so the pair is not one the declaration joins.
    let decimals: ArrayRef = Arc::new(
        Decimal128Array::from(vec![7_500_000_000_i128])
            .with_precision_and_scale(38, 9)
            .expect("a scale-nine decimal"),
    );
    let fact = fact_linked(DataType::Int64, integers(&[7]));
    let lookup = lookup_linked(DataType::Decimal128(38, 9), decimals);
    assert_eq!(
        refusal_of(declared_combine(LinkKind::ExactInteger, true, &fact, &lookup)),
        FederatedAnswerRefusal::LinkKindsNotJoined
    );
}

#[test]
fn two_lookup_keys_that_cast_to_one_integer_are_ambiguous() {
    // `1` and `01` are two rows until the cast makes them one key, and one key with two lookup rows
    // doubles every measure under it. The probe runs over the cast leg.
    let fact = fact_linked(DataType::Int64, integers(&[1]));
    let lookup = lookup_linked(DataType::Utf8, texts(&["1", "01"]));
    assert_eq!(
        refusal_of(declared_combine(LinkKind::ExactInteger, true, &fact, &lookup)),
        FederatedAnswerRefusal::AmbiguousLink
    );
}

/// One fact leg of `two_fact_plan` carrying leaf `position`: a text link and the month bucket, one row per key.
fn two_fact_leg(position: usize, keys: &[&str]) -> ResultBatches {
    batches_of(
        vec![
            link(),
            String::from(sutura_domain::catalog::TIME_BUCKET_LABEL),
            leaf(position),
        ],
        keys.iter()
            .map(|key| vec![Value::Text((*key).into()), Value::Text("2026-06".into()), Value::Integer(100)])
            .collect(),
    )
}

fn declared_two_fact(first: &[&str], second: &[&str]) -> Result<ResultBatches, CombineError> {
    let plan = two_fact_plan().with_link_comparison(Some(LinkKind::ExactInteger));
    let lookup = lookup_linked(DataType::Int64, integers(&[1]));
    try_combine_every(&plan, &[two_fact_leg(0, first), two_fact_leg(1, second), lookup], UNBOUNDED)
}

#[test]
fn two_first_fact_keys_that_cast_to_one_integer_are_ambiguous_beside_a_second_fact() {
    // `1` and `01` are two groups at the source and one key after the cast. Each would meet the
    // one second-fact row, so the second fact's leaf would be summed twice and the ratio would
    // read 1 where the declared meaning is 2, with no refusal. The first fact leg is probed once it
    // is cast.
    assert_eq!(
        refusal_of(declared_two_fact(&["1", "01"], &["1"])),
        FederatedAnswerRefusal::AmbiguousLink
    );
}

#[test]
fn a_second_fact_key_that_is_not_an_integer_is_refused_by_the_cast() {
    // The second fact leg is cast as the first is. Left uncast, the engine's own comparison would
    // coerce the text and fail during execution, as no typed refusal.
    let error = declared_two_fact(&["1"], &["not-a-number"]).expect_err("a value that does not cast refuses the answer");
    assert!(
        matches!(
            error,
            CombineError::LinkValueNotCast {
                side: "second_fact",
                from: "text",
                to: "an exact integer"
            }
        ),
        "{error:?}"
    );
}

fn refusal_of(answer: Result<ResultBatches, CombineError>) -> FederatedAnswerRefusal {
    let error = answer.expect_err("this combine is refused");
    combiner()
        .answer_not_well_formed(&error)
        .unwrap_or_else(|| panic!("expected a caller-facing refusal, got {error:?}"))
}

#[test]
fn every_caller_facing_refusal_is_reachable_and_every_wiring_defect_is_not() {
    // **The census over the port's own split**, so a variant that changed sides is a failing cell
    // rather than a caller told to retry something a retry cannot answer. It reads the classifier
    // directly, because the arms reachable through a combine are asserted one by one above and
    // three of these are not reachable through one at all.
    let combiner = combiner();
    for (error, expected) in [
        (CombineError::NonFinite, Some(FederatedAnswerRefusal::NonFinite)),
        (
            CombineError::FloatLinkKey {
                side: "fact",
                arrow_type: String::from("Float64"),
            },
            Some(FederatedAnswerRefusal::FloatLinkKey),
        ),
        (CombineError::AmbiguousLink, Some(FederatedAnswerRefusal::AmbiguousLink)),
        (
            CombineError::LinkTypeMismatch {
                fact: "an exact integer",
                lookup: "text",
            },
            Some(FederatedAnswerRefusal::LinkTypeMismatch),
        ),
        (
            CombineError::LinkKindsNotJoined {
                declared: "an exact integer",
                fact: "text",
                lookup: "text",
            },
            Some(FederatedAnswerRefusal::LinkKindsNotJoined),
        ),
        (
            CombineError::LinkValueNotCast {
                side: "fact",
                from: "text",
                to: "an exact integer",
            },
            Some(FederatedAnswerRefusal::LinkValueNotCast),
        ),
        (
            CombineError::NonNumericLeaf {
                label: String::from("0_leaf_0"),
                arrow_type: String::from("Utf8"),
            },
            Some(FederatedAnswerRefusal::NonNumericLeaf),
        ),
        (
            CombineError::MissingColumn {
                side: "fact",
                label: String::from("0_leaf_0"),
            },
            None,
        ),
        (
            CombineError::DuplicateLabels {
                side: "lookup",
                label: String::from("region"),
            },
            None,
        ),
        (
            CombineError::UnsupportedAggregate {
                aggregate: Aggregate::CountDistinct,
            },
            None,
        ),
        (CombineError::Exhausted { ceiling_bytes: 7 }, None),
        (
            CombineError::LinkTypeNotMapped {
                side: "fact",
                label: String::from("0_link"),
                arrow_type: String::from("Binary"),
            },
            None,
        ),
    ] {
        assert_eq!(
            combiner.answer_not_well_formed(&error),
            expected,
            "classification changed for {error:?}"
        );
    }
    assert_eq!(
        combiner.working_set_exhausted(&CombineError::Exhausted { ceiling_bytes: 7 }),
        Some(7),
        "the ceiling is read off the error, because a per-question bound is nowhere else"
    );
}

/// **The combine's own result budget, held directly.** A bare scan reserves nothing from the pool,
/// so the budget derived from the same ceiling is what the collected answer meets. A full federated
/// question meets the pool first (`docs/adr/0009`'s seventh amendment), which is why this calls
/// `collected` rather than `combine`: nothing above it can hold the two numbers apart.
#[test]
fn a_combined_answer_past_the_result_budget_is_refused_and_never_cut_short() {
    const CEILING: usize = 1024;
    let rows = 200_i64;
    let region: ArrayRef = Arc::new(StringArray::from(
        (0..rows).map(|row| format!("{row:0>512}")).collect::<Vec<String>>(),
    ));
    let amount: ArrayRef = Arc::new(Int64Array::from((0..rows).collect::<Vec<i64>>()));
    let wide = datafusion::arrow::record_batch::RecordBatch::try_from_iter([("region", region), ("amount_cents", amount)])
        .expect("a test batch is rectangular");
    let context = datafusion::prelude::SessionContext::new();
    drop(context.register_batch("wide", wide).expect("an in-memory batch registers"));

    let combiner = combiner();
    let refused = combiner
        .runtime()
        .expect("the combiner holds its runtime")
        .block_on(async {
            let frame = context.table("wide").await.expect("the registered table resolves");
            crate::combine::collected(
                frame,
                CEILING as u64,
                crate::pool::WorkingSet::of_bytes(core::num::NonZeroUsize::new(CEILING).expect("a positive ceiling")),
                deadline(),
            )
            .await
        })
        .expect_err("a wide answer does not fit a kibibyte");

    assert!(
        matches!(refused, CombineError::Exhausted { ceiling_bytes: 1024 }),
        "the result budget refused, not a short answer: {refused:?}"
    );
    assert_eq!(
        combiner.working_set_exhausted(&refused),
        Some(1024),
        "the port reads it as the working-set refusal, which a caller does not retry"
    );
}

/// **A combine with no time left is the port's deadline refusal.** `collected` is called directly
/// for the reason the test above gives: the deadline is read where the engine's plan is built.
#[cfg(feature = "distributed")]
#[test]
fn a_combine_past_the_callers_deadline_is_the_ports_deadline_refusal() {
    use sutura_domain::warehouse::deadline::{Budget, Deadline};

    let opened = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(10))
        .expect("the monotonic clock is more than ten seconds old");
    let spent = Deadline::opened_at(opened, Budget::parse(std::time::Duration::from_secs(1)).expect("a budget"));
    let context = datafusion::prelude::SessionContext::new();
    let combiner = combiner();
    let refused = combiner
        .runtime()
        .expect("the combiner holds its runtime")
        .block_on(async {
            let frame = context.sql("SELECT 1 AS n").await.expect("a constant plans");
            crate::combine::collected(
                frame,
                1024,
                crate::pool::WorkingSet::of_bytes(core::num::NonZeroUsize::new(1024).expect("a positive ceiling")),
                spent,
            )
            .await
        })
        .expect_err("a spent deadline answers nothing");

    assert!(matches!(refused, CombineError::DeadlineExceeded), "{refused:?}");
    assert!(
        combiner.deadline_exceeded(&refused),
        "the port reads it as the deadline refusal"
    );
    assert_eq!(combiner.answer_not_well_formed(&refused), None, "never the question's fault");
    assert_eq!(combiner.working_set_exhausted(&refused), None, "and not the ceiling");
}

#[test]
fn a_combiner_keyed_to_a_subject_discriminates_and_discloses_nothing() {
    // `docs/adr/0039` step 5's wiring, and the property is the NEGATIVE one: two subjects on one
    // source must not produce one compute context, because a federation provider's equality is
    // `name() == name() && compute_context() == compute_context()` and equal contexts are what its
    // optimizer fuses into one federated node executed through one of them.
    //
    // **The limit is asserted too**: what the combiner publishes is a digest, never a subject, and a
    // combiner built without one publishes nothing at all.
    use sutura_domain::identity::{ComputeContext, Subject};
    use sutura_domain::model::SourceName;

    let source = SourceName::parse("warehouse").expect("a test source is a source");
    let raw = "user@example.com";
    let one = combiner().for_subject(ComputeContext::of(
        &source,
        &Subject::verified(raw).expect("a test subject is a subject"),
    ));
    let other = combiner().for_subject(ComputeContext::of(
        &source,
        &Subject::verified("other@example.com").expect("a test subject is a subject"),
    ));
    assert_ne!(
        one.compute_context(),
        other.compute_context(),
        "two subjects on one source must not share a compute context"
    );
    let published = one.compute_context().expect("a keyed combiner publishes its digest");
    assert!(!published.contains(raw), "{published}");
    assert!(!published.contains('@'), "{published}");
    assert!(
        !format!("{one:?}").contains(raw),
        "a combiner's own Debug must not carry a subject"
    );
    assert_eq!(
        combiner().compute_context(),
        None,
        "a combiner a root built with no subject publishes nothing"
    );
}
