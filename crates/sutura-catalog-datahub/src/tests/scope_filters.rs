//! The `environments`/`exclude_environments`/`urn_prefixes`/`exclude_urn_prefixes` scope filters
//! (`github.com/telekom/sutura#2138` part c): a dataset a declared filter excludes is scoped out -
//! never offered as a model candidate, with no `Skip`/`LoadReport` entry, the same in strict and
//! non-strict mode. `domains`/`tags` filters are explicitly out of scope and are not tested here.

use super::*;
use crate::document::DatasetUrn;

/// `fct_order` in `PROD`, `dim_customer` in `DEV` - one dataset per environment, otherwise the
/// same corpus shape [`super::dataset`] builds.
fn two_environments() -> Snapshot {
    let prod = dataset("fct_order", &["order_id"], "orders")
        .with_urn(DatasetUrn::parse("urn:li:dataset:(urn:li:dataPlatform:bigquery,fct_order,PROD)").expect("a test urn parses"));
    let dev = dataset("dim_customer", &["customer_id"], "customers").with_urn(
        DatasetUrn::parse("urn:li:dataset:(urn:li:dataPlatform:bigquery,dim_customer,DEV)").expect("a test urn parses"),
    );
    Snapshot::new(vec![prod, dev], Vec::new(), Vec::new())
}

#[test]
fn an_environments_allow_list_keeps_only_the_matching_dataset_with_no_report_entry() {
    let catalog = over(two_environments()).with_scope_filters(vec![String::from("PROD")], Vec::new(), Vec::new(), Vec::new());
    let pinned = catalog.load().expect("the in-scope dataset still loads");
    assert_eq!(
        pinned
            .definitions()
            .models()
            .keys()
            .map(ModelName::to_string)
            .collect::<Vec<_>>(),
        ["bigquery__fct_order"],
        "only the PROD dataset becomes a model"
    );
    assert!(
        catalog.last_report().expect("a report always exists after a load").is_empty(),
        "a scoped-out dataset is not a skip - it is never offered as a candidate at all"
    );
}

#[test]
fn an_exclude_environments_deny_list_drops_the_matching_dataset_with_no_report_entry() {
    let catalog = over(two_environments()).with_scope_filters(Vec::new(), vec![String::from("DEV")], Vec::new(), Vec::new());
    let pinned = catalog.load().expect("the non-excluded dataset still loads");
    assert_eq!(
        pinned
            .definitions()
            .models()
            .keys()
            .map(ModelName::to_string)
            .collect::<Vec<_>>(),
        ["bigquery__fct_order"],
        "the DEV dataset is excluded, PROD is kept"
    );
    assert!(
        catalog.last_report().expect("a report always exists after a load").is_empty(),
        "a scoped-out dataset is not a skip"
    );
}

#[test]
fn a_urn_prefixes_allow_list_keeps_only_the_matching_dataset() {
    let catalog = over(two_environments()).with_scope_filters(
        Vec::new(),
        Vec::new(),
        vec![String::from("urn:li:dataset:(urn:li:dataPlatform:bigquery,fct")],
        Vec::new(),
    );
    let pinned = catalog.load().expect("the matching-prefix dataset still loads");
    assert_eq!(
        pinned
            .definitions()
            .models()
            .keys()
            .map(ModelName::to_string)
            .collect::<Vec<_>>(),
        ["bigquery__fct_order"]
    );
    assert!(catalog.last_report().expect("a report always exists after a load").is_empty());
}

#[test]
fn an_exclude_urn_prefixes_deny_list_drops_the_matching_dataset() {
    let catalog = over(two_environments()).with_scope_filters(
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![String::from("urn:li:dataset:(urn:li:dataPlatform:bigquery,dim")],
    );
    let pinned = catalog.load().expect("the non-excluded dataset still loads");
    assert_eq!(
        pinned
            .definitions()
            .models()
            .keys()
            .map(ModelName::to_string)
            .collect::<Vec<_>>(),
        ["bigquery__fct_order"]
    );
    assert!(catalog.last_report().expect("a report always exists after a load").is_empty());
}

/// No filter declared on an axis means every dataset on that axis loads - the empty-is-permissive
/// default [`DataHubCatalog::in_scope`] documents.
#[test]
fn no_filters_declared_keeps_every_dataset() {
    let catalog = over(two_environments());
    let pinned = catalog.load().expect("with no filters declared, both datasets load");
    assert_eq!(pinned.definitions().models().len(), 2);
}

/// Scoping applies the same way under `strict: true` - a scoped-out dataset is not a defect the
/// way an unusable field or an unmapped platform is, so strict mode does not turn it into a
/// refusal.
#[test]
fn scope_filters_apply_the_same_way_in_strict_mode() {
    let catalog = over(two_environments())
        .with_scope_filters(vec![String::from("PROD")], Vec::new(), Vec::new(), Vec::new())
        .with_strict(true);
    let pinned = catalog
        .load()
        .expect("strict mode still loads with the DEV dataset scoped out, not refused");
    assert_eq!(
        pinned
            .definitions()
            .models()
            .keys()
            .map(ModelName::to_string)
            .collect::<Vec<_>>(),
        ["bigquery__fct_order"]
    );
}

/// Stated limit: a relationship naming a model whose only dataset was scoped out is NOT caught by
/// the dropped-model cascade (`Self::dangling_model_reference`'s own `dropped_models` is built
/// from [`DataHubCatalog::candidate_model_name`], which already excludes anything out of scope) -
/// it is treated exactly like a reference to a model no dataset ever offered, and hard-refuses the
/// load even in non-strict mode. Pins the same split
/// `tests::skip_and_report::a_metric_naming_a_model_no_dataset_ever_offered_still_refuses_the_load`
/// pins from the other direction.
#[test]
fn a_relationship_naming_a_scoped_out_models_name_still_refuses_the_load() {
    let snapshot = Snapshot::new(
        vec![
            dataset("fct_order", &["order_id", "customer_id"], "orders"),
            dataset("dim_customer", &["customer_id"], "customers").with_urn(
                DatasetUrn::parse("urn:li:dataset:(urn:li:dataPlatform:bigquery,dim_customer,DEV)").expect("a test urn parses"),
            ),
        ],
        vec![RelationshipAspect::new(
            String::from("orders_to_customer"),
            String::from(ORDERS),
            String::from("customer_id"),
            String::from(CUSTOMERS),
            String::from("customer_id"),
            Some(Cardinality::NOne),
        )],
        Vec::new(),
    );
    let refused = over(snapshot)
        .with_scope_filters(vec![String::from("PROD")], Vec::new(), Vec::new(), Vec::new())
        .load()
        .expect_err("a relationship naming a scoped-out model's name does not load");
    assert!(
        matches!(
            refused,
            DataHubError::Inconsistent {
                cause: InconsistentDefinitions::RelationshipFromUnknownModel { .. }
                    | InconsistentDefinitions::RelationshipToUnknownModel { .. }
            }
        ),
        "{refused:?}"
    );
}
