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

| Key                    | Type    | Default   | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| ---------------------- | ------- | --------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `endpoint`             | string  | required  | `scheme://host[:port]`. `https` for any host, `http` only for a loopback IP address. No path and no `user@`.                                                                                                                                                                                                                                                                                                                                              |
| `token_file`           | path    | required  | A file that holds a DataHub personal access token. sutura reads it once at startup.                                                                                                                                                                                                                                                                                                                                                                       |
| `metric_property`      | string  | required  | The qualified name of the structured property that holds the metric document.                                                                                                                                                                                                                                                                                                                                                                             |
| `platforms`            | map     | none      | Each DataHub platform, mapped to the `sources:` alias that serves its datasets. An alias that `sources:` does not declare, an empty map, a platform with no source, and a platform name that is empty or holds whitespace all stop startup.                                                                                                                                                                                                               |
| `platform_instances`   | map     | none      | Each DataHub platform name, mapped to its own instance-token-to-`sources:`-alias map - `github.com/telekom/sutura#2141`/`#2146`. Keyed by `(platform, instance)` so the same instance token resolves on its own platform only. An alias that `sources:` does not declare, an empty map at either level, an instance with no source, and a blank platform or instance token all stop startup.                                                              |
| `deadline_seconds`     | integer | `30`      | One time limit for all requests of one catalog read. `0` is refused.                                                                                                                                                                                                                                                                                                                                                                                      |
| `max_response_bytes`   | integer | `8388608` | The size limit for one response page. A page over the limit halves the requested page size and retries, down to one entity; the halved size then sticks for the rest of that entity kind's scroll rather than restarting at the configured size. Each retry spends the read's shared `deadline_seconds` like any other request. A page that is still over the limit at one entity refuses, naming `max_response_bytes` and the page size. `0` is refused. |
| `strict`               | bool    | `false`   | `true` refuses the whole load on the first unusable column, description, relationship, metric or dimension. `false` (the default) drops that one element and keeps the rest, counted and logged.                                                                                                                                                                                                                                                          |
| `environments`         | list    | none      | An allow list of DataHub `<env>` tokens (e.g. `PROD`). A dataset whose urn carries a different token is scoped out - never offered as a model candidate, never counted as a skip. Empty (the default) keeps every environment.                                                                                                                                                                                                                            |
| `exclude_environments` | list    | none      | A deny list of `<env>` tokens, applied after `environments`. A dataset whose token matches is scoped out the same way.                                                                                                                                                                                                                                                                                                                                    |
| `urn_prefixes`         | list    | none      | An allow list of urn string prefixes. A dataset whose urn matches none of them is scoped out the same way as an excluded environment.                                                                                                                                                                                                                                                                                                                     |
| `exclude_urn_prefixes` | list    | none      | A deny list of urn string prefixes, applied after `urn_prefixes`.                                                                                                                                                                                                                                                                                                                                                                                         |

All four scope filter keys are read only when `kind: datahub`; written on any other catalog kind,
startup refuses, naming the catalog and the key. There is no `domains` or `tags` filter - DataHub's
domain and tag assignments are not read by this catalog at all, scoped or not; filtering on them
would need the aspect itself to be carried first.

Filtering happens after fetching: every dataset is still read from DataHub, and the filters decide
which of them are modelled. A dataset a scope filter excludes is not modelled and is counted under
the `out_of_scope` reason, the same in strict and non-strict mode, so an operator can see how much
the filters removed. A
relationship or metric that names a model whose only dataset was scoped out IS covered by the
graceful drop-and-cascade in [Unusable elements](#unusable-elements) below in non-strict mode: it
is dropped and recorded, counted separately from an ordinary dropped-model cascade (a name
collision, for instance) so the two are told apart in the report. `strict: true` keeps refusing
that reference, the same as any other defect it hard-fails on.

`sutura serve` reads all catalog entries again at the shortest `refresh_seconds` among them. The default is 900, and `0` is refused. See [Serving](../../serving.md).

## Unusable elements

By default (`strict: false`) a column, description, relationship, metric or dimension this
catalog cannot carry is dropped, not a reason to refuse the whole load - a model name collision
drops every colliding dataset, and a relationship or metric naming a model that was itself
dropped cascades rather than failing. `strict: true` reproduces the previous behaviour exactly:
the first such element refuses the load, by name.

Every drop is counted by its reason and, for the first 20, kept as a detailed example (urn,
platform, element path). A fresh load logs one summary line naming the total, the per-reason
counts and up to 20 offender lines, with a trailing `+N more` marker past that bound; a refresh
logs only what changed since the previous load. Read the counts and examples back through
`SemanticCatalog::load`'s `DataHubCatalog::last_report`, or `sutura catalog-status`. The bounded
example list means at most 20 offenders per reason are named exactly; which elements fall outside
that bound is not reconstructable, only that there were more.

**`strict: false` and every candidate dropped loads an empty catalog, not a refusal
(`github.com/telekom/sutura#2142`)**: `sutura serve` still starts, with this catalog contributing
zero models, rather than refusing composition over a declaration this empty load could not keep.
`sutura catalog-status` and the status route always report the top-level model count and the
counts by drop reason. **Two limits on that top-level count**: several `datahub` catalogs mixed
with other kinds (`github.com/telekom/sutura#2147`) each get their own per-catalog entry, naming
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

## How the model maps

| DataHub entity                        | In sutura                                                      |
| ------------------------------------- | -------------------------------------------------------------- |
| `dataset` (`schemaMetadata`)          | A model and its columns, with descriptions                     |
| `semanticModel` relationships         | Joins. A join needs a cardinality, and many-to-many is refused |
| `metric` with the structured property | A certified metric                                             |
| `metric` without the property         | Read and not used                                              |

A model is bound to the source that `platforms` maps its platform to. Without `platforms`, every
model must be on the `bigquery` platform, and sutura binds it to the source whose alias is the
catalog `name`. A model on a platform that is not mapped is refused at load, by name.
The [federated](../../examples/federated.md) example maps `postgres` and `clickhouse`.

DataHub's own platform-instance naming (`github.com/telekom/sutura#2141`) writes a dataset's table
path as `<instance>.<db>.<schema>.<table>` - one segment more than a table path otherwise carries.
That leading segment is looked up in `platform_instances` and stripped before the rest of the path
is parsed; the model is then bound to the source `platform_instances` names for that instance, not
to `platforms`. There is no `database:` setting here - the `<db>` segment comes from the dataset's
own urn, read as written, never from a config key. An instance segment with no `platform_instances`
entry is dropped under its own reason (named by the instance) rather than the generic "not a usable
table path" - `strict: true` refuses it by name instead.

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
