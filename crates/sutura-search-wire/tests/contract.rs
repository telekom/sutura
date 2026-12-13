#![forbid(unsafe_code)]

#[cfg(all(feature = "http", feature = "mcp"))]
#[cfg(test)]
mod tests {
    use serde_json::Value;
    use sutura_app::catalog_search_merge::MergeOrder;
    use sutura_search_wire::SearchArgs;
    use utoipa::{PartialSchema as _, ToSchema as _};

    #[test]
    fn search_transports_share_fields_defaults_and_unknown_field_refusals() {
        for input in ["{}", r#"{"filters":null}"#] {
            let args: SearchArgs = serde_json::from_str(input).expect("an empty search is valid");
            let input = args.into_input().expect("defaults are valid");
            let filters = input.request().filters();
            assert_eq!(input.request().limit(), 50);
            assert!(matches!(input.order(), MergeOrder::Grouped));
            assert_eq!(filters.subtype(), None);
            assert_eq!(filters.platform(), None);
            assert_eq!(filters.domain(), None);
            assert_eq!(filters.has(), None);
        }
        for input in [r#"{"unknown":true}"#, r#"{"filters":{"unknown":true}}"#] {
            let error = serde_json::from_str::<SearchArgs>(input).expect_err("unknown fields are refused");
            assert!(error.to_string().contains("unknown field"));
        }

        let http = serde_json::to_value(SearchArgs::schema()).expect("HTTP schema");
        let mcp = serde_json::to_value(schemars::schema_for!(SearchArgs)).expect("MCP schema");
        assert_same_fields(&http, &mcp);

        let mut components = Vec::new();
        SearchArgs::schemas(&mut components);
        let components: std::collections::BTreeMap<_, _> = components.into_iter().collect();
        let http_filters = serde_json::to_value(&components["SearchFilters"]).expect("HTTP filter schema");
        assert_same_fields(&http_filters, &mcp["$defs"]["SearchFilters"]);

        for name in ["SearchFacet", "SearchMerge", "SearchSubtype"] {
            let http_enum = serde_json::to_value(&components[name]).expect("HTTP enum schema");
            assert!(http_enum["enum"].is_array(), "{name}");
            assert_eq!(http_enum["enum"], mcp["$defs"][name]["enum"], "{name}");
        }
    }

    fn assert_same_fields(http: &Value, mcp: &Value) {
        let http_fields = http["properties"].as_object().expect("HTTP fields");
        let mcp_fields = mcp["properties"].as_object().expect("MCP fields");
        assert!(http_fields.keys().eq(mcp_fields.keys()));
        for schema in [http, mcp] {
            assert!(schema["required"].as_array().is_none_or(Vec::is_empty));
            assert_eq!(schema["additionalProperties"], false);
        }
    }
}
