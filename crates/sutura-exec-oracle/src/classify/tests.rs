use crate::OracleError;

/// A text the adapter refuses itself was not decided by a grant - the answer the in-process and
/// the columnar adapters give for the same case.
#[test]
fn a_text_screened_out_before_the_server_is_not_a_source_refusal() {
    assert!(!super::source_refused(&OracleError::RawNotQuery));
}
