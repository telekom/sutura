#![forbid(unsafe_code)]
//! The catalog search request accepted by both transports and exposed in their schemas.

/// Search loaded models across selected catalogs.
#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "http", derive(utoipa::ToSchema))]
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

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "http", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
struct SearchFilters {
    subtype: Option<SearchSubtype>,
    platform: Option<String>,
    domain: Option<String>,
    has: Option<SearchFacet>,
}

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "http", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
enum SearchSubtype {
    Table,
    View,
    Topic,
    Container,
    File,
    Other,
}

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "http", derive(utoipa::ToSchema))]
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

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "http", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
enum SearchMerge {
    Grouped,
    Interleaved,
}

impl SearchArgs {
    pub fn into_input(self) -> Result<sutura_app::catalog_search::SearchInput, sutura_domain::catalog::CatalogSearchError> {
        use sutura_app::catalog_search_merge::MergeOrder;
        use sutura_domain::catalog::{CatalogSearchFacet, CatalogSearchFilter, CatalogSearchSubtype};

        let filters = self.filters.map_or_else(CatalogSearchFilter::default, |filters| {
            let subtype = filters.subtype.map(|value| match value {
                SearchSubtype::Table => CatalogSearchSubtype::Table,
                SearchSubtype::View => CatalogSearchSubtype::View,
                SearchSubtype::Topic => CatalogSearchSubtype::Topic,
                SearchSubtype::Container => CatalogSearchSubtype::Container,
                SearchSubtype::File => CatalogSearchSubtype::File,
                SearchSubtype::Other => CatalogSearchSubtype::Other,
            });
            let has = filters.has.map(|value| match value {
                SearchFacet::DataContract => CatalogSearchFacet::DataContract,
                SearchFacet::ViewDefinition => CatalogSearchFacet::ViewDefinition,
                SearchFacet::Lineage => CatalogSearchFacet::Lineage,
                SearchFacet::ColumnLineage => CatalogSearchFacet::ColumnLineage,
                SearchFacet::Domain => CatalogSearchFacet::Domain,
                SearchFacet::Incident => CatalogSearchFacet::Incident,
                SearchFacet::Owner => CatalogSearchFacet::Owner,
                SearchFacet::Tag => CatalogSearchFacet::Tag,
                SearchFacet::GlossaryTerm => CatalogSearchFacet::GlossaryTerm,
            });
            CatalogSearchFilter::new(subtype, filters.platform, filters.domain, has)
        });
        let order = self.merge.map(|order| match order {
            SearchMerge::Grouped => MergeOrder::Grouped,
            SearchMerge::Interleaved => MergeOrder::Interleaved,
        });
        sutura_app::catalog_search::SearchInput::new(self.query, filters, self.limit, self.catalogs, order, self.after)
    }
}
