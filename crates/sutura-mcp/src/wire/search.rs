//! Search tool input.

/// Search loaded models across selected catalogs.
#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchArgs {
    query: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    filters: Option<SearchFilters>,
    limit: Option<u16>,
    catalogs: Option<Vec<String>>,
    merge: Option<SearchMerge>,
    after: Option<String>,
}

#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct SearchFilters {
    subtype: Option<SearchSubtype>,
    platform: Option<String>,
    domain: Option<String>,
    has: Option<SearchFacet>,
}

#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SearchSubtype {
    Table,
    View,
    Topic,
    Container,
    File,
    Other,
}

#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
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

#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SearchMerge {
    Grouped,
    Interleaved,
}
