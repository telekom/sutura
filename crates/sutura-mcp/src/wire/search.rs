//! Search tool input.

/// Search loaded models across selected catalogs.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(
    dead_code,
    reason = "this wire type describes the shared search request in the transport schema"
)]
pub struct SearchArgs {
    query: Option<String>,
    filters: Option<SearchFilters>,
    limit: Option<u16>,
    catalogs: Option<Vec<String>>,
    merge: Option<SearchMerge>,
    after: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(
    dead_code,
    reason = "this wire type describes the shared search request in the transport schema"
)]
struct SearchFilters {
    subtype: Option<SearchSubtype>,
    platform: Option<String>,
    domain: Option<String>,
    has: Option<SearchFacet>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SearchSubtype {
    Table,
    View,
    Topic,
    Container,
    File,
    Other,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SearchFacet {
    DataContract,
    ViewDefinition,
    Lineage,
    ColumnLineage,
    Domain,
    Incident,
    Owner,
    Tag,
    GlossaryTerm,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SearchMerge {
    Grouped,
    Interleaved,
}
