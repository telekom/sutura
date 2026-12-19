//! A two-metric plan whose first metric is a ratio under a three-predicate guard, so that guard
//! renders twice.

use sutura_domain::calendar::{Date, TimeRange};
use sutura_domain::measure::ZeroDenominator;
use sutura_domain::model::{Aggregate, ColumnName, Grain, MetricName, SourceName, TableName};
use sutura_domain::nonempty::NonEmpty;
use sutura_domain::plan::{
    PlanBindings, PlanBucket, PlanColumn, PlanFilter, PlanMeasure, PlanPredicate, PlanTerm, PlannedMeasure, PredicateOrigin,
    QueryPlan, ResultLabel, StatementTables,
};
use sutura_domain::warehouse::ParamValue;

fn col(name: &str) -> PlanColumn {
    PlanColumn::new(
        TableName::parse("orders").expect("a test table is a table"),
        ColumnName::parse(name).expect("a test column is a column"),
    )
}

fn sum(name: &str) -> PlanTerm {
    PlanTerm::Aggregate {
        aggregate: Aggregate::Sum,
        column: col(name),
    }
}

fn equals(column: &str, param: usize) -> PlanPredicate {
    PlanPredicate::Equals {
        column: col(column),
        param,
    }
}

/// `margin` is a ratio (its guard embeds twice) guarded by region, status and tier, `revenue` a sum
/// guarded by region, in that order. The values bound are
/// `[emea, open, gold, apac, 2026-06-01, 2026-07-01]`.
pub(super) fn plan() -> QueryPlan {
    let date = |raw: &str| Date::parse(raw).expect("a test date is a date");
    let measure = |name: &str, measure: PlanMeasure, guard: Vec<PlanPredicate>| {
        let metric = MetricName::parse(name).expect("a test metric is a metric");
        let label = ResultLabel::measure(&metric);
        PlannedMeasure::new(metric, label, measure, guard)
    };
    let margin = measure(
        "margin",
        PlanMeasure::Ratio {
            numerator: sum("profit"),
            denominator: sum("amount"),
            zero_denominator: ZeroDenominator::Null,
        },
        vec![equals("region", 0), equals("status", 1), equals("tier", 2)],
    );
    let revenue = measure(
        "revenue",
        PlanMeasure::Simple { term: sum("amount") },
        vec![equals("region", 3)],
    );
    let filter = |predicate| PlanFilter::new(PredicateOrigin::Definition, predicate);
    let bindings = PlanBindings::parse(
        vec![
            filter(equals("region", 0)),
            filter(equals("status", 1)),
            filter(equals("tier", 2)),
            filter(equals("region", 3)),
            filter(PlanPredicate::AtOrAfter {
                column: col("order_date"),
                param: 4,
            }),
            filter(PlanPredicate::Before {
                column: col("order_date"),
                param: 5,
            }),
        ],
        vec![
            ParamValue::Text("emea".into()),
            ParamValue::Text("open".into()),
            ParamValue::Text("gold".into()),
            ParamValue::Text("apac".into()),
            ParamValue::Date(date("2026-06-01")),
            ParamValue::Date(date("2026-07-01")),
        ],
    )
    .expect("guards first, then the range, bind in placeholder order");
    QueryPlan::with_measures(
        SourceName::parse("local").expect("a test source is a source"),
        NonEmpty::of(margin, vec![revenue]),
        StatementTables::parse(TableName::parse("orders").expect("a test table is a table"), Vec::new())
            .expect("one table is unambiguous"),
        PlanBucket::new(ResultLabel::bucket(), Grain::Month, col("order_date")),
        Vec::new(),
        bindings,
        TimeRange::new(date("2026-06-01"), date("2026-07-01")).expect("a test range is a range"),
    )
}
