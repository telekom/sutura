---
title: Kinds and settings
description: The catalog kinds, the data system kinds and the settings that every catalog and every data system reads.
---

# Kinds and settings

sutura connects to two kinds of system. A **catalog** supplies the definitions: models, joins and
metrics. A **data system** holds the data and runs the queries. Each one has an adapter crate and
a page here. [Inbound identity](integrations/identity.md) describes how sutura verifies callers.

## Catalogs

| Catalog                                                | `kind`                  | Supplies                                                  |
| ------------------------------------------------------ | ----------------------- | --------------------------------------------------------- |
| [Markdown catalog](integrations/catalogs/markdown.md)  | `markdown`              | Everything: models, joins, metrics, knowledge             |
| [DataHub](integrations/catalogs/datahub.md)            | `datahub`               | Models, descriptions, joins, metrics                      |
| [OKF](integrations/catalogs/okf.md)                    | `okf`                   | Tables and descriptions                                   |
| [Data Contract](integrations/catalogs/datacontract.md) | `datacontract`          | Tables, types, descriptions, joins                        |
| [OpenMetadata](integrations/catalogs/openmetadata.md)  | `openmetadata`          | Tables, types, descriptions, joins                        |
| [RDBMS dictionary](integrations/catalogs/rdbms.md)     | `rdbms`                 | Tables, types, descriptions                               |
| [Cube](integrations/data-systems/cube.md#catalog)      | `cube`                  | Models, types, descriptions                               |
| [Foundry](integrations/catalogs/foundry.md)            | `foundry`               | Experimental: models, types, joins                        |
| [OpenAPI](integrations/catalogs/openapi.md)            | `openapi`               | Experimental: tables, types, joins                        |
| [Entropy Data](integrations/catalogs/entropy.md)       | `entropy`               | Experimental: models, types, descriptions, joins, metrics |
| [Wren](integrations/catalogs/wren.md)                  | none: an import command | A markdown catalog to review                              |

A catalog that supplies part of the model declares the rest as absent. A catalog without metrics
answers no certified question. A deployment may declare catalogs of more than one `kind` at once;
a `precedence` weight per kind then resolves a collision between two kinds' definitions of the
same model or metric, favouring the higher weight, and refuses a collision at equal weight.
Several entries of one kind make one catalog of that kind.

**Which physical column names are admitted, for any catalog kind that reads one.** A column name
may hold a space, be digits-only, start with a digit, or hold a Unicode letter. It is dropped or
refused (per that catalog's own policy for an unusable element) when it holds a quote character
(`"`, `'`, `` ` ``), a backslash, a `.`, a control character, or one of a named table of invisible,
separator or direction-changing code points (a line or paragraph separator, a byte-order mark, a
zero-width space, a bidi control, a tag character) - that table, not the full Unicode `Cf`
category, is what is refused. A column name starting or ending in whitespace is dropped too. The
only way out is renaming the column at the source - there is no alias or setting that admits one
of these names as written.

### Catalog settings

The catalogs are a list under `catalogs:`. Every entry has these keys:

| Key                     | Type    | Default         | Meaning                                                                                                                                                             |
| ----------------------- | ------- | --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`                  | string  | required        | The name of the entry                                                                                                                                               |
| `kind`                  | string  | `markdown`      | The catalog kind                                                                                                                                                    |
| `dir`                   | path    | required        | The directory that a file catalog reads. Optional for `rdbms` and `foundry`. `entropy` refuses it                                                                   |
| `data_dir`              | path    | required        | Required, and not read by any catalog. Optional for `rdbms` and `foundry`. `entropy` refuses it                                                                     |
| `version`               | string  | required        | The label of the snapshot, for example a commit ID. Up to 128 characters                                                                                            |
| `refresh_seconds`       | integer | 900             | `sutura serve` reads all entries again at the shortest of these. `0` is refused                                                                                     |
| `max_definitions_bytes` | integer | 1048576 (1 MiB) | The authored byte bound every catalog kind assembles its definitions under (`github.com/telekom/sutura#2071`). `0` or above 16 MiB (`16777216`) is refused at parse |

All entries must have the same `version`. A key that sutura does not know is an error. Some keys that only certain kinds read are refused on the other kinds, instead of being ignored: the reader keys `endpoint`, `token_file`, `deadline_seconds` and `max_response_bytes` on `markdown`, `okf`, `datacontract` and `rdbms`; `metric_property` on every kind except `datahub` and `entropy`; and the DataHub-only keys, `owners` among them, on every kind except `datahub`. For the reader keys and `metric_property` the message names the key and the kind that was written. For a DataHub-only key it names the key and the kind that reads it.

## Data systems

| Data system                                                   | `kind`       | Identity of the query                                                                       |
| ------------------------------------------------------------- | ------------ | ------------------------------------------------------------------------------------------- |
| [DataFusion (files)](integrations/data-systems/datafusion.md) | `files`      | The operating-system user of sutura                                                         |
| [DuckDB](integrations/data-systems/duckdb.md)                 | `duckdb`     | The operating-system user of sutura                                                         |
| [BigQuery](integrations/data-systems/bigquery.md)             | `bigquery`   | One service account, or the caller's own account                                            |
| [PostgreSQL](integrations/data-systems/postgres.md)           | `postgres`   | One declared role                                                                           |
| [ClickHouse](integrations/data-systems/clickhouse.md)         | `clickhouse` | One declared user, or a declared user per caller                                            |
| [Oracle](integrations/data-systems/oracle.md)                 | `oracle`     | One declared user. The caller's own token is built and not verified                         |
| [Cube](integrations/data-systems/cube.md)                     | `cube`       | Cube receives one token, or each caller's own token                                         |
| [Foundry](integrations/data-systems/foundry.md)               | `foundry`    | Experimental: one deployment token, or the caller's own Foundry token (built, not observed) |

Cube runs its warehouse query with the database identity in its own driver settings
(`CUBEJS_DB_USER` in the example), not with the caller's identity.

A federated question reads several data systems. Each one runs its part, and DataFusion joins the
parts. Cube cannot run a part of a federated question. ClickHouse runs a part as it runs a whole
question: as its shared user, as the caller's user through `EXECUTE AS`, or with a caller's
`delegation` token.

### Data system settings

The data systems are a map under `sources:`. The key is the alias that a model names in `source:`.
Every entry has these keys:

| Key                     | Type   | Default  | Meaning                                                                                                                                                                                                                                                                 |
| ----------------------- | ------ | -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kind`                  | string | required | `files`, `duckdb`, `bigquery`, `postgres`, `clickhouse`, `oracle`, `cube` or `foundry`                                                                                                                                                                                  |
| `posture`               | string | required | `shared-service-user`: one identity for every caller. `impersonation-at-source`: the caller's own identity (BigQuery and ClickHouse; on Oracle it is built and not verified, so not supported yet; on Foundry it is experimental, built and not observed on any tenant) |
| `acknowledged_because`  | text   | not set  | Your reason to serve one identity to every caller. Required for a shared source when `security.identity` is `multi-user`                                                                                                                                                |
| `verification_identity` | text   | not set  | The identity that checks anchors at startup. Only on an `impersonation-at-source` source                                                                                                                                                                                |
| `workload_identity`     | block  | not set  | The token exchange of an `impersonation-at-source` source. See [BigQuery](integrations/data-systems/bigquery.md)                                                                                                                                                        |

`security.identity` is required as soon as one source is declared: `single-user` with
`security.single_user_because`, or `multi-user`. In `single-user` mode, the reason in
`single_user_because` is the acknowledgement for every shared source.

## Environment variables

Every key has an environment variable: `SUTURA__` and the key path in capitals, with `__` between
the parts. For example, `sources.local.data_dir` is `SUTURA__SOURCES__LOCAL__DATA_DIR`.
[Configuration](configuration.md) describes how sutura layers files and variables.
