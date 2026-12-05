//! What a [`FederatedPlan`] refuses to BE, which is the whole of what this suite is about now.
//!
//! **The combine's own arithmetic used to be asserted here and is not any more.** `docs/adr/0039`
//! step 3 moved the combine to a `DataFusion` plan in `sutura-exec-datafusion`, so its cells moved
//! with it - a suite asserting on a pure function that no longer exists would be a suite asserting
//! on nothing. What is left is the constructor's refusals, which are properties of the plan TYPE
//! and of the closed aggregate vocabulary rather than of anything that executes: they hold whatever
//! combines.
//!
//! Beside the implementation, and the reason is the causality gate - see `crate::plan::federated`'s
//! own header.

use crate::catalog::ColumnType;
use crate::federation::Federation;
use crate::measure::{AggregatedColumn, Measure, Term};
use crate::model::{Aggregate, DimensionName, Grain, InvalidIdentifier, MetricName, TableName};
use crate::plan::leg::LegPlan;
use crate::plan::{
    AnswerKey, FederatedPlan, FederatedPlanError, InternalLabel, LinkKind, PlanBindings, PlanBucket, PlanColumn,
    QuotedColumnType, ResultLabel, StatementTables,
};

mod fixtures;
use fixtures::*;

/// More than one lookup leg, and a lookup leg that joins onto another.
#[cfg(test)]
mod fan_in;

/// A relationship with more than one key: one link column per key part.
#[cfg(test)]
mod link_parts;

#[test]
fn a_plan_with_two_legs_on_one_source_does_not_construct() {
    // The constructor is the newtype convention: a plan that is not a fact leg beside a lookup
    // leg on a different data system is not a value of this type. A lookup passed in the fact
    // slot is the first guard to fire, before any source agreement is even compared.
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        bucket(),
        lookup_leg(),
        None,
        crate::plan::LookupLegs::one(lookup_leg(), true),
        Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents"))),
        vec![AnswerKey::fact(ResultLabel::dimension(&dimension("product_family")))],
    );
    assert!(matches!(plan, Err(FederatedPlanError::NotFact { .. })));
}

#[test]
fn an_internal_label_is_in_a_namespace_no_question_can_name() {
    // **The property first: nothing a catalog author or a caller can write reaches this namespace -
    // for the names resolved by lookup, `DimensionName`/`MetricName`/`TableName`.** Every rendering
    // starts with a digit, which their shared identifier parser refuses as a FIRST character, so it
    // is one refusal for every spelling and length, not a list of reserved words to maintain.
    //
    // `ColumnName` is NOT asserted here any more - `github.com/telekom/sutura#2152` part a gave it
    // its own, wider grammar that deliberately admits a leading digit (a real source names a column
    // `16630`), so `0_link` is no longer refused as a column name either. That is not a hole in this
    // namespace's guarantee: an `InternalLabel` is rendered into a `ResultLabel` and looked up as a
    // `DimensionName` or a `MetricName`, never constructed into a `ColumnName`, so the collision this
    // test rules out never had a `ColumnName` leg to begin with.
    let widest = InternalLabel::Leaf(usize::MAX).label();
    for label in [InternalLabel::link(0).label(), InternalLabel::Leaf(0).label(), widest.clone()] {
        assert!(
            matches!(DimensionName::parse(&label), Err(InvalidIdentifier::BadFirstCharacter { .. })),
            "{label} must not be a dimension name"
        );
        assert!(MetricName::parse(&label).is_err(), "{label} must not be a metric name");
        assert!(TableName::parse(&label).is_err(), "{label} must not be a table name");
    }

    // Then the SPELLING, which this test owns: every other test here takes its labels from the type,
    // so a test that derived this expectation too would assert nothing about what the splitter and
    // the combiner actually agree on.
    assert_eq!(InternalLabel::link(0).label(), "0_link");
    assert_eq!(InternalLabel::Leaf(0).label(), "0_leaf_0");
    assert_eq!(InternalLabel::Leaf(7).label(), "0_leaf_7");

    // And the length, against the limit a data system TRUNCATES at rather than refusing - which
    // turns two distinct leaf columns into one. The scheme this replaced was `metric__{n}`, which
    // over a 63-character metric name was 66 characters; nothing here reads a metric's name, so the
    // widest label a `usize` can index is the bound.
    assert!(
        widest.len() <= 63,
        "an internal label must fit the tightest identifier limit, {widest} is {} characters",
        widest.len()
    );
}

#[test]
fn a_plan_whose_legs_do_not_project_the_link_does_not_construct() {
    // The link is not an answer key, so the answer-key loop never saw it and the combiner reported
    // a missing column when a leg had not projected it. A plan that cannot be joined is not a plan.
    let unlinked = LegPlan::Lookup {
        source: source(REMOTE_SOURCE),
        metric: crate::pinned::stated_digest(crate::model::MetricName::parse("revenue").expect("a test metric is a metric")),
        table: table(FACT).into(),
        keys: vec![key("region", FACT)],
        bindings: PlanBindings::none(),
    };
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        bucket(),
        fact_leg(Vec::new()),
        None,
        crate::plan::LookupLegs::one(unlinked, true),
        Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents"))),
        Vec::new(),
    );
    match plan {
        Err(FederatedPlanError::KeyNotOnLeg { side, ref label }) => {
            assert!(matches!(side, crate::plan::LegAt::Lookup(0)));
            assert_eq!(*label, InternalLabel::link(0).label());
        }
        ref other => panic!("a lookup leg that projects no link is not a plan, got {other:?}"),
    }
}

#[test]
fn a_fact_leg_that_does_not_project_the_link_does_not_construct_either() {
    // **The other arm of the same check, and the reachable one.** The test above builds an unlinked
    // LOOKUP leg, so `KeyNotOnLeg { side: Fact }` was the untested half - and the half that matters:
    // the fact leg is the one the splitter builds from the question's own keys, so a change there
    // that stopped pushing `InternalLabel::link(0)` is what this arm catches. The only production
    // caller no longer erases the cause (`telekom/sutura#338`): it leaves as
    // `sutura_semantic::CompileFailure::NotAssembled`, keeping the side and label this reads.
    let unlinked = LegPlan::Fact {
        source: source(FACT_SOURCE),
        metric: crate::pinned::stated_digest(metric("revenue")),
        tables: StatementTables::only(table(FACT)),
        bucket: bucket(),
        keys: vec![key("product_family", FACT)],
        terms: Vec::new(),
        bindings: PlanBindings::none(),
        range: range(),
    };
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        bucket(),
        unlinked,
        None,
        crate::plan::LookupLegs::one(lookup_leg(), true),
        Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents"))),
        Vec::new(),
    );
    match plan {
        Err(FederatedPlanError::KeyNotOnLeg { side, ref label }) => {
            assert!(matches!(side, crate::plan::LegAt::Fact));
            assert_eq!(*label, InternalLabel::link(0).label());
        }
        ref other => panic!("a fact leg that projects no link is not a plan, got {other:?}"),
    }
}

#[test]
fn a_bucket_that_does_not_match_the_fact_legs_own_does_not_construct() {
    // D9: `bucket` and the fact leg's own bucket are two independently supplied arguments; the one
    // production splitter clones one value into both, so a producer that stops doing that is what
    // this catches.
    let federation = Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents")));
    let mismatched_bucket = PlanBucket::new(
        ResultLabel::bucket(),
        Grain::Week,
        PlanColumn::new(table(FACT), column("week")),
    );
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        mismatched_bucket,
        fact_leg(terms_for(&federation)),
        None,
        crate::plan::LookupLegs::one(lookup_leg(), true),
        federation,
        Vec::new(),
    );
    assert!(matches!(plan, Err(FederatedPlanError::BucketMismatch)), "{plan:?}");
}

#[test]
fn fact_terms_that_do_not_match_the_federations_labels_do_not_construct() {
    // D9: `fact`'s own terms are supplied by the producer rather than derived here, and the one
    // production splitter zips `federation.carried()` with `labels(&federation)` to build them.
    // Empty terms are what a producer with no leaves to project would send, which is never this
    // federation's own shape.
    let federation = Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents")));
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        bucket(),
        fact_leg(Vec::new()),
        None,
        crate::plan::LookupLegs::one(lookup_leg(), true),
        federation,
        Vec::new(),
    );
    assert!(matches!(plan, Err(FederatedPlanError::TermsDoNotMatchFederation)), "{plan:?}");
}

#[test]
fn matching_bucket_and_terms_construct_the_negative_control() {
    // Negative control for the two tests above: the same shapes, unmutated, still construct - so
    // the two refusals are about the mismatch, not about the fixtures being unusable.
    let federation = Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents")));
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        bucket(),
        fact_leg(terms_for(&federation)),
        None,
        crate::plan::LookupLegs::one(lookup_leg(), true),
        federation,
        Vec::new(),
    );
    assert!(plan.is_ok(), "{plan:?}");
}

/// **A distinct count is a key of the fact leg, not a term**, so the plan exists exactly when the
/// leg projects the distinct column under the leaf's own label - the one name the combiner reads it
/// back by.
#[test]
fn a_distinct_count_constructs_when_the_fact_leg_projects_its_key() {
    let plan = try_distinct_plan(fact_leg_keyed_by(vec![distinct_key(0)], Vec::new()));
    assert!(plan.is_ok(), "{plan:?}");
}

/// The twin of the cell above, and the refusal it exists for: a leg that never grouped by the
/// column cannot have its distinct values counted above, so the plan does not exist rather than
/// counting nothing under the metric's own certified name.
#[test]
fn a_distinct_count_whose_key_the_fact_leg_does_not_project_does_not_construct() {
    let refused = try_distinct_plan(fact_leg_keyed_by(Vec::new(), Vec::new())).expect_err("no leaf key, no plan");
    assert!(
        matches!(
            refused,
            FederatedPlanError::KeyNotOnLeg { side: crate::plan::LegAt::Fact, ref label } if *label == InternalLabel::Leaf(0).label()
        ),
        "{refused:?}"
    );
}

/// A pulled-up leaf is a key and never also a term: a leg that projects the distinct column AND
/// carries a term under its label would count one column two ways.
#[test]
fn a_distinct_count_carried_as_a_term_too_does_not_construct() {
    let leg = fact_leg_keyed_by(vec![distinct_key(0)], placeholder_terms(&distinct_federation()));
    let refused = try_distinct_plan(leg).expect_err("a leaf is a key or a term, not both");
    assert!(
        matches!(refused, FederatedPlanError::TermsDoNotMatchFederation),
        "{refused:?}"
    );
}

/// A distinct count over another model's column would need its own fact leg, which counts distinct
/// values per link and so cannot be pulled up - the catalog refuses it at load, and this holds the
/// same shape as a type. The second leg carries a term under the leaf's label, so only the rule
/// about a pulled-up leaf on the second partition refuses.
#[test]
fn a_distinct_count_naming_another_model_does_not_construct() {
    let federation = Federation::of(&Measure::Simple(Term::Aggregate(AggregatedColumn::on_model(
        Aggregate::CountDistinct,
        column("customer_key"),
        crate::model::ModelName::parse("orders").expect("a test model is a model"),
    ))));
    let second = second_fact_carrying(placeholder_terms(&federation));
    let refused = two_fact_plan(federation, second).expect_err("a distinct count cannot ride a second fact leg");
    assert!(
        matches!(refused, FederatedPlanError::TermsDoNotMatchFederation),
        "{refused:?}"
    );
}

/// The negative control for the cells above, and it is not decoration: without it the refusals
/// would pass just as well against a constructor that refused every measure. A sum re-aggregates
/// with a sum, so the same shape constructs.
#[test]
fn a_carried_leaf_that_reaggregates_constructs() {
    assert!(
        try_plan_for("revenue", &Measure::Simple(term(Aggregate::Sum, "mrr_cents")), true).is_ok(),
        "a sum re-aggregates with a sum"
    );
}

/// `telekom/sutura#780`: a second fact leg on the FIRST fact's source constructs. It is its own
/// statement, so the two facts still never share a `FROM` - which is what makes the chasm trap
/// impossible, not the two reading two sources.
#[test]
fn a_second_fact_on_the_first_fact_s_source_constructs() {
    let federation = Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents")));
    let plan = two_fact_plan(federation, second_fact_on(FACT_SOURCE, bucket()));
    assert!(plan.is_ok(), "two statements on one source are a two-fact plan, got {plan:?}");
}

/// A second fact on another data system buckets through the calendar listed on that system, so its
/// bucket column is its own table's. D9 holds the bucket's label, grain and time column, though: a second fact
/// grouped at another grain is refused, so the combiner's join on the bucket label can only ever
/// compare periods of one length - and of one time column.
#[test]
fn a_second_fact_bucketed_through_its_own_calendar_constructs_at_the_plan_s_grain_only() {
    let federation = || Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents")));
    let on = |grain| {
        PlanBucket::new(
            ResultLabel::bucket(),
            grain,
            PlanColumn::new(table("dim_orders"), column("month")),
        )
    };
    let own_calendar = two_fact_plan(federation(), second_fact_on(SECOND_FACT_SOURCE, on(Grain::Month)));
    assert!(
        own_calendar.is_ok(),
        "a second calendar on the second source is a plan, got {own_calendar:?}"
    );
    let coarser = two_fact_plan(federation(), second_fact_on(SECOND_FACT_SOURCE, on(Grain::Week)));
    assert!(
        matches!(coarser, Err(FederatedPlanError::BucketMismatch)),
        "a second fact bucketed at another grain is not a plan, got {coarser:?}"
    );
    let other_column = PlanBucket::new(
        ResultLabel::bucket(),
        Grain::Month,
        PlanColumn::new(table("dim_orders"), column("day")),
    );
    let elsewhere = two_fact_plan(federation(), second_fact_on(SECOND_FACT_SOURCE, other_column));
    assert!(
        matches!(elsewhere, Err(FederatedPlanError::BucketMismatch)),
        "a second fact bucketed on another time column is not a plan, got {elsewhere:?}"
    );
}

/// A leaf naming another model has to be on a second fact leg: with none, the plan does not exist.
/// The first leg carries no term here, so its own label check passes and only the "no second leg
/// for a second model's leaf" rule refuses - a leaf is never silently dropped from the answer.
#[test]
fn a_leaf_naming_another_model_with_no_second_fact_does_not_construct() {
    let federation = Federation::of(&Measure::Simple(Term::Aggregate(AggregatedColumn::on_model(
        Aggregate::Sum,
        column("mrr_cents"),
        crate::model::ModelName::parse("orders").expect("a test model is a model"),
    ))));
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        bucket(),
        fact_leg(Vec::new()),
        None,
        crate::plan::LookupLegs::one(lookup_leg(), true),
        federation,
        Vec::new(),
    );
    assert!(
        matches!(plan, Err(FederatedPlanError::TermsDoNotMatchFederation)),
        "a second model's leaf with no second fact leg is not a plan, got {plan:?}"
    );
}

/// A fact leg grouped by a key only it carries, beside a second fact, does not construct: it would
/// fan the second fact out across that key and null-pad it for every row only the second reached.
#[test]
fn a_fact_side_key_beside_a_second_fact_does_not_construct() {
    let federation = Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents")));
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        bucket(),
        fact_leg(terms_for(&federation)),
        Some(second_fact_leg()),
        crate::plan::LookupLegs::one(lookup_leg(), true),
        federation,
        Vec::new(),
    );
    assert!(
        matches!(plan, Err(FederatedPlanError::FactKeyNotShared { ref label }) if label == "product_family"),
        "a key only the first fact groups by is not a two-fact plan, got {plan:?}"
    );
}

/// Two fact legs that share no key label cannot be joined above - the chasm-trap guard as a type
/// refusal. Without a shared dimension key the combined answer is not one certified number but two
/// unrelated row sets, so the plan does not exist.
#[test]
fn two_facts_that_share_no_key_do_not_construct() {
    let federation = Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents")));
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        bucket(),
        fact_leg(terms_for(&federation)),
        Some(second_fact_leg_with_no_shared_key()),
        crate::plan::LookupLegs::one(lookup_leg(), true),
        federation,
        Vec::new(),
    );
    assert!(
        matches!(plan, Err(FederatedPlanError::FactsShareNoKey)),
        "two facts sharing no key is the chasm trap, got {plan:?}"
    );
}

/// A second fact leg that shares a key with the first but projects no link cannot reach the lookup,
/// so it is refused as `KeyNotOnLeg { side: Fact }` - the second fact's own arm of the link check.
#[test]
fn a_second_fact_that_does_not_project_the_link_does_not_construct() {
    let federation = Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents")));
    let unlinked = LegPlan::Fact {
        source: source(SECOND_FACT_SOURCE),
        metric: crate::pinned::stated_digest(metric("revenue")),
        tables: StatementTables::only(table("dim_orders")),
        bucket: bucket(),
        keys: vec![key("product_family", "dim_orders")],
        terms: Vec::new(),
        bindings: PlanBindings::none(),
        range: range(),
    };
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        bucket(),
        fact_leg(terms_for(&federation)),
        Some(unlinked),
        crate::plan::LookupLegs::one(lookup_leg(), true),
        federation,
        Vec::new(),
    );
    match plan {
        Err(FederatedPlanError::KeyNotOnLeg { side, ref label }) => {
            assert!(matches!(side, crate::plan::LegAt::Fact));
            assert_eq!(*label, InternalLabel::link(0).label());
        }
        ref other => panic!("a second fact that projects no link is not a plan, got {other:?}"),
    }
}

/// A second fact leg over a different source that shares a key with the first constructs - the
/// positive control for the guards above.
#[test]
fn two_facts_sharing_a_key_with_a_lookup_construct() {
    let federation = Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents")));
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        bucket(),
        linked_fact_leg(terms_for(&federation)),
        Some(second_fact_leg()),
        crate::plan::LookupLegs::one(lookup_leg(), true),
        federation,
        Vec::new(),
    );
    assert!(plan.is_ok(), "two facts sharing a key and a lookup is a plan, got {plan:?}");
}

/// The three-leg surface: `legs()` returns the second fact leg between the first fact and the
/// lookup, each under its own source name. A two-fact plan's third leg is a `Fact` over the
/// second fact's source, distinct from the lookup's source and the first fact's. This pins the
/// `legs() -> Vec` change (from `[&LegPlan; 2]` to `Vec`) against a regression that silently
/// drops the second fact or renders it under the lookup's source. The full SQL rendering of a
/// second fact leg is out of scope here: `golden/legs.rs` renders one leg at a time through
/// `generate_leg`, and a second `Fact` reuses the same `generate_leg` path the first one does.
#[test]
fn a_two_fact_plan_legs_lists_the_second_fact_under_its_own_source() {
    let federation = Federation::of(&Measure::Simple(term(Aggregate::Sum, "mrr_cents")));
    let plan = FederatedPlan::new(
        metric("revenue"),
        ResultLabel::measure(&metric("revenue")),
        bucket(),
        linked_fact_leg(terms_for(&federation)),
        Some(second_fact_leg()),
        crate::plan::LookupLegs::one(lookup_leg(), true),
        federation,
        Vec::new(),
    )
    .expect("a valid three-leg plan");
    let legs = plan.legs();
    assert_eq!(legs.len(), 3, "a two-fact plan has three legs: {legs:?}");
    // Execution order: first fact, second fact, lookup.
    assert_eq!(legs[0].source().as_str(), "facts", "the first leg is the metric's own fact");
    assert_eq!(
        legs[1].source().as_str(),
        "second",
        "the second leg is the second fact under its own source"
    );
    assert_eq!(legs[2].source().as_str(), "geo", "the third leg is the lookup");
    // The second fact leg IS a Fact, not a Lookup - that is the surface change: the third
    // position in `legs()` is a second `Fact` rather than a second `Lookup`.
    assert!(
        matches!(legs[1], LegPlan::Fact { .. }),
        "the second fact leg is a Fact, not a Lookup: {:?}",
        legs[1]
    );
}

fn declared(spelling: &str) -> Option<LinkKind> {
    LinkKind::declared(&ColumnType::parse(spelling).expect("a test spelling is a column type"))
}

#[test]
fn a_declared_spelling_reads_as_its_link_kind_and_an_unknown_one_reads_as_none() {
    use LinkKind::{Boolean, Date, ExactDecimal, ExactInteger, Text};
    let cells = [
        ("smallint", Some(ExactInteger)),
        ("INT", Some(ExactInteger)),
        ("Integer", Some(ExactInteger)),
        ("BIGINT", Some(ExactInteger)),
        ("int64", Some(ExactInteger)),
        ("UInt32", Some(ExactInteger)),
        ("VARCHAR(255)", Some(Text)),
        ("varchar(max)", Some(Text)),
        ("VARCHAR2(10 BYTE)", Some(Text)),
        ("character varying", Some(Text)),
        ("STRING", Some(Text)),
        ("DATE", Some(Date)),
        ("BOOLEAN", Some(Boolean)),
        ("bool", Some(Boolean)),
        ("NUMERIC(38,0)", Some(ExactInteger)),
        ("decimal(18, 0)", Some(ExactInteger)),
        ("NUMERIC(38,9)", Some(ExactDecimal)),
        ("numeric (38, 9)", Some(ExactDecimal)),
        ("NUMERIC", None),
        ("NUMERIC(38)", None),
        ("NUMERIC(38,x)", None),
        ("VARCHAR(10", None),
        ("DOUBLE", None),
        ("TIMESTAMP", None),
        ("ARRAY<STRING>", None),
        ("Nullable(Int64)", None),
        ("GEOGRAPHY", None),
    ];
    let wrong: Vec<_> = cells
        .into_iter()
        .filter(|&(spelling, kind)| declared(spelling) != kind)
        .map(|(spelling, kind)| format!("{spelling}: expected {kind:?}, got {:?}", declared(spelling)))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn every_link_kind_reads_as_its_own_word() {
    let words = [
        (LinkKind::ExactInteger, "an exact integer"),
        (LinkKind::ExactDecimal, "an exact decimal"),
        (LinkKind::Text, "text"),
        (LinkKind::Date, "a date"),
        (LinkKind::Boolean, "a boolean"),
    ];
    for (kind, word) in words {
        assert_eq!(kind.word(), word);
    }
}

#[test]
fn a_quoted_column_type_escapes_its_quotes_and_backslashes() {
    let hostile = ColumnType::parse(r#"VARCHAR(") a \" b")"#).expect("a hostile type still parses");
    assert_eq!(QuotedColumnType::from(&hostile).to_string(), r#""VARCHAR(\") a \\\" b\")""#);
}

const KINDS: [LinkKind; 5] = [
    LinkKind::ExactInteger,
    LinkKind::ExactDecimal,
    LinkKind::Text,
    LinkKind::Date,
    LinkKind::Boolean,
];

#[test]
fn the_cast_table_admits_exactly_two_pairs() {
    let casts = [
        (LinkKind::ExactInteger, LinkKind::Text),
        (LinkKind::ExactDecimal, LinkKind::ExactInteger),
    ];
    let wrong: Vec<_> = KINDS
        .into_iter()
        .flat_map(|to| KINDS.into_iter().map(move |from| (to, from)))
        .filter(|&(to, from)| to.reaches(from) != (to == from || casts.contains(&(to, from))))
        .collect();
    assert!(wrong.is_empty(), "pairs that disagree with the closed table: {wrong:?}");
}

#[test]
fn joins_without_a_declaration_is_equality() {
    for a in KINDS {
        for b in KINDS {
            assert_eq!(LinkKind::joins(None, a, b), a == b, "{a:?} against {b:?}");
        }
    }
}

#[test]
fn a_declaration_joins_a_cast_leg_only_to_an_anchor_of_its_own_kind() {
    use LinkKind::{ExactDecimal, ExactInteger, Text};
    let admitted: Vec<_> = KINDS
        .into_iter()
        .map(|kind| (kind, kind, kind))
        .chain([
            (ExactInteger, ExactInteger, Text),
            (ExactInteger, Text, ExactInteger),
            (ExactDecimal, ExactDecimal, ExactInteger),
            (ExactDecimal, ExactInteger, ExactDecimal),
        ])
        .collect();
    let wrong: Vec<_> = KINDS
        .into_iter()
        .flat_map(|declared| {
            KINDS
                .into_iter()
                .flat_map(move |a| KINDS.into_iter().map(move |b| (declared, a, b)))
        })
        .filter(|&triple| LinkKind::joins(Some(triple.0), triple.1, triple.2) != admitted.contains(&triple))
        .collect();
    assert!(
        wrong.is_empty(),
        "(declared, a, b) triples that disagree with the closed table: {wrong:?}"
    );
}

#[test]
fn a_plan_carries_the_comparison_it_is_given_and_none_serialises_as_absent() {
    let plan = try_distinct_plan(fact_leg_keyed_by(vec![distinct_key(0)], Vec::new())).expect("a one-leaf plan constructs");
    assert_eq!(plan.link_comparison(), None, "a plan built without one declares nothing");
    let bare = serde_json::to_value(&plan).expect("a plan serialises");
    assert!(
        bare.get("link_comparison").is_none(),
        "None must not enter the plan dump: {bare}"
    );
    let declared = plan.with_link_comparison(Some(LinkKind::ExactDecimal));
    assert_eq!(declared.link_comparison(), Some(LinkKind::ExactDecimal));
    let dump = serde_json::to_value(&declared).expect("a plan serialises");
    assert_eq!(dump.get("link_comparison"), Some(&serde_json::json!("exact_decimal")));
}
