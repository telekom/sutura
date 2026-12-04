//! A dataset urn read as a platform and a table, and the urn a relationship endpoint must name.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::HttpReaderError;
use super::harvest::{EndpointModel, harvest_dataset, one_endpoint};
use super::{build_dataset_query, escape_lucene};
use crate::document::DatasetAspect;

fn urn(name: &str) -> String {
    format!("urn:li:dataset:(urn:li:dataPlatform:bigquery,{name},PROD)")
}

fn entity(name: &str) -> Value {
    json!({
        "urn": urn(name),
        "schemaMetadata": { "value": { "fields": [{ "fieldPath": "order_id" }] } },
    })
}

/// `harvest_dataset` in strict mode, unwrapped - strict never returns `Ok(None)`, only `Ok(Some(_))`
/// or `Err`, so these pre-existing tests (which only ever exercised the strict refusal path) keep
/// their original shape.
fn harvest(entity: &Value, read: &mut BTreeSet<String>) -> Result<DatasetAspect, HttpReaderError> {
    harvest_dataset(entity, read, true, &mut Vec::new()).map(|dataset| dataset.expect("strict harvest never skips"))
}

#[test]
fn a_qualified_urn_is_read_as_its_platform_and_its_whole_table() {
    let dataset = harvest(&entity("acme.sales.orders"), &mut BTreeSet::new()).expect("a qualified urn is read");
    assert_eq!((dataset.platform(), dataset.table()), ("bigquery", "acme.sales.orders"));
}

#[test]
fn two_datasets_with_one_last_segment_are_both_read() {
    let mut read = BTreeSet::new();
    let sales = harvest(&entity("acme.sales.orders"), &mut read).expect("the first dataset is read");
    let archive = harvest(&entity("acme.archive.orders"), &mut read).expect("the second dataset is read");
    assert_eq!((sales.table(), archive.table()), ("acme.sales.orders", "acme.archive.orders"));
    assert_eq!(read, BTreeSet::from([urn("acme.archive.orders"), urn("acme.sales.orders")]));
}

/// `one_endpoint` on a relationship whose `to` names `to`, after `acme.sales.orders` is read.
fn endpoint_after_one_read(to: &str) -> Result<EndpointModel, HttpReaderError> {
    let mut read = BTreeSet::new();
    drop(harvest(&entity("acme.sales.orders"), &mut read)?);
    one_endpoint(&json!({ "to": to }), "to", &read, None)
}

fn assert_not_read(to: &str) {
    let refusal = endpoint_after_one_read(to).expect_err("an endpoint naming another urn joins no model");
    assert!(
        matches!(&refusal, HttpReaderError::EndpointNotADatasetRead { field: "to", urn } if urn == to),
        "{refusal:?}"
    );
}

#[test]
fn an_endpoint_joins_a_model_only_through_the_urn_it_was_read_from() {
    assert_eq!(
        endpoint_after_one_read(&urn("acme.sales.orders")).expect("the read urn").0,
        "bigquery__acme__sales__orders"
    );
    assert_not_read(&urn("acme.archive.orders"));
    assert_not_read(&urn("orders"));
}

#[test]
fn an_endpoint_naming_a_bare_urn_on_another_platform_is_refused() {
    assert_not_read("urn:li:dataset:(urn:li:dataPlatform:postgres,orders,PROD)");
}

#[test]
fn an_endpoint_naming_a_bare_urn_on_the_read_platform_is_refused() {
    assert_not_read(&urn("orders"));
}

#[test]
fn an_endpoint_on_each_platform_joins_the_model_read_from_its_own_urn() {
    let bigquery = urn("acme.sales.customers");
    let postgres = "urn:li:dataset:(urn:li:dataPlatform:postgres,orders_db.public.customers,PROD)";
    let mut read = BTreeSet::new();
    drop(harvest(&entity("acme.sales.customers"), &mut read).expect("the bigquery dataset is read"));
    drop(
        harvest(
            &json!({ "urn": postgres, "schemaMetadata": { "value": { "fields": [{ "fieldPath": "order_id" }] } } }),
            &mut read,
        )
        .expect("the postgres dataset is read"),
    );
    let joined = |to: &str| {
        one_endpoint(&json!({ "to": to }), "to", &read, None)
            .expect("a read urn joins its model")
            .0
    };
    assert_eq!(joined(&bigquery), "bigquery__acme__sales__customers");
    assert_eq!(joined(postgres), "postgres__orders_db__public__customers");
}

/// A reader that serves the datasets a test harvested.
struct Harvested(crate::document::Snapshot);

impl crate::AspectReader for Harvested {
    fn read(&self) -> Result<crate::document::Snapshot, crate::DataHubError> {
        Ok(self.0.clone())
    }
}

#[test]
fn two_urns_that_differ_only_in_their_environment_are_refused_as_a_duplicate_model() {
    let mut read = BTreeSet::new();
    let in_env = |env: &str| {
        json!({
            "urn": format!("urn:li:dataset:(urn:li:dataPlatform:bigquery,acme.sales.orders,{env})"),
            "schemaMetadata": { "value": { "fields": [{ "fieldPath": "order_id" }] } },
        })
    };
    let datasets = vec![
        harvest(&in_env("PROD"), &mut read).expect("the PROD urn is read"),
        harvest(&in_env("DEV"), &mut read).expect("the DEV urn is read"),
    ];
    let source = sutura_domain::model::SourceName::parse("local").expect("a test name is a name");
    let catalog = crate::DataHubCatalog::new(
        source.clone(),
        sutura_domain::pinned::DefinitionVersion::parse("test").expect("a test version is a version"),
        std::collections::BTreeMap::from([(String::from("bigquery"), source)]),
        Harvested(crate::document::Snapshot::new(datasets, Vec::new(), Vec::new())),
    )
    .with_strict(true);
    let refused = sutura_domain::pinned::SemanticCatalog::load(&catalog).expect_err("one model twice is refused");
    assert!(
        matches!(
            refused,
            crate::DataHubError::Inconsistent {
                cause: sutura_domain::catalog::InconsistentDefinitions::DuplicateModel { ref model }
            } if model.as_str() == "bigquery__acme__sales__orders"
        ),
        "{refused:?}"
    );
}

#[test]
fn escaping_a_colon_and_parens_matches_the_live_probe() {
    assert_eq!(escape_lucene("urn:li:tag:pii"), "urn\\:li\\:tag\\:pii");
    assert_eq!(escape_lucene("urn:li:dataset:(a,b)"), "urn\\:li\\:dataset\\:\\(a,b\\)");
}

#[test]
fn escaping_whitespace_keeps_it_one_term() {
    // Unescaped, Lucene treats a space as an implicit term separator - a value containing one
    // would otherwise split into several terms instead of matching as a single literal.
    assert_eq!(escape_lucene("has space"), "has\\ space");
    assert_eq!(escape_lucene("tab\ttab"), "tab\\\ttab");
}

#[test]
fn every_documented_special_character_is_escaped() {
    for ch in [
        '+', '-', '&', '|', '!', '(', ')', '{', '}', '[', ']', '^', '"', '~', '*', '?', ':', '\\', '/',
    ] {
        let escaped = escape_lucene(&ch.to_string());
        assert_eq!(escaped, format!("\\{ch}"), "operator {ch:?} was not escaped");
    }
}

#[test]
fn an_unsafe_value_splices_into_the_built_query_as_a_single_escaped_term() {
    let query = build_dataset_query(&[], &[], &[], &["has space & a (paren)"], &[], &[], &[])
        .expect("well under the query length limit")
        .expect("a domain filter is a filter");
    assert_eq!(query, "domains:has\\ space\\ \\&\\ a\\ \\(paren\\)");
}

#[test]
fn no_filter_at_all_builds_no_query() {
    assert_eq!(
        build_dataset_query(&[], &[], &[], &[], &[], &[], &[]).expect("well under the query length limit"),
        None
    );
}

#[test]
fn one_platform_alone_builds_a_bare_platform_clause() {
    let query = build_dataset_query(&["bigquery"], &[], &[], &[], &[], &[], &[])
        .expect("well under the query length limit")
        .expect("a platform is a filter");
    assert_eq!(query, "platform:bigquery");
}

#[test]
fn two_platforms_are_or_joined_and_parenthesised() {
    let query = build_dataset_query(&["bigquery", "snowflake"], &[], &[], &[], &[], &[], &[])
        .expect("well under the query length limit")
        .expect("two platforms are a filter");
    assert_eq!(query, "(platform:bigquery OR platform:snowflake)");
}

#[test]
fn every_axis_combines_with_and_and_deny_lists_negate() {
    let query = build_dataset_query(
        &["bigquery"],
        &["PROD"],
        &["DEV"],
        &["urn:li:domain:finance"],
        &[],
        &[],
        &["urn:li:tag:deprecated"],
    )
    .expect("well under the query length limit")
    .expect("every axis together is a filter");
    assert_eq!(
        query,
        "platform:bigquery AND origin:PROD AND NOT origin:DEV AND domains:urn\\:li\\:domain\\:finance \
         AND NOT tags:urn\\:li\\:tag\\:deprecated"
    );
}

/// A deployment-supplied value holding Lucene syntax - an injected boolean operator, a second
/// field reference, a grouping paren, a quote, a wildcard or a raw newline - must splice into the
/// built query as exactly one literal term for its field, never as extra Lucene syntax of its
/// own. Each case here would, unescaped, either widen the query (an injected `OR`/`AND`) or point
/// it at an attacker-chosen field (`x:y`) instead of the one `build_dataset_query` assigned it to.
#[test]
fn an_injected_lucene_operator_or_field_reference_stays_one_escaped_term() {
    for value in ["PROD OR platform:x", "a AND b", "x:y", "(a)", "line one\nline two", "\"", "*"] {
        let query = build_dataset_query(&[], &[value], &[], &[], &[], &[], &[])
            .expect("well under the query length limit")
            .expect("an environment filter is a filter");
        assert_eq!(
            query,
            format!("origin:{}", escape_lucene(value)),
            "{value:?} must splice in as exactly origin's own single escaped term"
        );
    }
}

#[test]
fn equals_and_angle_brackets_are_escaped() {
    for ch in ['=', '<', '>'] {
        let escaped = escape_lucene(&ch.to_string());
        assert_eq!(escaped, format!("\\{ch}"), "operator {ch:?} was not escaped");
    }
}

#[test]
fn a_query_over_the_length_limit_is_a_typed_refusal_not_a_request() {
    let huge = "x".repeat(super::MAX_DATASET_QUERY_LEN);
    let error = build_dataset_query(&[], &[&huge], &[], &[], &[], &[], &[]).expect_err("over the limit is refused");
    assert_eq!(error.attempted_len(), format!("origin:{huge}").len());
    assert!(
        error.to_string().contains(&super::MAX_DATASET_QUERY_LEN.to_string()),
        "the refusal should name the limit: {error}"
    );
}
