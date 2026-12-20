//! A contract that is reached but not served still holds its metric names, and a name that differs
//! only in case is the same name: it is one result label, so no other contract may serve it.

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
