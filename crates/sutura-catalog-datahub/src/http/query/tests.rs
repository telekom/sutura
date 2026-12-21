//! `github.com/telekom/sutura#2144`. Moved from `super::super::tests` so `just causality` can hold
//! that shared, on-`main` file at HEAD without it needing symbols absent from `main`.

use super::{build_dataset_query, escape_lucene};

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
