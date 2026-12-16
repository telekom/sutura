use sutura_domain::model::Aggregate;

use super::{AggregateRef, ExpressionError, FieldRef};

#[test]
fn a_sum_over_a_dataset_field_parses_to_its_parts() {
    insta::assert_debug_snapshot!(AggregateRef::parse("SUM(subscriptions.mrr_cents)"), @r#"
    Ok(
        AggregateRef {
            aggregate: Sum,
            target: FieldRef {
                dataset: "subscriptions",
                field: "mrr_cents",
            },
        },
    )
    "#);
}

#[test]
fn count_distinct_has_two_spellings_and_one_meaning() {
    let spelled = AggregateRef::parse("COUNT_DISTINCT(ds.id)").expect("underscore spelling");
    let sql = AggregateRef::parse("count( DISTINCT  ds.id )").expect("SQL spelling");
    assert_eq!(spelled, sql);
    assert_eq!(spelled.aggregate(), Aggregate::CountDistinct);
}

#[test]
fn each_supported_aggregate_maps_to_its_domain_aggregate() {
    for (word, aggregate) in [
        ("SUM", Aggregate::Sum),
        ("avg", Aggregate::Avg),
        ("Min", Aggregate::Min),
        ("MAX", Aggregate::Max),
        ("COUNT", Aggregate::Count),
    ] {
        let parsed = AggregateRef::parse(&format!(" {word}( ds.col ) ")).expect("a supported aggregate");
        assert_eq!(parsed.aggregate(), aggregate);
        assert_eq!((parsed.target().dataset(), parsed.target().field()), ("ds", "col"));
    }
}

#[test]
fn every_unsupported_shape_is_refused_with_its_own_error() {
    let cases = [
        ("", ExpressionError::Size),
        ("   ", ExpressionError::Size),
        ("ds.col", ExpressionError::NotACall),
        ("SUM(ds.col", ExpressionError::NotACall),
        ("SUM(ds.col) + 1", ExpressionError::NotACall),
        ("MEDIAN(ds.col)", ExpressionError::UnsupportedAggregate),
        ("SUM(*)", ExpressionError::Star),
        ("COUNT(*)", ExpressionError::Star),
        ("SUM(ABS(ds.col))", ExpressionError::Operator),
        ("SUM(ds.a * ds.b)", ExpressionError::Operator),
        ("SUM(ds.a - 1)", ExpressionError::Operator),
        ("SUM(ds.a) FILTER (WHERE ds.b)", ExpressionError::Operator),
        ("SUM(CASE WHEN ds.a THEN 1 END)", ExpressionError::Operator),
        ("SUM(DISTINCT ds.col)", ExpressionError::Operator),
        ("AVG(DISTINCT ds.col)", ExpressionError::Operator),
        ("SUM(col)", ExpressionError::Reference),
        ("SUM(a.b.c)", ExpressionError::Reference),
        ("SUM(.col)", ExpressionError::Reference),
        ("SUM(1.5)", ExpressionError::Reference),
        ("SUM()", ExpressionError::Reference),
        ("COUNT(DISTINCT)", ExpressionError::Reference),
    ];
    for (raw, expected) in cases {
        assert_eq!(AggregateRef::parse(raw), Err(expected), "{raw:?}");
    }
    assert_eq!(
        AggregateRef::parse(&format!("SUM(ds.{})", "a".repeat(300))),
        Err(ExpressionError::Size)
    );
}

#[test]
fn a_field_reference_is_two_plain_identifiers() {
    insta::assert_debug_snapshot!(FieldRef::parse("subscriptions.month"), @r#"
    Ok(
        FieldRef {
            dataset: "subscriptions",
            field: "month",
        },
    )
    "#);
    for raw in ["month", "a.b.c", "a.", ".b", "a b.c", "a.b-c", "1a.b", "a.b;"] {
        assert_eq!(FieldRef::parse(raw), Err(ExpressionError::Reference), "{raw:?}");
    }
}

/// A fixed-seed generator, so a failure replays.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, bound: usize) -> usize {
        let bound = u64::try_from(bound).expect("small");
        usize::try_from(self.next().rem_euclid(bound)).expect("small")
    }

    fn pick<T>(&mut self, items: &[T]) -> T
    where
        T: Copy,
    {
        items[self.below(items.len())]
    }
}

#[test]
fn generated_valid_aggregates_always_parse_to_the_generated_parts() {
    let mut random = Lcg(7);
    let aggregates = [
        ("SUM", Aggregate::Sum),
        ("AVG", Aggregate::Avg),
        ("MIN", Aggregate::Min),
        ("MAX", Aggregate::Max),
        ("COUNT", Aggregate::Count),
        ("COUNT_DISTINCT", Aggregate::CountDistinct),
    ];
    let idents = ["a", "_x", "orders", "Order_Total", "c1", "z9_"];
    let spaces = ["", " ", "  "];
    for _ in 0..2000 {
        let (word, aggregate) = random.pick(&aggregates);
        let (dataset, field) = (random.pick(&idents), random.pick(&idents));
        let (lead, trail) = (random.pick(&spaces), random.pick(&spaces));
        let raw = format!("{lead}{word}({trail}{dataset}.{field}{trail}){lead}");
        let parsed = AggregateRef::parse(&raw).expect("a generated valid expression");
        assert_eq!(parsed.aggregate(), aggregate, "{raw:?}");
        assert_eq!(
            (parsed.target().dataset(), parsed.target().field()),
            (dataset, field),
            "{raw:?}"
        );
    }
}

#[test]
fn arbitrary_strings_never_panic_and_only_the_one_shape_is_accepted() {
    let mut random = Lcg(11);
    let pieces = [
        "SUM", "COUNT", "DISTINCT", "(", ")", ".", "*", "+", " ", "ds", "col", "_", "1", "'", "\"", ",", "\u{e9}", "\0", "AVG",
        "-",
    ];
    for _ in 0..20_000 {
        let length = random.below(12);
        let raw: String = std::iter::repeat_with(|| random.pick(&pieces)).take(length).collect();
        if AggregateRef::parse(&raw).is_ok() {
            assert!(
                !raw.contains(['*', '+', '-', '\'', '"', ',', '\0']),
                "{raw:?} accepted with an operator"
            );
            assert_eq!(raw.matches('(').count(), 1, "{raw:?}");
        }
    }
}
