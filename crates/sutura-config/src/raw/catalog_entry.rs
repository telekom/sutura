//! `catalogs[]`'s own entry shape, split out of `raw.rs` to keep that file under the thousand-line
//! cap ([`cargo xtask max-lines`](crate)) without condensing the per-key doc comments back down -
//! `github.com/telekom/sutura#2146` restored them here rather than cutting them a second time.

use super::{RawPlatformInstances, RawPlatforms, null_platform_instances_as_empty, null_platforms_as_empty};

pub(super) type RawPlatformScope = Option<std::collections::BTreeMap<String, Vec<String>>>;

fn null_platform_scope_as_empty<'de, D>(deserializer: D) -> Result<RawPlatformScope, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <Option<std::collections::BTreeMap<String, Vec<String>>> as serde::Deserialize>::deserialize(deserializer)
        .map(|written| Some(written.unwrap_or_default()))
}

type RawDatabaseSources = Option<std::collections::BTreeMap<String, String>>;

fn null_database_sources_as_empty<'de, D>(deserializer: D) -> Result<RawDatabaseSources, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <Option<std::collections::BTreeMap<String, String>> as serde::Deserialize>::deserialize(deserializer)
        .map(|written| Some(written.unwrap_or_default()))
}
use crate::catalog::RawColumnRule;
use crate::catalog::rdbms::RawRelationship;
use crate::catalog::rdbms::descriptions::RawDescriptionSource;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawCatalog {
    /// The declared name, which the contribution manifest keys on.
    pub(crate) name: String,
    /// Which adapter opens this catalog. Defaulted to `markdown` - the only kind every build can
    /// open - so a deployment that has not yet chosen reads the same model it always did, and the
    /// explicit word in `defaults.yaml` is what a reader is pointed at. `datahub` here does not
    /// fail the PARSE; it is refused by the composition root that would have to link the adapter,
    /// which is where `SourceKind::BigQuery` makes the same stand.
    #[serde(default = "super::catalog_kind_markdown")]
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) dir: Option<String>,
    #[serde(default)]
    pub(crate) data_dir: Option<String>,
    pub(crate) version: String,
    /// The endpoint (`scheme://host[:port]`, no trailing slash) of a kind that dials a service:
    /// `datahub`, `openmetadata`, `cube`, `openapi`, `entropy` and `foundry`. `parse_catalogs`
    /// requires it for each and refuses it on `markdown`, `okf`, `datacontract` and `rdbms`.
    #[serde(default)]
    pub(crate) endpoint: Option<String>,
    /// The token FILE - never the token itself - of `datahub`, `openmetadata`, `cube`, `openapi` and
    /// `foundry`: an absolute path, never blank. `entropy` signs in with `api_key_file` or `oidc`
    /// instead, and every kind that opens no service refuses this key. The naming convention
    /// `sources.<alias>.password_file` already holds.
    #[serde(default)]
    pub(crate) token_file: Option<String>,
    /// `catalog.kind: datahub` and `entropy`'s deployment-chosen structured property name, refused on
    /// every other kind - `docs/adr/0016`
    /// decision 7's *not ours to say*, so there is no default and no adapter-chosen constant.
    #[serde(default)]
    pub(crate) metric_property: Option<String>,
    /// `catalog.kind: datahub`'s qualified dataset property for the data-contract search filter.
    #[serde(default)]
    pub(crate) data_contract_property: Option<sutura_domain::catalog::StructuredPropertyName>,
    /// `catalog.kind: datahub`'s structured property on a metric entity whose value is that metric's
    /// answer label.
    #[serde(default)]
    pub(crate) answer_label_property: Option<sutura_domain::catalog::StructuredPropertyName>,
    /// `catalog.kind: datahub`'s example skips kept per skip reason. Absent means
    /// `sutura_domain::pinned::OffenderLimit::DEFAULT`; `0` or a value above
    /// `sutura_domain::pinned::MAX_OFFENDERS_PER_REASON` is refused at load.
    #[serde(default)]
    pub(crate) offenders_per_reason: Option<u64>,
    /// Keep `DataHub` datasets available for discovery without creating executable model bindings.
    #[serde(default)]
    pub(crate) metadata_only: bool,
    #[serde(default)]
    pub(crate) owners: Option<String>,
    /// `catalog.kind: datahub` only - serve each dataset's domain names. Absent means `true`. Named
    /// apart from `domains`, which is the allow-list filter.
    #[serde(default)]
    pub(crate) serve_domains: Option<bool>,
    /// `catalog.kind: datahub` only - serve each dataset's active incident counts. Absent means `true`.
    #[serde(default)]
    pub(crate) incidents: Option<bool>,
    /// `catalog.kind: datahub` only - serve `upstreamLineage`. Absent means `true`;
    /// `parse_catalogs` refuses the key on any other kind.
    #[serde(default)]
    pub(crate) lineage: Option<bool>,
    /// `catalog.kind: datahub` only - serve `siblings`. Absent means `true`;
    /// `parse_catalogs` refuses the key on any other kind.
    #[serde(default)]
    pub(crate) siblings: Option<bool>,
    /// `catalog.kind: datahub` only - serve each dataset's structured properties. Absent is `true`.
    #[serde(default)]
    pub(crate) structured_properties: Option<bool>,
    #[serde(default)]
    pub(crate) structured_property_allow: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) structured_property_deny: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) max_structured_property_bytes: Option<usize>,
    #[serde(default)]
    pub(crate) max_structured_property_model_bytes: Option<usize>,
    /// `catalog.kind: datahub` only: serve a view's SQL text. Absent is `true`.
    #[serde(default)]
    pub(crate) view_definitions: Option<bool>,
    /// `catalog.kind: datahub` only: the bytes a served view definition is cut to. Absent is
    /// `sutura_domain::catalog::DEFAULT_VIEW_DEFINITION_BYTES`.
    #[serde(default)]
    pub(crate) max_view_definition_bytes: Option<u64>,
    /// `catalog.kind: datahub` only: serve `datasetProperties.customProperties`. Absent is `true`.
    #[serde(default)]
    pub(crate) custom_properties: Option<bool>,
    /// `catalog.kind: datahub` only: resolve and serve a dataset's container chain. Absent is `true`.
    #[serde(default)]
    pub(crate) containers: Option<bool>,
    /// `catalog.kind: datahub` metadata-only search scope, independent of source bindings.
    #[serde(default, deserialize_with = "null_platform_scope_as_empty")]
    pub(crate) platform_scope: RawPlatformScope,
    /// `catalog.kind: datahub` only: each `DataHub` platform name mapped to the declared `sources:`
    /// alias that serves its datasets. Absent selects the single `bigquery` platform served by this
    /// catalog's own name; written empty, null or with a null value it is refused, and
    /// `parse_catalogs` refuses the key on any other kind.
    #[serde(default, deserialize_with = "null_platforms_as_empty")]
    pub(crate) platforms: RawPlatforms,
    /// `catalog.kind: datahub` only - `github.com/telekom/sutura#2141`/`#2146`. Each `DataHub`
    /// platform name mapped to its OWN instance-token-to-`sources:`-alias map, keyed by
    /// `(platform, instance)` so the same instance token resolves differently on two different
    /// platforms. The leading `<instance>` segment of `<instance>.<db>.<schema>.<table>` is looked
    /// up here before `platforms` is even consulted; same empty/null/blank refusals as `platforms`,
    /// one level deeper, and `parse_catalogs` refuses the key on any other kind.
    #[serde(default, deserialize_with = "null_platform_instances_as_empty")]
    pub(crate) platform_instances: RawPlatformInstances,
    /// Exact `BigQuery` database ids (`project.dataset`, or `instance.project.dataset`) mapped to
    /// declared source aliases. Presence opts into per-database routing; unmatched datasets remain discovery-only.
    #[serde(default, deserialize_with = "null_database_sources_as_empty")]
    pub(crate) database_sources: RawDatabaseSources,
    /// `catalog.kind: datahub` only - `github.com/telekom/sutura#2138`. Absent means `false`: skip
    /// and record a malformed aspect, an unresolvable relationship or a collision rather than
    /// refusing the whole load. `parse_catalogs` refuses the key on any other kind.
    #[serde(default)]
    pub(crate) strict: Option<bool>,
    /// `catalog.kind: datahub` only - the allow-list of urn `<env>` tokens (e.g. `PROD`) a dataset
    /// must carry to load. Absent or empty means every environment loads. A dataset this excludes
    /// is never offered as a model candidate at all - it is scoped out, not a dropped or skipped
    /// element, so `strict` does not change how it is handled. `parse_catalogs` refuses the key on
    /// any other kind. `domains`/`tags` filters are explicitly out of scope here.
    #[serde(default)]
    pub(crate) environments: Option<Vec<String>>,
    /// `catalog.kind: datahub` only - the deny-list counterpart to [`Self::environments`]: a
    /// dataset whose `<env>` token appears here never loads, applied after the allow-list.
    #[serde(default)]
    pub(crate) exclude_environments: Option<Vec<String>>,
    /// `catalog.kind: datahub` only - the allow-list of urn prefixes a dataset's urn must start
    /// with to load. Absent or empty means every urn loads.
    #[serde(default)]
    pub(crate) urn_prefixes: Option<Vec<String>>,
    /// `catalog.kind: datahub` only - the deny-list counterpart to [`Self::urn_prefixes`]: a
    /// dataset whose urn starts with one of these never loads, applied after the allow-list.
    #[serde(default)]
    pub(crate) exclude_urn_prefixes: Option<Vec<String>>,
    /// `catalog.kind: datahub` only - `github.com/telekom/sutura#2144`. The allow-list of domain
    /// urns (`urn:li:domain:...`), shaped the same way the server-side query `#2148` builds it for.
    /// Each entry is parsed into a [`DomainUrn`](crate::catalog::DomainUrn); a value that is no
    /// domain urn refuses the catalog at load.
    #[serde(default)]
    pub(crate) domains: Option<Vec<String>>,
    /// The deny-list counterpart to [`Self::domains`].
    #[serde(default)]
    pub(crate) exclude_domains: Option<Vec<String>>,
    /// `catalog.kind: datahub` only - the allow-list of `urn:li:tag:...` urns, parsed like
    /// [`Self::domains`].
    #[serde(default)]
    pub(crate) tags: Option<Vec<String>>,
    /// The deny-list counterpart to [`Self::tags`].
    #[serde(default)]
    pub(crate) exclude_tags: Option<Vec<String>>,
    /// The read deadline, in seconds, of a kind that dials a service (the kinds `endpoint` lists;
    /// refused on any other), shared across the
    /// requests one `read()` makes. Absent means the reader's own recommended default - the
    /// matching adapter crate's `DEFAULT_TIMEOUT_SECONDS` - which `sutura-config` cannot name (it
    /// does not depend on that crate), so the default lives where the composition root reads it,
    /// and this field's absence is what selects it.
    #[serde(default)]
    pub(crate) deadline_seconds: Option<u64>,
    /// The response-size cap, in bytes, of a kind that dials a service (as `deadline_seconds`), read
    /// before decode.
    /// Absent means the reader's own recommended default - the matching adapter crate's
    /// `DEFAULT_MAX_RESPONSE_BYTES` - for the same reason `deadline_seconds` above does not name it
    /// here.
    #[serde(default)]
    pub(crate) max_response_bytes: Option<u64>,
    /// Every kind, not `datahub` alone - `github.com/telekom/sutura#975`. Absent means
    /// `CatalogSettings::DEFAULT_REFRESH_SECONDS`, filled here because a deployment's `catalogs:`
    /// list replaces the one in `defaults.yaml` rather than merging into it; a declared `0` is
    /// refused by `CatalogSettings::with_refresh_seconds` rather than read as either "never" or
    /// "every tick".
    #[serde(default = "super::catalog_refresh_seconds")]
    pub(crate) refresh_seconds: u64,
    /// Every kind, not `rdbms` alone - `github.com/telekom/sutura#2071`. Absent means
    /// `sutura_domain::catalog::DefinitionsByteBound::default()` (1 MiB); a declared `0` or a value
    /// above `sutura_domain::catalog::DEFINITIONS_BYTES_CEILING` (16 MiB) is refused by
    /// `CatalogSettings::with_max_definitions_bytes`.
    #[serde(default)]
    pub(crate) max_definitions_bytes: Option<u64>,
    /// Every kind, not one mixed pair alone - `github.com/telekom/sutura#2127`. Absent means
    /// `CatalogKind::default_precedence` for `kind`. Which contributor wins a same-entity collision
    /// when `catalogs:` mixes more than one kind; two colliding contributors at one weight
    /// (declared or defaulted) is refused at composition.
    #[serde(default)]
    pub(crate) precedence: Option<u32>,
    /// `catalog.kind: rdbms` only, and every rdbms key below it: `parse_catalogs` refuses each on
    /// any other kind. The environment key that selects this deployment's rows in the dictionary.
    #[serde(default)]
    pub(crate) environment: Option<String>,
    /// The closed-form predicate a dictionary row must satisfy to be live. Never raw SQL.
    #[serde(default)]
    pub(crate) live_row_predicate: Option<super::RawLiveRowPredicate>,
    /// The declared `sources:` alias the dictionary's described objects are served from.
    #[serde(default)]
    pub(crate) source_alias: Option<String>,
    /// The schema holding the documentation rows - a typed identifier, never a SQL fragment; absent
    /// selects the reader's documented default.
    #[serde(default)]
    pub(crate) dictionary_schema: Option<String>,
    /// The row cap on one dictionary read. Absent selects the reader's default.
    #[serde(default)]
    pub(crate) max_dictionary_rows: Option<u64>,
    /// The byte cap on one dictionary read. Absent selects the reader's default.
    #[serde(default)]
    pub(crate) max_dictionary_bytes: Option<u64>,
    /// Which dictionary the reader reads: `documentation_schema` (default) or `native_dictionary`
    /// (the database's own views); absent selects the default, same shape as the Postgres reader.
    #[serde(default)]
    pub(crate) dictionary_source: Option<String>,
    /// Absent leaves inferred models invisible to verified callers.
    #[serde(default)]
    pub(crate) audience: Option<crate::audience::RawAudience>,
    #[serde(default)]
    pub(crate) include: Option<Vec<RawDictionaryInclude>>,
    #[serde(default)]
    pub(crate) exclude_tables: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) exclude_columns: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) exclude_types: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) column_rules: Option<Vec<RawColumnRule>>,
    /// Native selection only: what to do with a column whose native type has no exact supported
    /// mapping. Absent stays `refuse` - `omit` drops the column (logged) instead of refusing the
    /// whole catalog.
    #[serde(default)]
    pub(crate) on_unsupported_column: Option<String>,
    /// Native selection only: table left columnless after exclusion/`on_unsupported_column`. Absent
    /// stays `refuse` - `omit` drops the table (logged).
    #[serde(default)]
    pub(crate) on_empty_table: Option<String>,
    /// The catalog's OWN read-only connection - never borrowed from a `sources:` entry, because a
    /// catalog read has no caller to run as.
    #[serde(default)]
    pub(crate) connection: Option<super::RawCatalogConnection>,
    #[serde(default)]
    pub(crate) relationships: Vec<RawRelationship>,
    #[serde(default)]
    pub(crate) relationships_view: Option<String>,
    #[serde(default)]
    pub(crate) descriptions_from: Vec<RawDescriptionSource>,
    /// Per-catalog default for every relationship's `on_missing_endpoint` - a declaration writing
    /// its own key still overrides this; a `relationships_view` row has no per-row key, so this is
    /// the only way to opt a documentation view into `omit`. Absent stays `refuse` (prior
    /// behaviour).
    #[serde(default)]
    pub(crate) on_missing_endpoint: Option<String>,
    /// Native selection only: what an unusable native table or column comment does. Absent stays
    /// `refuse` - `omit` drops the comment (logged), serving the column/table without prose.
    #[serde(default)]
    pub(crate) on_invalid_comment: Option<String>,
    /// Opt-in: replace a C1 control character (U+0080-U+009F) in a native comment with U+FFFD
    /// before the comment is validated, instead of the comment being refused or omitted outright.
    /// Absent leaves native comment text untouched.
    #[serde(default)]
    pub(crate) sanitize_control_characters: bool,
    /// `catalog.kind: foundry` only: the ontology and the client-credentials grant.
    #[serde(default)]
    pub(crate) foundry: Option<crate::catalog::foundry::RawFoundry>,
    /// `catalog.kind: entropy` only, like the two keys below it: the API key FILE, never the key.
    /// `parse_catalogs` refuses each on any other kind.
    #[serde(default)]
    pub(crate) api_key_file: Option<String>,
    /// The client credentials grant, in place of an API key.
    #[serde(default)]
    pub(crate) oidc: Option<RawEntropyOidc>,
    /// Which servers the catalog's contracts and ports may name, and the declared source serving each.
    #[serde(default)]
    pub(crate) bindings: Option<Vec<RawEntropyBinding>>,
    /// Also read the marketplace's Ossie semantic models as certified metrics. Absent is `false`.
    #[serde(default)]
    pub(crate) semantic_models: Option<bool>,
    /// Also read the marketplace's semantic concepts as descriptive metadata. Absent is `false`.
    #[serde(default)]
    pub(crate) semantic_concepts: Option<bool>,
    /// With `semantic_concepts: true`: the marketplace's own link prefix,
    /// `https://<host>/<organization>/semantics/`. A concept link resolves only beneath it.
    #[serde(default)]
    pub(crate) concept_link_base: Option<String>,
}

/// An entropy catalog's `oidc:` block, as read.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawEntropyOidc {
    pub(crate) token_endpoint: String,
    pub(crate) client_id: String,
    /// A path read at boot, never the secret itself.
    pub(crate) client_secret_file: String,
    #[serde(default)]
    pub(crate) scope: Option<String>,
}

/// One `bindings:` entry, as read: the `match:` fields that pick a server out, each value as text,
/// and the declared source serving it.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawEntropyBinding {
    #[serde(rename = "match")]
    pub(crate) server: std::collections::BTreeMap<String, String>,
    pub(crate) source: String,
}

/// Native dictionary include pair. Patterns are data, never SQL fragments.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawDictionaryInclude {
    pub(crate) schema: String,
    pub(crate) table: String,
}
