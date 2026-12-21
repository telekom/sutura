//! A contract that is reached but not served still holds its metric names, and a name that differs
//! only in case is the same name: the withheld contract still claims it, so no other contract may serve it.

use super::*;

fn revenue_named(model: &str, name: &str) -> Value {
    let mut metric = revenue(model);
    metric["name"] = json!(name);
    metric
}

#[test]
fn a_withheld_contracts_metric_holds_a_case_twin_declared_by_another_contract() {
    for swap in [false, true] {
        let (mut products, mut contracts) = contested_victim();
        products.push(product("p-other", &[("other", "other", None)]));
        contracts.push(with_metrics(
            contract("other", &["invoices"]),
            &[revenue_named("invoices", "Revenue")],
        ));
        if swap {
            products = reordered(products);
        }
        let (outcome, status) = load(&products, &contracts, None);
        let bundle = outcome.expect("the rest of the marketplace loads");
        assert_eq!(routed(&bundle), ["invoices"]);
        assert!(metric_names(&bundle).is_empty(), "swap {swap}: {:?}", metric_names(&bundle));
        assert_eq!(status.counts().get("contested_metric"), Some(&1), "swap {swap}: {status:?}");
    }
}

#[test]
fn the_skipped_twin_is_the_bound_contracts_and_is_reported_as_contested() {
    let (mut products, mut contracts) = contested_victim();
    products.push(product("p-other", &[("other", "other", None)]));
    contracts.push(with_metrics(
        contract("other", &["invoices"]),
        &[revenue_named("invoices", "Revenue")],
    ));
    let (_outcome, status) = load(&products, &contracts, None);
    let contested: Vec<_> = offenders(&status)
        .into_iter()
        .filter(|(reason, ..)| *reason == "contested_metric")
        .collect();
    assert_eq!(
        contested,
        [("contested_metric", String::from("other"), Some(String::from("Revenue")))],
        "{status:?}"
    );
}

#[test]
fn two_bound_contracts_declaring_case_twins_are_both_skipped_as_contested() {
    let products = [
        product("p-a", &[("orders", "a", None)]),
        product("p-b", &[("invoices", "b", None)]),
    ];
    let contracts = [
        with_metrics(contract("a", &["orders"]), &[revenue("orders")]),
        with_metrics(contract("b", &["invoices"]), &[revenue_named("invoices", "Revenue")]),
    ];
    let (outcome, status) = load(&products, &contracts, None);
    let bundle = outcome.expect("the models still load");
    assert!(metric_names(&bundle).is_empty(), "{:?}", metric_names(&bundle));
    let mut skipped = offenders(&status);
    skipped.sort();
    assert_eq!(
        skipped,
        [
            ("contested_metric", String::from("a"), Some(String::from("revenue"))),
            ("contested_metric", String::from("b"), Some(String::from("Revenue"))),
        ],
        "{status:?}"
    );
}
