//! The four `catalogs[].*` scope filters, parsed into newtypes.
//!
//! `environments`, `exclude_environments`, `urn_prefixes`, `exclude_urn_prefixes` -
//! `github.com/telekom/sutura#2138` part c - are parsed into newtypes rather than carried as bare
//! `String`s. An empty prefix or a contradictory allow/deny pair is a deployment mistake refused
//! here rather than interpreted as a permissive filter. The HTTP reader can use these checks
//! before inspecting dataset aspects, and the catalog also applies them to any reader's snapshot.

use std::fmt;

/// A non-empty urn prefix from a `urn_prefixes`/`exclude_urn_prefixes` filter.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UrnPrefix(String);

impl UrnPrefix {
    /// Refuses an empty or whitespace-only prefix - [`ScopeFilterError::EmptyUrnPrefix`] - since
    /// one would match every urn (or none), which no operator means to declare.
    pub fn parse(raw: String) -> Result<Self, ScopeFilterError> {
        if raw.trim().is_empty() {
            return Err(ScopeFilterError::EmptyUrnPrefix);
        }
        Ok(Self(raw))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A non-empty environment token (a urn's `<env>`, e.g. `PROD`) from an `environments`/
/// `exclude_environments` filter, matched case-insensitively against a dataset's own environment.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Environment(String);

impl Environment {
    /// Refuses an empty or whitespace-only environment - [`ScopeFilterError::EmptyEnvironment`].
    pub fn parse(raw: String) -> Result<Self, ScopeFilterError> {
        if raw.trim().is_empty() {
            return Err(ScopeFilterError::EmptyEnvironment);
        }
        Ok(Self(raw))
    }

    /// Whether `other` (a dataset urn's own environment token) names this environment, ignoring
    /// case - `PROD` and `prod` are the same environment, never two filters that happen to agree.
    #[must_use]
    pub fn matches(&self, other: &str) -> bool {
        self.0.eq_ignore_ascii_case(other)
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The four scope filters, parsed and checked for self-contradiction once at construction rather
/// than on every [`DataHubCatalog::in_scope`](crate::DataHubCatalog::in_scope) call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScopeFilters {
    environments: Vec<Environment>,
    exclude_environments: Vec<Environment>,
    urn_prefixes: Vec<UrnPrefix>,
    exclude_urn_prefixes: Vec<UrnPrefix>,
}

impl ScopeFilters {
    /// No filter declared on any axis - every dataset loads. A `const fn` so
    /// [`DataHubCatalog::new`](crate::DataHubCatalog::new) can stay `const` too.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            environments: Vec::new(),
            exclude_environments: Vec::new(),
            urn_prefixes: Vec::new(),
            exclude_urn_prefixes: Vec::new(),
        }
    }

    pub(crate) fn matches_urn(&self, urn: &crate::document::DatasetUrn) -> bool {
        (self.environments.is_empty() || self.environments.iter().any(|allowed| allowed.matches(urn.environment())))
            && !self
                .exclude_environments
                .iter()
                .any(|denied| denied.matches(urn.environment()))
            && self.matches_prefix(urn.as_str())
    }

    fn matches_prefix(&self, urn: &str) -> bool {
        (self.urn_prefixes.is_empty() || self.urn_prefixes.iter().any(|prefix| urn.starts_with(prefix.as_str())))
            && !self
                .exclude_urn_prefixes
                .iter()
                .any(|prefix| urn.starts_with(prefix.as_str()))
    }

    /// Parses the four raw `catalogs[].*` lists, refusing an empty prefix/environment
    /// ([`ScopeFilterError::EmptyUrnPrefix`]/[`ScopeFilterError::EmptyEnvironment`]) or an
    /// environment/prefix that is both allowed and excluded
    /// ([`ScopeFilterError::ContradictoryEnvironment`]/[`ScopeFilterError::ContradictoryUrnPrefix`]) -
    /// a declaration that could never match anything, since the deny-list half always wins.
    pub fn parse(
        environments: Vec<String>,
        exclude_environments: Vec<String>,
        urn_prefixes: Vec<String>,
        exclude_urn_prefixes: Vec<String>,
    ) -> Result<Self, ScopeFilterError> {
        let environments: Vec<Environment> = environments.into_iter().map(Environment::parse).collect::<Result<_, _>>()?;
        let exclude_environments: Vec<Environment> = exclude_environments
            .into_iter()
            .map(Environment::parse)
            .collect::<Result<_, _>>()?;
        let urn_prefixes: Vec<UrnPrefix> = urn_prefixes.into_iter().map(UrnPrefix::parse).collect::<Result<_, _>>()?;
        let exclude_urn_prefixes: Vec<UrnPrefix> = exclude_urn_prefixes
            .into_iter()
            .map(UrnPrefix::parse)
            .collect::<Result<_, _>>()?;

        for allowed in &environments {
            if exclude_environments.iter().any(|denied| denied.matches(allowed.as_str())) {
                return Err(ScopeFilterError::ContradictoryEnvironment(allowed.as_str().to_owned()));
            }
        }
        for allowed in &urn_prefixes {
            // An allowed prefix that an exclude prefix covers (equal or shorter) can match nothing.
            if exclude_urn_prefixes
                .iter()
                .any(|denied| allowed.as_str().starts_with(denied.as_str()))
            {
                return Err(ScopeFilterError::ContradictoryUrnPrefix(allowed.as_str().to_owned()));
            }
        }

        Ok(Self {
            environments,
            exclude_environments,
            urn_prefixes,
            exclude_urn_prefixes,
        })
    }

    #[must_use]
    pub fn environments(&self) -> &[Environment] {
        &self.environments
    }

    #[must_use]
    pub fn exclude_environments(&self) -> &[Environment] {
        &self.exclude_environments
    }

    #[must_use]
    pub fn urn_prefixes(&self) -> &[UrnPrefix] {
        &self.urn_prefixes
    }

    #[must_use]
    pub fn exclude_urn_prefixes(&self) -> &[UrnPrefix] {
        &self.exclude_urn_prefixes
    }
}

/// A declared scope filter that cannot be honoured as written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScopeFilterError {
    #[error("a urn_prefixes/exclude_urn_prefixes entry cannot be empty")]
    EmptyUrnPrefix,
    #[error("an environments/exclude_environments entry cannot be empty")]
    EmptyEnvironment,
    #[error("environment {0:?} is in both environments and exclude_environments")]
    ContradictoryEnvironment(String),
    #[error("urn prefix {0:?} is in both urn_prefixes and exclude_urn_prefixes")]
    ContradictoryUrnPrefix(String),
}

impl fmt::Display for Environment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for UrnPrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_urn_prefix_is_refused() {
        assert_eq!(
            ScopeFilters::parse(Vec::new(), Vec::new(), vec![String::new()], Vec::new()),
            Err(ScopeFilterError::EmptyUrnPrefix)
        );
    }

    #[test]
    fn an_empty_exclude_urn_prefix_is_refused() {
        assert_eq!(
            ScopeFilters::parse(Vec::new(), Vec::new(), Vec::new(), vec![String::new()]),
            Err(ScopeFilterError::EmptyUrnPrefix)
        );
    }

    #[test]
    fn an_empty_environment_is_refused() {
        assert_eq!(
            ScopeFilters::parse(vec![String::new()], Vec::new(), Vec::new(), Vec::new()),
            Err(ScopeFilterError::EmptyEnvironment)
        );
    }

    #[test]
    fn an_empty_exclude_environment_is_refused() {
        assert_eq!(
            ScopeFilters::parse(Vec::new(), vec![String::new()], Vec::new(), Vec::new()),
            Err(ScopeFilterError::EmptyEnvironment)
        );
    }

    #[test]
    fn the_same_environment_allowed_and_excluded_is_refused() {
        assert_eq!(
            ScopeFilters::parse(vec![String::from("PROD")], vec![String::from("PROD")], Vec::new(), Vec::new()),
            Err(ScopeFilterError::ContradictoryEnvironment(String::from("PROD")))
        );
    }

    /// Case-insensitive matching ([`Environment::matches`]) means `PROD` and `prod` name the same
    /// environment, so allowing one and excluding the other is exactly as contradictory as
    /// allowing and excluding the identical spelling.
    #[test]
    fn the_same_environment_in_different_case_allowed_and_excluded_is_refused() {
        assert_eq!(
            ScopeFilters::parse(vec![String::from("PROD")], vec![String::from("prod")], Vec::new(), Vec::new()),
            Err(ScopeFilterError::ContradictoryEnvironment(String::from("PROD")))
        );
    }

    #[test]
    fn the_same_urn_prefix_allowed_and_excluded_is_refused() {
        assert_eq!(
            ScopeFilters::parse(
                Vec::new(),
                Vec::new(),
                vec![String::from("urn:li:dataset:(urn:li:dataPlatform:bigquery,fct")],
                vec![String::from("urn:li:dataset:(urn:li:dataPlatform:bigquery,fct")]
            ),
            Err(ScopeFilterError::ContradictoryUrnPrefix(String::from(
                "urn:li:dataset:(urn:li:dataPlatform:bigquery,fct"
            )))
        );
    }

    #[test]
    fn a_whitespace_only_prefix_or_environment_is_refused() {
        assert_eq!(UrnPrefix::parse(String::from("  ")), Err(ScopeFilterError::EmptyUrnPrefix));
        assert_eq!(
            Environment::parse(String::from("\t")),
            Err(ScopeFilterError::EmptyEnvironment)
        );
    }

    #[test]
    fn an_allowed_prefix_covered_by_a_shorter_excluded_prefix_is_refused() {
        assert_eq!(
            ScopeFilters::parse(
                Vec::new(),
                Vec::new(),
                vec![String::from("urn:li:dataset:(urn:li:dataPlatform:bigquery,fct")],
                vec![String::from("urn:li:dataset:(urn:li:dataPlatform:bigquery")]
            ),
            Err(ScopeFilterError::ContradictoryUrnPrefix(String::from(
                "urn:li:dataset:(urn:li:dataPlatform:bigquery,fct"
            )))
        );
    }

    #[test]
    fn disjoint_filters_parse() {
        let filters = ScopeFilters::parse(
            vec![String::from("PROD")],
            vec![String::from("DEV")],
            vec![String::from("urn:li:dataset:(urn:li:dataPlatform:bigquery,fct")],
            vec![String::from("urn:li:dataset:(urn:li:dataPlatform:bigquery,dim")],
        )
        .expect("disjoint filters are not contradictory");
        assert_eq!(filters.environments().len(), 1);
        assert_eq!(filters.exclude_environments().len(), 1);
    }

    #[test]
    fn environment_matching_ignores_case() {
        let prod = Environment::parse(String::from("PROD")).expect("PROD is not empty");
        assert!(prod.matches("prod"));
        assert!(prod.matches("PROD"));
        assert!(!prod.matches("dev"));
    }
}
