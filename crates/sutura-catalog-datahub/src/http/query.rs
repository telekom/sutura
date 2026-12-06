//! `github.com/telekom/sutura#2144`. The `dataset` entity list's server-side Lucene `query=`
//! builder, in its own module so `just causality` can hold `super::tests` at HEAD without
//! needing these symbols to exist on `main`.

use std::collections::{BTreeMap, BTreeSet};

use sutura_domain::catalog::{DataHubPlatform, PlatformInstanceKey};

/// Discovery scope. An empty set allows the whole platform, not an empty result.
pub type DatasetPlatformScope = BTreeMap<DataHubPlatform, BTreeSet<PlatformInstanceKey>>;

const INSTANCE_URN: &str = "urn:li:dataPlatformInstance:(urn:li:dataPlatform:";

/// Adds the metadata-only scope to a dataset query. `DataHub` v1.9.1 indexes
/// `DataPlatformInstance.instance` as `platformInstance`; a missing aspect cannot match it.
pub fn restrict_dataset_query(
    query: Option<String>,
    scope: &DatasetPlatformScope,
) -> Result<Option<String>, DatasetQueryTooLong> {
    if scope.is_empty() {
        return Ok(query);
    }
    let platforms = scope.iter().map(|(platform, instances)| {
        let term = format!("platform:{}", escape_lucene(platform.as_str()));
        let urns = instances
            .iter()
            .map(|instance| format!("{INSTANCE_URN}{platform},{instance})"))
            .collect::<Vec<_>>();
        match allow_clause("platformInstance", urns.iter().map(String::as_str)) {
            Some(instances) => format!("({term} AND {instances})"),
            None => term,
        }
    });
    let scope = format!("({})", platforms.collect::<Vec<_>>().join(" OR "));
    checked_query(match query {
        Some(query) => format!("{query} AND {scope}"),
        None => scope,
    })
}

pub(super) fn instance_in_scope(instance_urn: &str, platform: &str, instances: &BTreeSet<PlatformInstanceKey>) -> bool {
    instance_urn
        .strip_prefix(INSTANCE_URN)
        .and_then(|tuple| tuple.strip_suffix(')'))
        .and_then(|tuple| tuple.split_once(','))
        .is_some_and(|(owner, instance)| owner == platform && instances.iter().any(|allowed| allowed.as_str() == instance))
}

/// `github.com/telekom/sutura#2144`. Builds the `dataset` entity list's server-side Lucene `query=` value.
///
/// Stated limits (verified by a live probe against a `DataHub` GMS): a `urn_prefixes`/
/// `exclude_urn_prefixes` filter is NOT built here - the only server-side approximation measured
/// matched a urn prefix as an unbounded substring, not a confirmed prefix match, so pushing it
/// risked silently including or excluding a dataset a deployment did not intend; those two stay
/// client-side-only. An unknown field name in a hand-typed query answers `200` with
/// `totalCount: 0`, not an error - a typo here reads as a silent empty result, not a refusal.
pub fn build_dataset_query(
    platforms: &[&str],
    environments: &[&str],
    exclude_environments: &[&str],
    domains: &[&str],
    exclude_domains: &[&str],
    tags: &[&str],
    exclude_tags: &[&str],
) -> Result<Option<String>, DatasetQueryTooLong> {
    let mut clauses = Vec::new();
    if let Some(clause) = allow_clause("platform", platforms.iter().copied()) {
        clauses.push(clause);
    }
    if let Some(clause) = allow_clause("origin", environments.iter().copied()) {
        clauses.push(clause);
    }
    if let Some(clause) = deny_clause("origin", exclude_environments.iter().copied()) {
        clauses.push(clause);
    }
    if let Some(clause) = allow_clause("domains", domains.iter().copied()) {
        clauses.push(clause);
    }
    if let Some(clause) = deny_clause("domains", exclude_domains.iter().copied()) {
        clauses.push(clause);
    }
    if let Some(clause) = allow_clause("tags", tags.iter().copied()) {
        clauses.push(clause);
    }
    if let Some(clause) = deny_clause("tags", exclude_tags.iter().copied()) {
        clauses.push(clause);
    }
    if clauses.is_empty() {
        return Ok(None);
    }
    checked_query(clauses.join(" AND "))
}

fn checked_query(query: String) -> Result<Option<String>, DatasetQueryTooLong> {
    if query.len() > MAX_DATASET_QUERY_LEN {
        return Err(DatasetQueryTooLong { len: query.len() });
    }
    Ok(Some(query))
}

/// The longest `query=` value this reader will send - `DataHub`'s GMS imposes no documented limit
/// of its own, but an unbounded query assembled from deployment-declared scope filters is an
/// unbounded request URL; this stays comfortably under common proxy/server URL-length limits
/// (most default to 8 KiB or more for the whole request line).
const MAX_DATASET_QUERY_LEN: usize = 4096;

/// [`build_dataset_query`]'s refusal when the assembled `query=` exceeds [`MAX_DATASET_QUERY_LEN`]
/// - a deployment declaring enough scope-filter values to build a query this long gets a typed
///   refusal naming the length, not a request `DataHub`'s GMS may itself reject.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatasetQueryTooLong {
    len: usize,
}

impl DatasetQueryTooLong {
    /// The length the assembled query would have had, in bytes.
    #[must_use]
    pub const fn attempted_len(self) -> usize {
        self.len
    }
}

impl std::fmt::Display for DatasetQueryTooLong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the assembled DataHub query is {} bytes, over the {MAX_DATASET_QUERY_LEN} byte limit",
            self.len
        )
    }
}

impl std::error::Error for DatasetQueryTooLong {}

/// One field's `OR`-joined allow-list, parenthesised when there is more than one value so it
/// combines safely with the `AND`-joined clauses around it.
fn allow_clause<'value>(field: &str, values: impl Iterator<Item = &'value str>) -> Option<String> {
    let terms: Vec<String> = values.map(|value| format!("{field}:{}", escape_lucene(value))).collect();
    match terms.len() {
        0 => None,
        1 => terms.into_iter().next(),
        _ => Some(format!("({})", terms.join(" OR "))),
    }
}

/// The deny-list counterpart to [`allow_clause`]: `NOT (a OR b)`.
fn deny_clause<'value>(field: &str, values: impl Iterator<Item = &'value str>) -> Option<String> {
    allow_clause(field, values).map(|clause| format!("NOT {clause}"))
}

/// Escapes Lucene/Elasticsearch query-syntax special characters so a deployment-supplied urn
/// (a platform, environment, domain or tag name) splices into a `query=` value as a literal
/// rather than as syntax - `:` and `(`/`)` were confirmed necessary by the live probe; the rest
/// of the documented special-character set is escaped defensively. Whitespace is escaped too:
/// unescaped, it is an implicit term separator, not merely an unsafe character - an unescaped
/// space would silently split one value into several Lucene terms rather than leaving it a
/// single literal.
fn escape_lucene(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        if ch.is_whitespace()
            || matches!(
                ch,
                '+' | '-'
                    | '&'
                    | '|'
                    | '!'
                    | '('
                    | ')'
                    | '{'
                    | '}'
                    | '['
                    | ']'
                    | '^'
                    | '"'
                    | '~'
                    | '*'
                    | '?'
                    | ':'
                    | '\\'
                    | '/'
                    | '='
                    | '<'
                    | '>'
            )
        {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

#[cfg(test)]
mod tests;
