---
title: DataHub
description: Read models, joins and certified metrics from a DataHub deployment.
---

# DataHub

<span class="sutura-badge sutura-badge--recommended">Recommended</span>

The DataHub catalog reads the semantic model from a DataHub deployment over its OpenAPI v3 entity
API. The crate is `sutura-catalog-datahub`, and the catalog kind is `datahub`. It reads datasets
as models, semantic models for their joins, and metrics. A metric becomes a certified metric when
the deployment writes the sutura metric document into a structured property.

## When to use it

- Use it for multi-player governance. Many owners keep their definitions in one shared DataHub, and
  one reviewed catalog is the source of truth. The [multi player](../../examples/multi-player.md) example uses this catalog.
- Your organisation already keeps its datasets and their descriptions in DataHub.

## Settings

This catalog reads the [settings that every catalog has](../../integrations.md#catalog-settings)
and these keys. It requires `dir` and `data_dir`, but does not read them.

| Key                         | Type    | Default   | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| --------------------------- | ------- | --------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `endpoint`                  | string  | required  | `scheme://host[:port]`. `https` for any host, `http` only for a loopback IP address. No path and no `user@`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `token_file`                | path    | required  | An absolute path to a file that holds a DataHub personal access token. A relative path or a blank value is refused. sutura reads it once at startup.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `metric_property`           | string  | required  | The qualified name of the structured property that holds the metric document.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `data_contract_property`    | string  | unset     | Qualified name of the unversioned string dataset property selected by `has: data_contract` in catalog search. Leave unset when the deployment has no such property.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `answer_label_property`     | string  | unset     | A structured property on a metric entity, read when its urn equals this name. The name and the urn may each carry the `urn:li:structuredProperty:` prefix. If two properties match, the first one DataHub serves wins. Its first value is the metric's answer label. Leave unset to read no label.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `offenders_per_reason`      | integer | `5`       | The example skips a load report keeps for each skip reason, for the log and for `catalog-status`. A value from `1` to `100` is accepted. `0` or a value above `100` is refused at startup. The skip counts stay exact whatever the value.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `owners`                    | string  | `full`    | `full` keeps user and group owners, `groups` keeps groups and counts withheld users, and `off` omits ownership from the DataHub request. Display names are included when available; the owner URN key and ownership type remain present.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `lineage`                   | bool    | `true`    | On a `metadata_only` catalog, serve each dataset's `upstreamLineage` as `lineage`: the upstream models with their lineage kind (`copy`, `view` or `transformed`), and column-level edges with `confidence` when DataHub gives one. An upstream outside the loaded scope is named, not dropped. Lineage is descriptive and licenses no join. `false` stops the aspect being requested.                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `siblings`                  | bool    | `true`    | On a `metadata_only` catalog, serve each dataset's `siblings` as `siblings`: whether it is the primary, and the sibling models with their platform. `false` stops the aspect being requested.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `metadata_only`             | bool    | `false`   | Keep discovered models available for description without a source binding. With `database_sources`, only the listed BigQuery databases become queryable; every other discovered model remains metadata-only.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `database_sources`          | map     | none      | Exact BigQuery database ids mapped to declared BigQuery source aliases. Keys are `project.dataset`, or `instance.project.dataset` for an instance-qualified dataset path. This opts into per-database routing and requires `metadata_only: true`; no platform-wide fallback is used for an unmapped database.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `platforms`                 | map     | none      | Each DataHub platform, mapped to the `sources:` alias that serves its datasets. An alias that `sources:` does not declare, an empty map, a platform with no source, and a platform name that is empty or holds whitespace all stop startup.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `platform_instances`        | map     | none      | Each DataHub platform name, mapped to its own instance-token-to-`sources:`-alias map. Keyed by `(platform, instance)` so the same instance token resolves on its own platform only. An alias that `sources:` does not declare, an empty map at either level, an instance with no source, and a blank platform or instance token all stop startup. Its outer keys widen the server-side query and the bindable platform set the same way `platforms` does: a catalog writing `platform_instances:` alone, with no `platforms:` key at all, does not fall back to the single-platform default described below. A 3-part (non-instance-qualified) table path on one of those platforms still has no binding and is skipped as `unmapped_platform`; a deployment names `platforms:` for that platform too when it has non-instance-qualified tables to bind. |
| `deadline_seconds`          | integer | `30`      | One time limit for all requests of one catalog read. `0` is refused.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `max_response_bytes`        | integer | `8388608` | The size limit for one response page. A page over the limit halves the requested page size and retries, down to one entity; the halved size then sticks for the rest of that entity kind's scroll rather than restarting at the configured size. Each retry spends the read's shared `deadline_seconds` like any other request. A page that is still over the limit at one entity refuses, naming `max_response_bytes` and the page size. `0` is refused.                                                                                                                                                                                                                                                                                                                                                                                                |
| `strict`                    | bool    | `false`   | `true` refuses the whole load on the first unusable column, description, relationship, metric or dimension. `false` (the default) drops that one element and keeps the rest, counted and logged.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `environments`              | list    | none      | An allow list of DataHub `<env>` tokens (e.g. `PROD`). A dataset whose urn carries a different token is scoped out - never offered as a model candidate, never counted as a skip. Empty (the default) keeps every environment.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `exclude_environments`      | list    | none      | A deny list of `<env>` tokens, applied after `environments`. A dataset whose token matches is scoped out the same way.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `urn_prefixes`              | list    | none      | An allow list of urn string prefixes. A dataset whose urn matches none of them is scoped out the same way as an excluded environment.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `exclude_urn_prefixes`      | list    | none      | A deny list of urn string prefixes, applied after `urn_prefixes`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `domains`                   | list    | none      | An allow list of DataHub domain urns (e.g. `urn:li:domain:finance`). A dataset not in one of them is scoped out the same way as an excluded environment.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `exclude_domains`           | list    | none      | A deny list of domain urns, applied after `domains`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `tags`                      | list    | none      | An allow list of DataHub tag urns (e.g. `urn:li:tag:pii`). A dataset not carrying one of them is scoped out the same way as an excluded environment.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `exclude_tags`              | list    | none      | A deny list of tag urns, applied after `tags`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `serve_domains`             | bool    | `true`    | Request each dataset's `domains` aspect and serve the domain names (the domain urn where the name lookup fails). Separate from `domains`, the allow list.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `incidents`                 | bool    | `true`    | Request each dataset's `incidentsSummary` aspect and serve the count of active incidents per type. No incident text is read or served.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `view_definitions`          | bool    | `true`    | `false` withholds a view's SQL text and keeps its subtype, language and materialization. The `view_definition` custom property is withheld too; a recipe that names the text differently is not recognised, so switch `custom_properties` off there.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `max_view_definition_bytes` | integer | `16384`   | The bytes a served view definition is cut to. A cut definition ends in a `[truncated: N bytes omitted]` marker and carries `omitted_bytes`. `0` and values above `1048576` are refused. A discovery lookup that would pass the catalog listing size limit is omitted whole and says so.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `custom_properties`         | bool    | `true`    | Serve `datasetProperties.customProperties` as a string map: at most 64 entries, keys up to 256 bytes, values cut to 1024 bytes with a marker. Entries past the count or key limit are counted in `custom_properties_omitted`; an entry whose key or value is not text is left out, uncounted.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `containers`                | bool    | `true`    | Resolve and serve the container chain (project, database, schema), outermost first, through `batchGet` of `containerProperties`. A container that cannot be resolved is named by its urn.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |

These keys are read only when `kind: datahub`; written on any other catalog kind, startup refuses, naming
the catalog and the key: `environments`, `exclude_environments`, `urn_prefixes`, `exclude_urn_prefixes`,
`domains`, `exclude_domains`, `tags`, `exclude_tags`, `serve_domains`, `incidents`, `lineage`, `siblings`,
`view_definitions`, `max_view_definition_bytes`, `custom_properties`, `containers`, `structured_properties`,
`structured_property_allow`, `structured_property_deny`, `max_structured_property_bytes` and
`max_structured_property_model_bytes`.

A metadata-only model's columns carry `nullable` and `primary_key` (from `isPartOfKey` and
`schemaMetadata.primaryKeys`). `foreign_keys` lists the schema's foreign keys whose referenced dataset
is also a loaded model; it is discovery evidence, and no join type or relationship is inferred from it.

**`platforms`, `environments`/`exclude_environments` and `domains`/`exclude_domains`/`tags`/`exclude_tags`
are pushed into the `dataset` entity list's server-side search query** - a dataset they exclude is
never fetched at all, not merely dropped after the fact. There
is no `include_platforms`/`exclude_platforms` key: `platforms` is already the full allow list (a
platform it does not name is excluded the same server-side way), and there is no platform deny
list to write. `urn_prefixes`/`exclude_urn_prefixes` stay **client-side-only**, a stated limit: the
only server-side approximation measured for a urn prefix matched as an unbounded substring, not a
confirmed prefix match, so pushing it risked silently including or excluding a dataset a deployment
did not intend.

`environments`/`exclude_environments` also keeps the client-side check it had before the
server-side push, as a backstop: a dataset that server-side filtering fails to exclude is still
caught here. `platforms` and `domains`/`exclude_domains`/`tags`/`exclude_tags` have no such
backstop - they are enforced server-side only, so a dataset the query does not exclude is modelled.
The server-side exclusion is measured against a real DataHub 1.9.1 GMS, for `environments`,
`domains` and `tags`, by three cells (`just datahub-acceptance`); `platforms` has its own such cell.
Without a passing cell, the matching key would stay
client-side-only instead, the same stated limit `urn_prefixes` carries below.

A dataset a client-side scope filter excludes - `urn_prefixes`/`exclude_urn_prefixes` always,
`environments`/`exclude_environments` only on the backstop path above - is not modelled and is
counted under the `out_of_scope` reason, the same in strict and non-strict mode, so an operator can
see how much the filters removed. A dataset a server-side filter excludes was never fetched, so it
is never counted at all - not even as `out_of_scope`. Either way, a
relationship or metric that names a model whose only dataset was scoped out IS covered by the
graceful drop-and-cascade in [Unusable elements](#unusable-elements) below in non-strict mode: it
is dropped and recorded, counted separately from an ordinary dropped-model cascade (a name
collision, for instance) so the two are told apart in the report. `strict: true` keeps refusing
that reference, the same as any other defect it hard-fails on.

**Second stated limit:** an unknown field name in a hand-typed query answers `200` with
`totalCount: 0`, not an error - a deployment adding a filter axis here should expect a silent
empty result on a typo, not a loud refusal.

`sutura serve` reads all catalog entries again at the shortest `refresh_seconds` among them. The default is 900, and `0` is refused. See [Serving](../../serving.md).

## Unusable elements

By default (`strict: false`) a column, description, relationship, metric or dimension this
catalog cannot carry is dropped, not a reason to refuse the whole load - a model name collision
drops every colliding dataset, and a relationship or metric naming a model that was itself
dropped cascades rather than failing. `strict: true` reproduces the previous behaviour exactly:
the first such element refuses the load, by name.

A metric named `period` is dropped as `invalid_metric`, or refuses the load under `strict: true`:
every answer carries a time-bucket column under that label. It loads when the setting
`answer_label_property` names a structured property of the metric entity and the metric's first value
of that property is another label. The label names the answer column. A caller still asks for the
metric by its name. A label that folds onto another metric's label drops both metrics, and `strict: true`
refuses the load, so whoever can write the property on one metric can remove another author's metric. A metric with no metric document
is not read for a label. Without the setting no label is read. A dimension in the metric document
takes an optional `answer_label`, and a dimension named `period` loads when it declares another
label. A label that is not an identifier, or folds to `period`, drops the metric as `invalid_metric`,
or refuses the load under `strict: true`. A first value that is not text drops the metric as
`malformed_entity`, or refuses the load under `strict: true`. A label that collides is refused by the
load rules, and the refusal also drops another author's metric: two metrics that give one dimension
name different labels are both dropped, and under `strict: true` that refuses the load. A
disagreement between metrics of two combined catalogs refuses startup
(`CompositionError::Definitions`), and on a refresh the bundle already served is kept.

**Records the consistency check refuses.** The load checks every metric and relationship against the
models at the end, so some refusals name a record only there. By default the record is left out and
counted, and the rest loads, however many records that is. `strict: true` refuses the load on the
first of them, naming it.

A metric is counted as `inconsistent_metric`, and a relationship as `invalid_relationship`. The
element names what the refusal names: a column, a dimension, a model, or a label, or `metric` or
`relationship` where it names only the record, and `metric` also where two metrics disagree on a
dimension's label. At startup each retained skip is logged with its
element, up to `offenders_per_reason` per reason (five by default), and the rest are counted. A refresh logs only what changed from the
previous load. The report does not record which cause refused a record.

These leave a metric out:

- a measure, required-filter or time column its model does not declare, and a metric with no grain;
- a metric whose own model no dataset offers, and a ratio term on a model that no dataset offers or
  that was dropped (the element is that model);
- a dimension column its model does not declare, a dimension reached through a relationship the
  catalog does not have (never declared, dropped as unusable, dropped with its model, or left out
  by the next list), a dimension reached through a relationship that does not start at the
  metric's model, a join along a one-to-many relationship, and a chain of relationships that does
  not join up;
- an empty value allowlist, and more than 64 values on one dimension;
- a cross-model ratio that declares an anchor or has an average, minimum, maximum or distinct-count
  term;
- a dimension whose answer label (its name when it declares none) folds to `period`, spells its own
  metric's name, or spells a table the metric's declaration names (its model, a ratio term's model,
  or a model a dimension's relationship reaches); a metric named like such a table; two metrics that
  give one dimension name different labels (both are dropped, and the element is `metric`); metric
  names that differ only in ASCII case; and two metrics with one name.

These leave a relationship out, and the later rounds leave out every metric whose dimension reaches it, one metric per round:

- a model at either end that no dataset offers (the element is that model), or a model whose
  table is a files-source object key;
- a join column its model does not declare (the element is that column);
- two relationships with one name, of which neither is kept.

A load past as many rounds as its snapshot holds metrics and relationships is
`DataHubError::Reassembly`, a guard against a loop that does not end. No cell covers it. Each record
left out costs one more assembly of the whole catalog, so `n` such records cost at most `n + 1`
assemblies.

The one consistency refusal left is the definitions byte cap (`max_definitions_bytes`): it bounds
the whole set, so no one record is the one to leave out. A catalog over it is refused in both
modes. On a `platform_scope` catalog in the default mode a metric whose own model the catalog does
not declare is counted as `metric_out_of_scope_model` instead.

The reader refuses the read in both modes for a failed request (transport, authentication or error
status), for the shared `deadline_seconds`, for one entity whose page is over `max_response_bytes`
at a page size of one, for a paging refusal (among them more than 100,000 entities of one type),
for a page that is not JSON, and for a page whose envelope is not the shape the reader expects (no
`entities` array, or a `scrollId` that is neither text nor null).

**Line endings in a description.** A model, column or metric description keeps its text when it
uses `\r\n` or a lone `\r`: each becomes one `\n`. The stored text differs from the source in those
bytes, and in the leading and trailing whitespace the description rules always trim. Any other
control character inside the text (a stray `U+0085`, for one; a leading or trailing `U+0085`,
`U+000B` or `U+000C` is trimmed first) still drops that one description, counted as
`invalid_description`, `invalid_column_description` or `invalid_metric_description`. Under
`strict: true` that refuses the load for a model, bound column or metric description. A column
description on a `metadata_only` model is dropped and counted in both modes. A **dimension**
description inside a metric document is not folded: a `\r` there fails the whole document, and the
metric is dropped as `invalid_metric`, or refuses the load under `strict: true`.

**Which bound column names are admitted.** A column name may hold a space, be digits-only, start with a
digit, or hold a Unicode letter - `Zip Code`, `16630` and `1st_visit` all load. A column name is
still dropped (counted as an unusable column, or refused under `strict: true`) when it holds a
quote character (`"`, `'`, `` ` ``), a backslash, a `.`, a control character, or one of a named
table of separator, format and invisible code points (a line or paragraph separator, a byte-order
mark, a zero-width space, a bidi control, a tag character) - that table, not the full Unicode `Cf`
category, is what is refused, because none of these can be placed safely inside a quoted
identifier, or, for `.`, would be read back as a qualified-path separator. A column name starting
or ending in whitespace is dropped
too, rather than trimmed, because trimming would rename the column. **The only way out is renaming
the column at the source** - there is no alias, mapping, or configuration key that admits one of
these names as-is.

DataHub checks the length of bound physical identifiers against the configured source, not the
dataset's platform label. PostgreSQL uses 63 bytes. Oracle bindings use the 128-byte limit for
table and column names, assuming the operator has set `COMPATIBLE` to 12.2 or higher. The catalog
does not probe that setting. BigQuery uses 1,024 characters for dataset and table names and 300
for column names. Other bindings keep the conservative default. These checks do not change the
separate limits for project or sutura model names.

**A dataset with no schema.** A `dataset` entity with no `schemaMetadata` aspect has no columns. It is
skipped and counted as `no_schema`, and `strict: true` refuses the load. A `schemaMetadata` aspect that
is present but has no `fields` array is counted as `malformed_entity`. An aspect with an empty
`fields` array is counted as `no_fields`. A `no_schema` skip names the element
`schemaMetadata.value.fields`, a path inside the absent aspect.

Every drop is counted by its reason and kept as a detailed example (urn, platform, element path),
up to `offenders_per_reason` examples for each reason: five unless the key is set. A fresh load logs
one summary line naming the total, the per-reason counts and the retained offender lines, with a
trailing `+N more <reason>` marker for each reason that has more skips than examples; a refresh
logs only what changed since the previous load. Read the counts and examples back through
`SemanticCatalog::load`'s `DataHubCatalog::last_report`, or `sutura catalog-status`. The bounded
example list means at most `offenders_per_reason` offenders per reason are named exactly; which
elements fall outside that bound is not reconstructable, only that there were more.

One report keeps examples for 23 skip reasons, so it holds at most `offenders_per_reason` times 23
examples: 115 by default and 2,300 at the maximum of `100`. The value bounds the number of examples,
not their size: a dataset urn has no length cap here, it is copied into each of its skips, and the
startup summary line lists every retained example. `catalog-status` merges the status of every
catalog and keeps, for each reason, up to the larger of 20 and the highest `offenders_per_reason`
of the merged catalogs. A scoped-out dataset (`out_of_scope`) is counted and never kept as an
example, so no `+N more` marker names it.

**What a skip costs.** `SkipReason::effect` states the `effect` of every reason but
`malformed_entity`; the code that raises that one states it with `Skip::stating`. A new
`malformed_entity` site must call `stating`: nothing in the compiler or a gate forces it, and a site
that forgets reports `effect: null` and is left out of `effects`. A dataset left out is a different loss from a description dropped from a dataset that still loads, so
the status returns a skip count for each effect as `effects`, beside `counts`. The `catalog-status`
JSON, `GET /v1/catalog/status`, its `/detail` route and `describe_catalog_status` carry it, and each
offender in the JSON of `catalog-status` and `/detail` names its own `effect`. An effect with no
skips is an absent key. `effects` counts the skips `total` counts, so `out_of_scope`, which `counts`
lists, is not in it. A catalog kind that states no effect, such as `entropy`, adds none: its
`effects` is `{}` and an offender of it has `"effect": null`.

| `effect`                 | What the load does                                                            |
| ------------------------ | ----------------------------------------------------------------------------- |
| `dataset_left_out`       | The dataset gives no model.                                                   |
| `dataset_degraded`       | A column, a description, a key, an owner or a link of the dataset is dropped. |
| `other_element_left_out` | A relationship or a metric is not served.                                     |
| `other_element_degraded` | A dimension or the description of a metric is dropped.                        |

A `*_degraded` skip is raised before the code decides whether its dataset or metric is kept. If it
is left out later, that is one more skip under its own reason, and the `*_degraded` skips stay
`*_degraded`: one left-out dataset can count once as `dataset_left_out` and once for each
`dataset_degraded` skip raised before it. The text of `catalog-status` lists the effects as
`effect <name>: <n>` lines after the reason lines, with the same indent.

| Reason                                                                                                                                     | `effect`                 |
| ------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------ |
| `no_schema`, `no_fields`, `unmapped_platform`, `unmapped_platform_instance`, `invalid_table_path`, `invalid_model_name`, `duplicate_model` | `dataset_left_out`       |
| `invalid_column`, `invalid_column_description`, `invalid_description`, `invalid_primary_key`, `owner_withheld`                             | `dataset_degraded`       |
| `invalid_relationship`, `dangling_relationship_endpoint`, `relationship_dropped_model`, `relationship_out_of_scope_model`                  | `other_element_left_out` |
| `invalid_metric`, `inconsistent_metric`, `metric_dropped_model`, `metric_out_of_scope_model`                                               | `other_element_left_out` |
| `invalid_dimension`, `invalid_metric_description`                                                                                          | `other_element_degraded` |
| `malformed_entity`: the urn or the `fields` list of a dataset                                                                              | `dataset_left_out`       |
| `malformed_entity`: one field of a dataset with no path, a lineage or sibling link                                                         | `dataset_degraded`       |
| `malformed_entity`: a relationship or a metric, or a `semanticModel` entity with no `semanticModelInfo.value`                              | `other_element_left_out` |

A `semanticModel` entity can hold no relationship or many, and its one skip stands for all of them.

**`strict: false` and every candidate dropped loads an empty catalog, not a refusal**: `sutura serve` still starts, with this catalog contributing
zero models, rather than refusing composition over a declaration this empty load could not keep.
The same holds one level down: a load that keeps models but finds no relationship between any of
them - a deployment with datasets but no cross-model link - also starts rather than refusing. `Relationships` (and `Descriptions`, if a load legitimately
carries none) are taken from what that load actually produced and declared may-provide when
absent, so a deployment that keeps `Structure` and `Descriptions` but carries no `Relationships`
stays unconditional on the two it still has - it is not the all-or-nothing zero-model declaration
reused for a partial load. **The limit**: this is tolerance, not a regression check - a load that
stops producing `Relationships` or `Descriptions` for a reason worth a defect is demoted the same
as a deployment that genuinely has none, and nothing here catches that. `Structure` stays the one
kind decided independently of what the load produced (from whether any model loaded at all), so a
regression that stops producing `Structure` is still refused - today no real `DataHubCatalog::load`
can produce that regression (a model loading and `Structure` not being produced for it cannot
happen through this reader), so the check stands ready for a future desync rather than against one
seen in practice. `sutura catalog-status` and the status route
always report the top-level model count and the
counts by drop reason. **Two limits on that top-level count**: several `datahub` catalogs mixed
with other kinds each get their own per-catalog entry, naming
every catalog in the mix by name with that catalog's own model count - a catalog that had elements
to drop but kept none of them is marked degraded there; but several catalogs of the *same* kind
(no mix) have no per-catalog split at all - their model counts are merged into one top-level
number, so one degraded catalog's zero is invisible behind another's nonzero. A single-catalog
deployment has no per-catalog entry either - only the top-level counts, which already are that one
catalog's. **Startup's degraded warning (naming the catalog, its skip counts by reason and its
model count, pointing at `sutura catalog-status` for detail) today fires only for a mixed
deployment's per-catalog entries** - a single-kind deployment that keeps zero models across the
board logs no such warning, only the ordinary drop-reason summary above. `strict: true` never
reaches any of this: it already refused on the first dropped element, by name, before an empty
load is possible.

For TLS, the reader uses `security.outbound`: `transport_anchors` (a PEM file, or `system`) and an
optional `client_certificate` and `client_key`. The BigQuery source does not use them: a PEM file or a
client certificate beside a `bigquery` source stops startup.

## Example

This is `conf/base.yaml` of the [multi player](../../examples/multi-player.md) example. The
catalog `name` is also the name of the BigQuery source that the models bind to.

```yaml
--8<-- "examples/multi-player/conf/base.yaml"
```

## Discovery without a data source

Set `metadata_only: true` on a `kind: datahub` catalog and omit both `platforms` and
`platform_instances`. A deployment serving only these catalogs needs no `sources:` entries,
database drivers, or database credentials. The catalog still needs its DataHub REST endpoint
and token file.

In multi-user mode, configure a catalog audience to make its models visible to callers:

```yaml
catalogs:
  - name: discovery
    kind: datahub
    audience: open
    metadata_only: true
    # endpoint and token_file omitted
```

Use `audience: { restricted: [team-a] }` to limit visibility to callers granted `team-a`.
Without `audience`, caller-scoped views hide the catalog's models; existing DataHub metrics keep
their historical `open` audience. An explicitly configured audience also applies to the catalog's
metrics. This is catalog-wide view filtering: it does not grant DataHub per-dataset access or
authorize queries at the warehouse.

`describe_catalog` exposes the visible models, their descriptions, columns, and tags. Metric
queries that reach a discovery-only model refuse with `metadata_only_model`. In a deployment
with no data sources, enabling `tools.run_sql.enabled` without a source list exposes the tool
only to return catalog-derived refusals. It cannot execute a statement.

For discovery-only models, the displayed table is the full DataHub dataset name, including
any dots, hyphens, and instance prefix. Field paths such as `customer.address.city` are
metadata, not SQL column references. These rules do not change the SQL paths for databases
explicitly opted in through `database_sources`.
Discovery-only dataset names are bounded to 1,024 UTF-8 bytes and field paths to 300 bytes;
values past those display limits are skipped in non-strict mode and refused in strict mode.

To narrow discovery without binding a source, set `platform_scope` on a metadata-only catalog:

```yaml
metadata_only: true
platform_scope:
  postgres: [fixture]
  bigquery: []
```

This searches for the indexed PostgreSQL instance named `fixture` or any BigQuery dataset.
An empty **instance list** selects an entire platform. Omit the key for an unscoped catalog.
An instance selection uses the indexed `dataPlatformInstance` aspect, so it does not match
datasets that lack that aspect, even if their names carry an instance prefix. Use a platform-wide
entry with `urn_prefixes` if your connector only writes the prefix. Arbitrary URN includes and
excludes remain client-side. The HTTP reader applies them before validating schema fields
when the returned entity has a readable URN, and reports filtered rows as `out_of_scope`.
The scope does not grant query access and is independent of `database_sources`.

Startup logs distinguish the first catalog load, which informs source attachment, from the
composed load and validation of the catalog that will be served. Each completed phase logs
its elapsed time.

To enable query planning for a catalog, remove `metadata_only`, declare the normal source and
binding, and restart the deployment with that configuration.

## How the model maps

| DataHub entity                        | In sutura                                                      |
| ------------------------------------- | -------------------------------------------------------------- |
| `dataset` (`schemaMetadata`)          | A model and its columns, with descriptions                     |
| `semanticModel` relationships         | Joins. A join needs a cardinality, and many-to-many is refused |
| `metric` with the structured property | A certified metric                                             |
| `metric` without the property         | Read and not used                                              |

Outside discovery-only mode, a model is bound to the source that `platforms` or `platform_instances` maps its platform to.
Without either key, every model must be on the `bigquery` platform, and sutura binds it to the
source whose alias is the catalog `name`. That single-platform default applies only when both
keys are empty; a catalog declaring `platform_instances:` alone withholds it, so a `bigquery`
dataset such a catalog did not otherwise map is skipped as `unmapped_platform` rather than
silently defaulting to the catalog `name`. Declaring
`platform_instances:` for a platform binds only that platform's instance-qualified paths; database
platforms use four dot-separated parts, while `s3`, `gcs`, `abs` (Azure Blob) and `adls` use
`<platform-instance>.<bucket>/<key>`. A
deployment still declares `platforms:` for that platform to bind its non-instance-qualified paths.
A model on a platform that is not mapped is skipped as `unmapped_platform` (refused under
`strict: true`). The
[federated](../../examples/federated.md) example maps `postgres` and `clickhouse`.

DataHub database platform-instance paths use
`<instance>.<db>.<schema>.<table>`. Their leading segment selects the source from
`platform_instances`; the remainder stays a qualified database table. On `s3`, `gcs`, `abs` (Azure Blob) and `adls`,
the corresponding dataset name is `<platform-instance>.<bucket>/<key>`. The object-store source
passes the configured platform instance separately from its browse path (`bucket/key`), then the
dataset URN encodes the instance before a dot. That leading segment selects the source; the
remaining `bucket/key` becomes a root-relative object key for a `files` source. Parent and absolute
paths are refused by the key parser. This mapping was checked against the published SDK source,
not a live object store. There is no
`database:` setting here - database path segments come from the dataset's own urn, read as written,
never from a config key. For object stores, only a prefix matching a declared instance is removed;
otherwise a direct `platforms` mapping receives the full browse path, including a dotted bucket.
A configured prefix takes precedence over a dotted bucket with the same leading component;
choose instance tokens that do not overlap your direct bucket names.
Database instance segments with no `platform_instances` entry are skipped as
`unmapped_platform_instance` (refused under `strict: true`), named by the instance, rather than the
generic "not a usable table path".

A model is named by its platform and the whole path of its dataset, joined by `__`, with `_` for
each character a model name refuses. The dataset `acme-prod.sales.orders` on `bigquery` is the
model `bigquery__acme_prod__sales__orders`. A platform-instance dataset keeps its instance token in
the name too: `warehouse1.acme.sales.orders` on `bigquery` is
`bigquery__warehouse1__acme__sales__orders`, not the instance-stripped
`bigquery__acme__sales__orders`, because two instances of the same platform can otherwise resolve
the identical `<db>.<schema>.<table>` and collide on name; there is no `strip_platform_instance`
setting to opt out of this, the instance is always kept. A metric document names its model by this
name in its `model` field. A name longer than 63 characters keeps its first 54 characters, then `_`
and eight hex digits of a hash of the whole name. Two datasets that map to one name are refused as
a duplicate model.

A relationship endpoint (`from` or `to` of a semantic model) joins only through the exact dataset urn
it names, and that urn must name a dataset the same read returned. An endpoint that names any other
dataset, on any platform or environment, is refused, and the error names the endpoint and the urn.

## Identity

The reader sends the token from `token_file` on every request. It is one token for every caller,
because sutura loads a catalog without a caller's identity.

## Structured properties

With `metadata_only: true`, each dataset's `structuredProperties` aspect is served as a list of
`{ name, values }` beside its glossary terms and owners. The name is the property definition's
`displayName`, then its `qualifiedName`, then the key of its urn. Values are untrusted catalog
prose, shown only where catalog prose is quoted.

| Key                                   | Type    | Default | Meaning                                                                                                                                                                                              |
| ------------------------------------- | ------- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `structured_properties`               | bool    | `true`  | `false` does not request the aspect. Writing any key below beside `false` is refused, since it would do nothing.                                                                                     |
| `structured_property_allow`           | list    | none    | Qualified names. When set, only these properties are served.                                                                                                                                         |
| `structured_property_deny`            | list    | none    | Qualified names removed entirely, for example a git location. A deny wins over the allow list.                                                                                                       |
| `max_structured_property_bytes`       | integer | `4096`  | The longest one value, `64` to `1048576`. A longer value is cut and ends in ` [truncated]`.                                                                                                          |
| `max_structured_property_model_bytes` | integer | `16384` | The most value bytes for one model, at least the per-value limit. Once spent, a property's remaining values are one entry that counts them, and later properties one entry, `structured_properties`. |

A deny matches a property's urn, urn key, qualified name or display name. An allow matches only the
first three. A property whose definition gives no qualified name is withheld whenever either list is
set, since a list is written in qualified names and one this cannot read cannot be checked. With no
list, it is named by its display name, or its urn key when it has none. The lookup is one
`structuredproperty` batch request per hundred new property urns.
