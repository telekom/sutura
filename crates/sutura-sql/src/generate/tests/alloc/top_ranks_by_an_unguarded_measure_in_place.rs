//! A `top` question ranks by the measure's expression when it carries no guard, and by its alias
//! when it does, so a guard's placeholders are not rendered a second time.

use sutura_domain::plan::QueryPlan;
use sutura_domain::query::{Top, TopBy, TopDirection, TopN};

use super::super::month_plan;
use super::guarded_plan::plan;
use crate::dialect::Dialect;
use crate::generate::generate;

fn ranked_by_metric(plan: QueryPlan) -> String {
    let top = Top::new(
        TopN::parse(3).expect("three is a row count"),
        TopBy::Metric,
        TopDirection::Desc,
    );
    let query = generate(&plan.with_top(top), Dialect::DuckDb).expect("a top plan renders");
    query.sql().to_owned()
}

#[test]
fn top_ranks_by_an_unguarded_measure_in_place() {
    let unguarded = ranked_by_metric(month_plan());
    assert!(
        unguarded.contains(r#"ORDER BY SUM("orders"."amount_cents") DESC NULLS LAST"#),
        "{unguarded}"
    );
    let guarded = ranked_by_metric(plan());
    assert!(guarded.contains(r#"ORDER BY "margin" DESC NULLS LAST"#), "{guarded}");
}
