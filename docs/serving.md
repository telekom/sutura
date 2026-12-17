# Serving over HTTP

`sutura serve` answers certified questions over HTTP. It is a subcommand of `sutura`, and each release publishes it as a
tarball and as a container image. It loads the catalog, runs every declared anchor against the data system, and then
opens the listener. A catalog whose anchors do not reproduce the certified numbers does not start.

## Run it

The default bind is `127.0.0.1:8080`. This command serves the [example data](getting-started.md#get-the-example-data)
as one operator who reads their own files:

```bash
cd examples/single-player
SUTURA__SECURITY__IDENTITY=single-user \
SUTURA__SECURITY__SINGLE_USER_BECAUSE="one operator reading their own files" \
SUTURA__SOURCES__LOCAL__KIND=files \
SUTURA__SOURCES__LOCAL__DATA_DIR="$PWD/data" \
SUTURA__SOURCES__LOCAL__POSTURE=shared-service-user \
  sutura serve
```

The image starts the server when its argument is `serve`: `docker run ghcr.io/telekom/sutura:latest serve`. Inside a
container, loopback is the container, so use `--network host`, or bind `0.0.0.0` with the settings that
[the start-up refusals](#start-up-refusals) require. [Verify a release](verifying-a-release.md) before you run it.

sutura reads its settings from the built-in defaults, `<dir>/base.yaml`, `<dir>/<environment>.yaml` and environment
variables, in that order. [Configuration](configuration.md) lists the layers and the groups.

| Setting                          | Default     | Meaning                                                                                                  |
| -------------------------------- | ----------- | -------------------------------------------------------------------------------------------------------- |
| `server.host`                    | `127.0.0.1` | An IP address of either family, never a hostname                                                         |
| `server.port`                    | `8080`      | The listening port                                                                                       |
| `server.request_timeout_seconds` | `30`        | The longest wait of a caller. At most 300                                                                |
| `server.max_body_bytes`          | `65536`     | The largest request body. At most 1 MiB                                                                  |
| `server.allowed_hosts`           | none        | Host names, with no port, that `/v1/*`, `/docs`, `/openapi.json` and `/mcp` answer                       |
| `server.role`                    | `serving`   | `serving`, `worker` for a node that holds no data, or `reading-worker` ([a worker node](#a-worker-node)) |
| `security.access_token`          | none        | The deployment token: an RFC 6750 `b64token` of at least 32 characters                                   |
| `security.metrics_token`         | none        | The token of `GET /metrics`, with the same form. It must differ from the deployment token                |

Each data system and each catalog has its own settings. See the [integrations](integrations/index.md).

`sutura serve` reads all catalog entries again at the shortest `catalogs[].refresh_seconds` among them. The default is 900, and `0` is
refused. A refresh swaps the served catalog. A new question uses the new snapshot, and a question in flight ends on the
snapshot that it started with. A bundle that fails the start-up checks is refused, and the served catalog stays in place.
On a `files` source, a bundle that names a table that the engine did not attach at start-up is refused until a restart.

## Start-up refusals

Every row below is a refusal to start, not a warning. sutura reports all refusals at once and names the setting.

Off-host means that callers can arrive from other hosts: a non-loopback `server.host`, a `rate_limit.trusted_proxies`
hop, a `security.tls_termination` of `sidecar` or `ingress`, or a `server.allowed_hosts` entry that is not a loopback
address. `localhost` is a name, not an address, so it counts. `/v1`, `/metrics` and `/mcp` use this one rule.

| Configuration                                                                                                                     | What to do                                                                                  |
| --------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| A bind address that other hosts can reach, and no `security.tls_termination`                                                      | Declare `sidecar`, `ingress` or `in-process` ([TLS](#tls))                                  |
| No `security.access_token` and no `security.inbound` on a serving node, in production or off-host                                 | Set one of them                                                                             |
| `security.access_token` together with `security.inbound.mode: direct`                                                             | Remove one: both use `Authorization: Bearer`                                                |
| `security.access_token` together with `behind-gateway` and `transit_header: authorization`                                        | Remove one: both use `Authorization: Bearer`                                                |
| `GET /metrics` reachable with no `security.metrics_token`, in production or off-host                                              | Set `security.metrics_token`                                                                |
| `security.metrics_token` equal to `security.access_token`                                                                         | Use two values                                                                              |
| `server.agent_surface.enabled` with no `security.inbound`, unless the deployment is a guarded `single-user` one                   | Declare `security.inbound` (see [the agent surface](#the-agent-surface-over-http))          |
| `server.agent_surface.enabled` with no `security.inbound` and a source with `impersonation-at-source`                             | Declare `security.inbound`                                                                  |
| No `security.inbound` and `security.identity` is not `single-user`                                                                | Declare `security.inbound`, or `single-user` with its reason                                |
| No `security.inbound` and a source with `impersonation-at-source`                                                                 | Declare `security.inbound`                                                                  |
| A `security.inbound` block with no `mode`                                                                                         | Write `direct` or `behind-gateway`                                                          |
| `security.inbound.algorithms` that names `none`, an `HS*` algorithm, nothing, or keys of two families                             | Name algorithms of one asymmetric key family                                                |
| A `security.inbound.key_set_file` that is unreadable or not a usable key set                                                      | Fix the file. A key with no `kid`, a symmetric key and two keys under one `kid` are refused |
| A key set with no key of the kind that `security.inbound.algorithms` needs                                                        | Add a key of that kind, or change the algorithms                                            |
| `behind-gateway` with no `security.inbound.transit_token_type`                                                                    | Write the `typ` of the gateway, or `any`                                                    |
| `transit_max_lifetime_seconds` outside 1 to 3600, or above 300 without `accept_long_transit_lifetime: true`                       | Use a value in range, or accept the long lifetime by name                                   |
| `security.inbound.key_set_max_stale_seconds` outside 300 to 86400                                                                 | Use a value in range                                                                        |
| `security.inbound.token_type: any` in `direct` without `accept_any_token_type: true`                                              | Keep the default `at+jwt`, or accept `any` by name                                          |
| A `rate_limit.trusted_proxies` block with a `/0` prefix, without `accept_every_address_as_proxy: true`                            | Name the real proxy hops                                                                    |
| `rate_limit.enabled: false`, in production or off-host                                                                            | Set `rate_limit.enabled: true`                                                              |
| `server.role: worker` and a `sources` entry                                                                                       | Remove the sources. A worker reads none                                                     |
| `server.role: worker` and `catalogs` in a file or a variable                                                                      | Remove the catalogs                                                                         |
| `server.role: worker` or `reading-worker` and no `server.tls_node_authority`                                                      | Set it ([a worker node](#a-worker-node))                                                    |
| `server.role: worker` or `reading-worker` and `server.agent_surface.enabled`                                                      | Remove the switch                                                                           |
| `server.role: worker` or `reading-worker` and `server.flight_surface.enabled`                                                     | Remove the switch                                                                           |
| `server.role: reading-worker` and no `sources` entry                                                                              | Declare the sources it reads, or use `worker`                                               |
| `server.role: reading-worker` and no `catalogs` in a file or a variable                                                           | Declare the catalog                                                                         |
| `server.role: reading-worker` and a catalog that reads none of its `sources`                                                      | Declare a source the catalog reads                                                          |
| `server.role: reading-worker` and a BigQuery source without `workload_identity`                                                   | Declare the source's `workload_identity`, or remove it                                      |
| `server.role: reading-worker` and an Oracle source without `split: flashback`                                                     | Declare `split: flashback`, or remove the source                                            |
| `server.port: 0` in production                                                                                                    | Set a port                                                                                  |
| An unknown `SUTURA_ENVIRONMENT`, or an unknown or misspelled key                                                                  | Fix the name                                                                                |
| A configured source and no `security.identity`                                                                                    | Write `single-user` or `multi-user`                                                         |
| A `shared-service-user` source in `multi-user` mode with no `acknowledged_because`                                                | Write the reason on the source                                                              |
| A source that the catalog reads and no `sources.<alias>` entry declares, on a serving node                                        | Declare the source                                                                          |
| `posture: impersonation-at-source` on a source whose adapter cannot impersonate                                                   | Use a posture the adapter supports                                                          |
| An anchor on a metric over an `impersonation-at-source` source with no `verification_identity`                                    | Declare `verification_identity`, or remove the anchor                                       |
| `tools.run_sql.enabled: true`, `security.identity: multi-user`, and a listed source not an acknowledged shared one                | List only acknowledged shared sources, use `single-user`, or leave the tool off             |
| `tools.run_sql.enabled: true` and no `tools.run_sql.sources`, or a listed alias with no source or no raw statements               | List the sources the tool runs over, each one whose adapter runs a raw statement            |
| A feature that the build lacks (`tls`, `agent`, `sql`, or a data system or catalog adapter)                                       | The message names the feature. Use a build that has it                                      |
| `server.nodes.wait_for_workers_seconds` not below `server.request_timeout_seconds`                                                | Lower the wait                                                                              |
| A peer in `server.nodes.others` with an unknown `role`, or `role: "serving"`                                                      | Use `worker` or `reading-worker`                                                            |
| A `server.nodes.others` peer declaring `role: "reading-worker"` with no `sources`, or `role: "worker"` with any                   | Name the sources a reading-worker reads; remove them from a worker                          |
| A `server.nodes.others` IP address of the other family than `server.nodes.address_family`                                         | Write a host name or an address of that family, or set `auto`                               |
| A `server.nodes.address_family` that is not `auto`, `ipv4` or `ipv6`                                                              | Use one of the three                                                                        |
| Two `server.nodes.others` peers naming the same origin, or one naming this node's own `own` address                               | Remove the duplicate, or the self-reference                                                 |
| A `server.nodes` address with a path, query, userinfo or a fragment that is not an IP address                                     | Use the bare `https://host:port` origin, or `#<ip>` to dial it at that address              |
| A `server.nodes.others` peer declaring `role: "reading-worker"` reading a source this deployment's own `sources` does not declare | Declare the source here too, or remove it from the peer's list                              |
| A `server.nodes.others` peer declaring `role: "reading-worker"` reading a declared source, and no `security.inbound`              | Declare `security.inbound`, or remove the source from the peer's list                       |

Before it opens the listener, sutura checks that the tables of the catalog exist. It asks BigQuery. A missing table, a
refused listing and an inconsistent listing refuse to start. If BigQuery cannot be reached, the log has a `WARN`, and
the server starts. A `files` source refuses to start when the catalog names a table that the engine did not attach.
The other data systems do not report their tables at start, so a missing table fails on the first question against it.
The log has `INFO` lines about the check in two cases. When BigQuery is the only kind, each BigQuery source that a
model of the catalog reads gets one line: every table is there. When there is more than one kind of data system, the
check runs over every source, and each source that a model reads gets one line. BigQuery says that every table is
there. Every other kind, `files` included, says that the adapter does not report which tables it holds. A deployment of
one kind other than BigQuery (`files`, Postgres, ClickHouse, Oracle, DuckDB or Cube) logs no line about tables.

## Who is asking

Without `security.inbound`, the deployment token authenticates the deployment and not the caller. Every question runs
with the access of the deployment.

With `security.inbound`, every request carries a token that sutura verifies: signature, issuer, expiry and an audience
that equals the resource identifier of the deployment. The verified subject goes into every audit record.
The internal caller key is the configured verifier id and exact signed `sub`. Equal subjects or addresses from
different verifiers remain separate callers. Backend principal and address spelling remain unchanged; source
`admitted_by` bounds which verifiers may assert them. The audit record names the verifier id, issuer and mode.
There is no default mode:

| Mode             | Use it when                                                                                                     |
| ---------------- | --------------------------------------------------------------------------------------------------------------- |
| `direct`         | Callers send their own access token in `Authorization: Bearer`                                                  |
| `behind-gateway` | A gateway authenticates the caller and sends a signed assertion in its own header or in `Authorization: Bearer` |

[Inbound identity](integrations/identity.md) has the settings, the key set and its rotation. In `direct` mode, a
refused request gets `401` with a `WWW-Authenticate: Bearer` challenge. sutura does not say which check failed. A
token with an unknown `kid` while the last look at the key set failed to read it gets `503 identity_unavailable` with
no challenge. A key set that sutura reads and refuses is `401`. An unknown `kid` less than 30 seconds after a
look that read the key set is `401` too, because sutura does not look again so soon. When no look has read a usable
key set for `key_set_max_stale_seconds`, every token gets `503 identity_unavailable` with no challenge.
[Serving behind a gateway](serving-behind-a-gateway.md) covers a gateway that signs into `Authorization`.

The `scope` claim of the token decides which operations the caller can use:

| Scope                 | Operation                            |
| --------------------- | ------------------------------------ |
| `sutura:catalog.read` | `GET /v1/catalog`                    |
| `sutura:metrics.ask`  | `POST /v1/query`                     |
| `sutura:sql.run`      | `POST /v1/sql/run`, the raw SQL tool |

A verified token that lacks the scope of the operation that it calls gets `403` with `code: insufficient_scope`, and the detail names the
scope to grant. A scope decides which operations the caller can use, not which rows an answer holds. The posture of
the source decides whose access governs the rows.

`security.identity` is `single-user` or `multi-user`. `single-user` needs `security.single_user_because`.
`multi-user` needs `acknowledged_because` on each `shared-service-user` source.

### The agent surface over HTTP

`sutura serve` mounts the agent surface at `/mcp` (MCP over streamable HTTP) when `server.agent_surface.enabled` is
`true`. The default is `false`. A build without the `agent` feature refuses the setting and names the feature.

- With `security.inbound`, `tools/list` shows only the tools that the scope of the caller grants. The tools are
  `describe_catalog` and `ask_metric`, and `run_sql` when it is on.
- Without `security.inbound`, `/mcp` serves only a `single-user` deployment that is not
  [off-host](#start-up-refusals), or that is behind both `security.access_token` and `rate_limit.enabled`. Then it
  answers every caller as the deployment, with every tool the deployment turns on.
- `/mcp` and `/v1` share the controls in [the two surfaces](#the-two-surfaces).

#### The two surfaces

| Control                       | `/v1`                                                                        | `/mcp`                                                                                                             |
| ----------------------------- | ---------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| Deployment token              | `security.access_token`, else `401`                                          | The same                                                                                                           |
| Caller identity               | `security.inbound`, else `401` with a challenge                              | The same                                                                                                           |
| Scope                         | `403` with `code: insufficient_scope`                                        | `tools/list` shows only the granted tools. A call to another tool is a JSON-RPC error that names the scope         |
| `Host` list                   | `403` with `code: host_not_allowed`                                          | The same. A request with no `Host` gets `400`                                                                      |
| Rate limit                    | The API tier                                                                 | The same bucket: requests to `/v1` and `/mcp` spend one burst                                                      |
| Body cap                      | `server.max_body_bytes`, `413` with `code: too_large`                        | The same cap. The `413` has the body of the MCP transport                                                          |
| Request deadline              | `server.request_timeout_seconds`, `408`                                      | The same deadline. A question that outruns it gets a tool error, or the `408` when the request bound expires first |
| Concurrency                   | `runtime.max_concurrent_queries`, `503` with `at_capacity`                   | The same bound. A full deployment answers with a tool error                                                        |
| Row and byte caps of a result | `413` with `code: result_too_large`                                          | The same caps                                                                                                      |
| A refused question            | The status and the `code` of [the table](#a-refusal-carries-a-status)        | `"outcome": "refusal"` and the same `code` in the tool result, with no `status`                                    |
| Correlation id                | The `x-correlation-id` of the request, or a new id, on each of its log lines | The same                                                                                                           |
| Log                           | The request line, and a `question received` line with the metric and grain   | The request line                                                                                                   |
| Audit record                  | One for each outcome                                                         | The same                                                                                                           |
| Metrics                       | `401` and `429` counts, question count and duration, admission wait, shed    | `401` and `429` counts                                                                                             |
| TLS                           | The one listener                                                             | The same                                                                                                           |
| Interface description         | `/openapi.json` and `/docs`                                                  | `initialize` and `tools/list`                                                                                      |

`sutura mcp` serves the same two tools over standard input and output, for a locally launched agent. It has no
caller identity and grants every tool the deployment turns on. `runtime.max_concurrent_queries` and
`server.request_timeout_seconds` bound it.

### The raw SQL tool

`tools.run_sql.enabled` is `false` by default. When it is off, `run_sql` is not in `tools/list` or in `/openapi.json`. A
call to `/v1/sql/run` gets `403` with `code: tool_not_enabled` and a detail that names `tools.run_sql.enabled`. A
`run_sql` call over `/mcp` or `sutura mcp` gets the JSON-RPC error `-32601` with the message `` `run_sql` is not enabled
on this deployment. The operator turns it on with `tools.run_sql.enabled`. ``. This holds for every caller, with or
without the scope. When it is on, the caller needs `sutura:sql.run` as well: without it, `/v1/sql/run` gets `403` with
`code: insufficient_scope`, and `/mcp` gets `-32601` with a message that names the scope. `tools.run_sql.sources` lists,
by alias, the sources the tool runs over. Nothing is inferred: an empty list, or one naming an alias twice, does not parse;
with the tool on, no list is a startup refusal, and so is an alias that no source declares or whose adapter runs no raw
statement. A build without the `sql` feature passes the statement, unparsed, to the one listed source, and answers only
where the deployment has one source. The row cap of a certified answer applies, and every call writes an audit record.
The page of the data system says what bounds a statement: [Postgres](integrations/data-systems/postgres.md),
[DuckDB](integrations/data-systems/duckdb.md), [Oracle](integrations/data-systems/oracle.md#raw-sql).

**Database permissions are the first defense against secret disclosure.** The asking user's
database identity, and any shared account that executes for them, must never have permission to
read secrets they are not authorized to see. Grant access to restricted views that omit sensitive
columns or redact them in the database; deny access to their underlying tables and to functions
that expose the original values. This applies to every supported data system. Catalog exclusions
and text redaction are a second layer of defense, never a reason to grant access to secrets.

Masking returned text alone does not protect search: predicates, ordering and aggregates can reveal
information about the original value. A redacted view must apply its transformation before those
operations. Pattern rules can miss a secret or fail to match a new format; exercise them against
representative data and keep the underlying permissions restricted even when those checks pass.

Cube's SQL planner cannot execute regex replacement. For Cube, the runtime fetches bounded source
rows and applies the policy locally before query predicates, ordering, joins and aggregates that
read a policy column. Raw values therefore enter the process; source row caps, memory limits or
deadlines can refuse queries that would otherwise push down. A `WHERE` conjunct that reads no policy
column and is one of the listed exact comparisons (`docs/raw-text-search.md`, "Narrowing a Cube
search") is also sent to Cube, so the 10,000-row answer cap counts the rows it keeps. The policy
still runs locally before any conjunct over a policy column. Other data systems apply their
policies in source-side views.

Text policies require a build with SQL planning. In a Markdown physical model, declare them on a
text column:

```yaml
columns:
  - name: SCRIPT
    type: CLOB
    max_text_bytes: 8192
    redact:
      - pattern: "(?i)IDENTIFIED[[:space:]]+BY[[:space:]]+[^[:space:]]+"
        replace: "IDENTIFIED BY ***"
```

[An optional raw search prefilter](raw-text-search.md) requires a per-column acknowledgement of
secret-dependent timing and conservative proof; redacted text still decides every answer.

For a native `rdbms` dictionary, put the same settings in `column_rules` on its catalog entry,
with `column: SCRIPT*` selecting column names by dictionary pattern. This admits Oracle CLOB and
NCLOB columns only when a bound is present. Without a bound, native dictionaries still refuse
those columns and the Oracle row reader still refuses raw LOB values.

The planned source statement wraps each protected table with a projection that redacts text,
then bounds it, before the caller's projection, predicates, ordering, joins or aggregates.
DuckDB, DataFusion, PostgreSQL, Cube, ClickHouse, BigQuery and Oracle use their native regex
functions. An unplannable statement over a catalog with a policy is refused, including in a build
without SQL planning; it cannot fall back to unmodified pass-through. Policies currently require
mapped text columns in a physical-schema catalog without certified metrics. Conflicting policies
for the same physical column, including an unprotected alias, refuse catalog validation.

Rules run in declaration order, using the source engine's regex syntax. Only a leading `(?i)`
flag is portable here; other `(?` constructs are refused. Replacements are literal: `$` and
backslash are refused, so capture substitution is unavailable. There are at most eight rules per
column, and patterns and replacements are at most 512 bytes. An invalid source regex fails the
query; there is no retry against unredacted text. Matching remains the operator's responsibility:
this example does not recognize every possible secret format.

`max_text_bytes` ranges from 32 to 1048576. Truncation reserves four UTF-8 bytes per retained
character and 14 bytes for the visible `...[truncated]` suffix. It can cut ASCII text well before
the declared byte limit. Oracle additionally caps the effective bound at 4000 bytes and uses
`DBMS_LOB.SUBSTR` to return scalar text. Null stays null; search and aggregates see the same cut
text as a read. A redaction-only policy leaves text unbounded and does not enable Oracle LOB reads.

`tools.run_sql.federation_allowed` is `false` by default. A build without the `sql` feature refuses to start with `true`,
or with more than one listed source, because it links no SQL parser. A build with it plans every statement, with the switch
on or off, over the tables that the catalog declares on the listed sources and the caller's view holds. It cuts the plan
into supported parts, and runs each part at its source under that source's posture.
Input uses DataFusion SQL, including `LIMIT` instead of `FETCH FIRST`. Double quotes select an exact
identifier. Unquoted physical table and column names fold to uppercase at an Oracle source and
lowercase at other sources; SQL aliases follow the planner's lowercase folding unless quoted.
Physical metadata is preserved, so an Oracle table or column declared with mixed or lowercase names
needs its exact quoted name. A table is named by its physical path (`table`, `schema.table`) or
that path prefixed with the listed source it lives at (`source.table`, `source.schema.table`); both
readings are always tried, never one only once the other has failed, so an unprefixed name two
listed sources both carry stays refused as `unknown_table` rather than picking one, and a name that
resolves both ways at once - its own physical path, and some other table's source prefix - is
refused the same way rather than given either reading. A name whose first segment spells a listed
source that does not itself hold the rest of the path is not refused for that reason alone: it
still resolves physically, wherever its full path matches a table's own, exactly as if that first
segment were an ordinary schema or project name rather than a source id. The source
segment compares to the source's own id unfolded by either source's dialect, so `crm.CRM.orders`
reaches an Oracle source without quoting `crm`. A statement
that resolved any reference only by naming its source refuses outright if it still fails to plan;
it never falls back to running the caller's own text against a single listed source, because that
text is not admission-checked and the source has no notion of a sutura source id. The source prefix
is a FROM-clause reading only: a column reference whose own qualifier is longer than every
in-scope table's path - repeating the source segment ahead of a table already named in `FROM`
(`source.schema.table.column`), say - is refused as `unknown_column` rather than reaching the
planner unresolved, where `DataFusion`'s own column resolution would otherwise skip the extra
leading segment and silently bind it to the wrong table.

An unresolved admitted table is `unknown_table`, and an unresolved admitted column is `unknown_column`.
Hidden tables have the same detail as absent tables; excluded columns have the same detail as absent
columns. Recognized unsupported input is `unsupported_syntax` with a fixed construct description,
including `select 1`, table functions and `FETCH FIRST`. A planned source part that fails without a
more specific safe refusal is `source_failed`; other planning or local execution failures remain
`statement_failed`. A statement part that reads a column under a text policy and runs past the deadline at a source that
applies it is `policy_search_needs_narrowing`; see [raw text search](raw-text-search.md). These details contain no engine or source
error text. `describe_catalog` helps discover the admitted catalog; the operator can enable `prompt.list_physical_schema` to list physical
names. These categories describe the planned path; a build without `sql` retains its source's generic
`statement_failed` refusal.

With the switch
off, a statement that reads more than one source is refused with `plan_spans_more_than_one_source`. With it on, the join or
aggregate over the parts runs in this deployment, and the answer names each source that it read and the posture that ran
there. Cube joins combine locally even with one source and this switch off. Their supported child plans run at Cube;
transferring more rows can reach the existing per-leg row, working-set or deadline limits sooner.
Planning and that local part stop at the request's deadline. What this does not bound:

- The local part runs in the deployment's memory, within the combiner's working set. It stops at the deadline only at its
  next batch, so one batch, or the final pass of a sort, runs to its end.
- Each part's rows are held in the deployment's memory before the per-part row cap refuses them - up to one row past the
  cap, whatever their width - and are not charged to the memory pool.
- A scalar function over constants, such as `repeat`, is folded while the statement is planned. Neither the deadline nor
  the working set stops it, so a large enough value can abort the process rather than be refused. So can an expression
  nested deeply enough to exhaust the planner's stack. The default image has no `sql` feature;
  the explicitly named `:<version>-sql` image does. Enabling the tool requires accepting these planner limits.
- A certified answer that combines legs shares one runtime with the local part, and may wait while it runs.

## Endpoints

| Method and path                                               | Token                                                     | Purpose                                                                                      |
| ------------------------------------------------------------- | --------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| `GET /health`                                                 | none                                                      | Liveness. The body is `{"status":"ok"}`                                                      |
| `GET /.well-known/oauth-protected-resource[/<resource path>]` | none, `direct` mode only                                  | RFC 9728 metadata of the resource                                                            |
| `GET /v1/catalog[?model=<name>\|metric=<name>]`               | `security.access_token` if set, and `sutura:catalog.read` | The metrics, grains, dimensions, allowed filter values and knowledge                         |
| `POST /v1/query`                                              | `security.access_token` if set, and `sutura:metrics.ask`  | One certified question                                                                       |
| `POST /v1/sql/run`                                            | `security.access_token` if set, and `sutura:sql.run`      | The raw SQL tool, when it is on                                                              |
| `POST /mcp`                                                   | as `/v1`, when `server.agent_surface.enabled`             | The agent surface                                                                            |
| `GET /metrics`                                                | `security.metrics_token` only                             | Counters in the Prometheus text format                                                       |
| `GET /openapi.json`, `GET /docs`                              | `security.access_token` if set                            | The interface description and a browser interface. Off in production by default (`api.docs`) |

`/openapi.json` and `/docs` do not check `security.inbound`, so with `security.inbound` and no `security.access_token`
they answer every caller. This is by design: the document is the same for every deployment of a build, apart from
`tools.run_sql.enabled`, and it holds no catalog, source or credential. Set `api.docs: false` to keep it off.

`/health` and `/metrics` sit outside the `/v1` prefix, and `/metrics` is outside the concurrency bound. `/metrics` shares
the listener with the API, so only a network control can keep it internal. Its labels are fixed, and no label holds a question, a
caller or a source.

There is no readiness route. The listener opens only after every anchor reproduces its certified number, so an open
port already means a verified catalog, and `/health` is the one probe.

`GET /v1/catalog`'s own listing is held to the same shared byte bound ([the agent prompt](agent-prompt.md) names it)
as the agent surface's `describe_catalog`: the body's fixed parts (`provenance`, `catalog_prose`, `knowledge`) are
measured first, and only what remains - less a reserve held back up front for the omission list's own worst-case
size, so that list cannot itself be what pushes the body over the bound - is spent on its `metrics` list, not its
`models`, since this body carries no model listing at all. A catalog that crosses it comes back with whole metrics
up to the bound plus an `omitted_metrics` list, never a metric cut off mid-way; each entry is a `{"metric": ...,
"model": ...}` object rather than a joined string, so a client reads either field without parsing the other out of
it, and `omitted_metrics_more` carries the count past that list's own cap. As on the agent surface, the FIRST metric
is always included even if it alone is larger than what remained, so a body can land over the bound by that one
metric's own size - see [the agent prompt](agent-prompt.md)'s own note on this for the exact shape of that overshoot.
`?model=<name>` narrows the answer to one named model's own metrics. For a model that is not metadata-only it also carries that model's description, tags and glossary terms as `model_metadata`, whether or not `prompt.list_physical_schema` is on (the agent tool serves them only with it). `prompt.catalog_prose: omitted` withholds the description and terms and keeps the tags: they are labels, not prose, here, although the agent tool's text rendering labels them untrusted catalog prose. A caller scoped by audience gets no `model_metadata` for a model with no audience of its own, even where that model's metrics are visible. The text is spent AFTER the metrics, from what they and the omission list's reserve leave, so it never costs a metric its place beyond the 32 bytes held back for the flag; text that does not fit is left out whole and flagged `model_metadata_omitted`. For `model_metadata` the one-metric overshoot above is the only way past the bound; a discovery model's columns are still spent before the metrics, out of their share. `?metric=<name>` narrows it to exactly that one
metric's own entry instead, read back whole and outside the byte bound - the way to read back a metric a previous,
byte-bounded listing named in `omitted_metrics` but left out. Give at most one of the two. A name that does not parse
as a model or a metric name is `400 not_a_question`; a name that parses but names nothing this caller may see
(unknown, or real but invisible) is `404 model_unknown` or `404 catalog_metric_unknown`; `model` and `metric` given together
is `400 not_a_question` too. Any other query key is `400 not_a_question` as well: the route takes no further
parameter.

### A refusal carries a status

`POST /v1/query` answers `200` only when the question was answered. An answer has `"outcome": "answer"` and the
definition version and digest that it came from:

```json
{
  "outcome": "answer",
  "provenance": {
    "definition_version": "local-1",
    "definition_digest": "bbc08b0aadb05419d46c0855edcf9db6c1b204fead86569bc4c872377cd55af4"
  },
  "executions": [{
    "kind": "datafusion",
    "source": "local",
    "stage": "files",
    "logical_plan": "Projection: period, recurring_revenue\n  TableScan: monthly_revenue"
  }],
  "columns": ["period", "recurring_revenue"],
  "rows": [["2026-06-01", "202121"]]
}
```

HTTP and MCP answers carry an ordered `executions` list:

| `kind`          | Contents                                                                                                                                    |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `sql`           | Source, dialect, final submitted SQL and ordered typed parameters.                                                                          |
| `datafusion`    | Source for `stage: "files"`, or `source: null` for `stage: "combine"`, and diagnostic logical-plan text.                                    |
| `cube`          | Source and the native submitted JSON payload, including each continue-wait retry.                                                           |
| `node`          | Source, outbound native leg and its typed parameters, followed by the remote peer's flat execution records.                                 |
| `bigquery_read` | Source, `operation: "adbc_read_partition"` and the SHA-256 of the actual opaque stream descriptor. The descriptor itself is never returned. |

SQL is captured at the adapter-to-driver boundary. The PostgreSQL driver's internal
`COPY (...) TO STDOUT (FORMAT binary)` transport wrapper is excluded.

Each SQL/Node parameter has `binding: {"kind":"position","value":0}` for a zero-based
position, or `binding: {"kind":"named","value":"p0"}` for ClickHouse. Its `value` has
`type` and `value`: `utf8` text or `date32` days since the Unix epoch for Arrow bindings;
`oracle_string` text or `oracle_date` ISO date for Oracle's native bindings. Values are not
inlined into SQL. ClickHouse SQL includes the final placeholder, timeout-settings and
`EXECUTE AS` rewrites.

Federation, drill-across and partitioned execution retain their individual source and combine
submissions. Distributed worker records are ordered by (stage, task), then each task's native
read-start sequence; this is neither a global logical-plan order nor a wall-clock order. Repeated
submissions are retained. A successful adapter result with no capture fails the answer. This is disclosure to the caller authorized to
ask the metric: physical identifiers and certified fixed-filter values may be visible, independently
of the audience policy for catalog listings. Authentication and session-control statements are not
included. Refusals carry no `executions` field.

Logical-plan text may change and is neither SQL, a physical plan nor a stable replay format.
Native stream-read digests identify an operation without making it replayable. Never invent
verification SQL for a record that supplies none. Records sit outside definition and schema digests;
they are not cryptographic proof of execution, and a remote receipt describes what the peer reported.
Even exact SQL needs the original attachments and execution context to replay. The response text
budget counts every record and binding, but excludes JSON escaping and structural overhead; it is
not a strict JSON wire-size limit.

A refusal has `"outcome": "refusal"` and a status, a stable `code` and a sentence:

```json
{
  "outcome": "refusal",
  "reason": {
    "code": "metric_unknown",
    "status": 404,
    "detail": "this catalog defines no metric called `customer_lifetime_value`"
  }
}
```

| Status | `code`                                                                                                                                                                                                                                                                                                                                                    |
| ------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `404`  | `metric_unknown`                                                                                                                                                                                                                                                                                                                                          |
| `403`  | `dimension_not_permitted`, `dimension_not_filterable`, `dimension_value_not_allowed`, `source_refused`, `credential_unavailable`, `address_outside_domains`, `bill_to_not_allowed`, `no_billing_project`, `remote_leg_not_certified`                                                                                                                      |
| `409`  | `plan_spans_too_many_sources`, `question_needs_too_many_legs`, `plan_needs_too_many_lookup_legs`, `federation_not_executable`, `federation_link_type_mismatch`, `federated_answer_not_well_formed`, `plan_tables_share_an_identifier`, `multi_metric_top_not_executable`, `cross_model_ratio_without_shared_calendar`, `cross_model_ratio_link_ambiguous` |
| `413`  | `result_too_large`: more rows than the cap, more data than the data system returns at once, or more bytes than a response may hold                                                                                                                                                                                                                        |
| `422`  | `dimension_not_conformed`, `too_many_metrics`, `duplicate_metric_name`, `grain_not_supported`, `time_range_too_long`, `too_many_dimensions`, `too_many_filters`, `duplicate_dimension`, `cross_model_ratio_without_shared_dimension`, `top_over_uncertified_rows`, `resources_exhausted`, `deadline_exceeded`                                             |
| `429`  | `budget_exhausted`                                                                                                                                                                                                                                                                                                                                        |
| `503`  | `source_unavailable`, `workers_not_ready`, `node_lost`. These are the refusals worth a retry                                                                                                                                                                                                                                                              |

12 refusal reasons land on `422`. A client should expect a `422` to fail again on an unchanged request.

`credential_unavailable` means the caller has no access at the data system, and sutura does not read it as the
deployment instead. The fix is a grant at the data system. `address_outside_domains` means the caller's address is
outside a `domain_delegation` source's `address_domains`. A `403` with no `outcome` is `insufficient_scope`.

Other failures have one shape, `{"code", "status", "detail"}`. These codes are common: `unauthorized` (`401`),
`too_large` (`413`, the request body), `host_not_allowed` (`403`), `method_not_allowed` (`405`, with an `Allow` header listing the route's methods), `unavailable` and `identity_unavailable` (`503`),
`rate_limited` (`429`), `at_capacity` (`503` with `Retry-After`), `no_randomness` (`503`: the host gave no
randomness for the id that labels the request's jobs, so nothing ran), and `identity_not_linked` (`403`: the caller
has not linked the account that a source runs them as at the identity provider). A request that waits longer than `server.request_timeout_seconds` gets
`408`. A body with a key that the question does not declare, such as `sql`, gets `400` and the name of the key. A
`500` has no detail.

## Capacity

| Setting                                                 | Default                        | Meaning                                                                                                   |
| ------------------------------------------------------- | ------------------------------ | --------------------------------------------------------------------------------------------------------- |
| `runtime.max_concurrent_queries`                        | `8`                            | Questions that run at the same time. At most 512                                                          |
| `runtime.admission_timeout_seconds`                     | `5`                            | How long a question waits for a slot before `503 at_capacity`. At most 300                                |
| `runtime.engine_worker_threads`                         | as many as the machine reports | The width of the in-process engine. At most 256. Set it in a container with a CPU quota                   |
| `runtime.working_set_max_bytes`                         | `1073741824`                   | The bytes that the engine may reserve at once. sutura refuses to start above the memory that it can reach |
| `rate_limit.enabled`                                    | on in production, else off     | The request limiter                                                                                       |
| `rate_limit.probe_per_second`, `rate_limit.probe_burst` | `2`, `5`                       | Liveness, protected-resource metadata and the interface description                                       |
| `rate_limit.api_per_second`, `rate_limit.api_burst`     | `10`, `20`                     | The versioned API                                                                                         |
| `rate_limit.client_address`                             | `peer`                         | `peer` or `forwarded`: what a bucket counts. Behind an ingress, `peer` is one bucket for every caller     |
| `rate_limit.trusted_proxies`                            | none                           | The hops whose `X-Forwarded-For` sutura believes. `forwarded` with none is refused at start               |

`server.request_timeout_seconds`, less a one-second margin, is also the deadline that each data system adapter
receives. One concurrency bound covers `/v1` and the agent surface together.

## TLS

Usually an ingress or a sidecar ends TLS. `security.tls_termination` states where TLS ends, and so which hop carries the
bearer token in clear text:

| Value        | What ends TLS                    | The clear-text hop                      |
| ------------ | -------------------------------- | --------------------------------------- |
| `none`       | nothing                          | The whole path. Use it on loopback only |
| `sidecar`    | a proxy in the pod               | Loopback inside the pod                 |
| `ingress`    | an ingress controller or gateway | The pod network                         |
| `in-process` | this process                     | None                                    |

For `in-process`, set both `server.tls_certificate` and `server.tls_key` to PEM files:

```yaml
security:
  tls_termination: "in-process"
server:
  tls_certificate: "/tls/chain.pem"
  tls_key: "/tls/key.pem"
```

sutura checks the pair before it binds the socket and never falls back to plain text. It reads both files again every
30 seconds. When the bytes change and the new pair is valid, new handshakes use it and open connections stay open.
An invalid pair is logged at `error` and ignored. Let a certificate manager renew the files. sutura has no ACME client.

`server.tls_node_authority` (a PEM bundle path) makes the listener ask each client for a certificate. A client that
presents one the bundle's authority did not sign fails the handshake. A client that presents none is served, but not on
the node routes below. The bundle is read once at startup; replacing it needs a restart. Setting it without the pair is
a startup refusal.

`server.nodes` plans a federated combine across nodes. It needs a binary built with `--features distributed`, which every release is; any
other build refuses the key at startup rather than combining on one node.

```yaml
server:
  tls_certificate: "/tls/node.pem"
  tls_key: "/tls/node-key.pem"
  tls_node_authority: "/tls/nodes-ca.pem"
  nodes:
    own: "https://node-a.example.com:8443"
    others:
      - url: "https://node-b.example.com:8443"
        role: "worker"
      - url: "https://node-c.example.com:8443"
        role: "reading-worker"
        sources: ["warehouse"]
    across_above_bytes: 268435456
    wait_for_workers_seconds: 10
    address_family: "auto"
```

`own` is this node's address as the others reach it. Every address is an https URL, and the key is refused without
`server.tls_node_authority`. The pair is this node's identity twice: the listener presents it, and so does every link
this node dials, so the certificate must be signed by the node authority and carry the names in the addresses. Each
node serves its worker on the same listener, to clients whose certificate the authority signed.

`own`'s port may be the literal `0`, the same shorthand `server.port: 0` already is for the listener itself: the
process resolves it to the port it actually bound, before planning across the declared nodes - which avoids a port
picked in advance only for a node no peer dials (see the Limit below; a dialed node's peers still have to be told
the real port, restart or not). Any other port, including the scheme's default when none is written, is read exactly
as declared. Only the port is substituted: `own`'s host is read exactly as written and never replaced by whatever
host the listener happened to bind to, even when the two differ.

**Trade-off:** resolving `own: 0` needs a real port before the combiner above runs, so for this case alone the
listener is bound synchronously at the very start of boot, before every later startup refusal - node identity,
telemetry, the outbound anchor set, an adapter. The socket is in `LISTEN` (a handshake completes into its backlog,
a probe sees "up") for the span of boot that follows, even though one of those later refusals can still fail it. A
deployment whose `own` names a real port, including the scheme's default, keeps the original late bind instead -
this exposure is only the price of asking the process to resolve its own address.

**Limit:** resolving `own: 0` is this node naming itself correctly, not telling a peer what that port turned out to
be. A peer under `others` must still name this node's real, actually-bound port in its own `others` entry that
dials back here - `own: 0` only fits a node no peer ever dials (one with no reader, or the planning root of a
deployment where every link runs the other way), never a reading worker another node reaches.

Each peer under `others` names its `role` (`worker` or `reading-worker`, never `serving`) and, for a `reading-worker`,
the source aliases it reads - a `worker` naming any is refused, and a `reading-worker` naming none is. Every address is
a bare origin, or one with a `#<ip>` fragment naming the address to dial it at: a path, query, userinfo or any other
fragment is refused. Two peers naming the same origin, or a peer naming this
node's own `own` address, is refused. A `reading-worker`'s source alias that this deployment's own `sources:` does not
declare is refused too, once the posture check runs. So is a `reading-worker` peer reading a declared source on a
deployment with no `security.inbound`: a lookup leg read on a reading node is granted for a verified caller, and a
question with no verified caller is refused before such a source is asked anything. A lookup leg that names a payer is
not split, so it is read whole, as the deployment.

A lookup leg of a PostgreSQL source that `reading-worker` peers read is granted to them when the source estimates it
above `across_above_bytes` (or the working-set ceiling) and splits it into two or more partitions, at most one for each
declared reader. The same holds in a deployment whose sources are all PostgreSQL: two or more databases that sutura
joins. Each reader reads its partitions under the snapshot this node exported, and this node reads none of the leg's
rows. When no declared reader resolves, the question is refused with `503 source_unavailable` and the leg is not read
here. A question that reads one source has no lookup leg: it is sent to that source whole, as one statement, and is
never split.

The chart renders a `worker` peer for its worker pool and a `reading-worker` peer for each group in its `readingWorkers.groups`, with the source aliases the group reads.

A host in `others` is resolved when each question is planned, and each address it resolves to is one node. A pool of
workers behind one name, such as a headless Service, is then the workers it holds at that moment, each dialled at its
address and checked against the host, so every worker's certificate carries that host. A host that resolves to nothing
is no node, as an empty pool is, so a misspelled one is not refused.

`address_family` chooses which of a host's addresses are nodes. `auto`, the default, keeps one family per host: its IPv4
addresses when it has any, else its IPv6 ones, so a dual-stack pod is not two nodes. `ipv4` keeps only IPv4 addresses and
`ipv6` only IPv6 ones, and a host with none of that family is no node, like one that resolves to nothing. A peer written
as an IP address, or with a `#<ip>` fragment, of the other family than `ipv4` or `ipv6` is refused at startup; `own` is
not read. The setting is `SUTURA__SERVER__NODES__ADDRESS_FAMILY` in the environment. It chooses among the addresses the
resolver returns and does not make a node reachable over a family the network between the nodes does not carry.
The chart sets it from `workerPool.addressFamily`, left unset for `auto`.

A question that reads one data system never goes across. One that reads several goes across at once when its legs hold
more than `across_above_bytes`, or more than its working-set ceiling when the key is unset. Otherwise this node combines
it, and goes across only when that combine runs out of its ceiling. `0` is refused.

`wait_for_workers_seconds` lets a question that goes across wait for the other nodes it wants: one for each
`across_above_bytes` (or ceiling) that its legs hold beyond this node's share, and at least one. While fewer resolve, it
resolves again every 200 ms until the wait ends, then plans across those that did. It is refused with
`503 workers_not_ready` only when none did. Unset, a question plans across whatever resolves at once. `0` is refused,
and so is a wait that is not below `server.request_timeout_seconds`.

A stage another node cannot hold in its own working set is refused there, and the question is refused with
`resources_exhausted`. A node the question was planned onto that cannot be reached while it runs fails the question, which
is refused with `503 node_lost`. Asked again, it is planned across the nodes there then, and a node that has restarted
since is dialled again.

Limits: no link is probed, so a node that vanished after a reply without closing its connection is not noticed until a
question fails on it, and a call already holding a forgotten link still uses it. The pair and the authority are read once
at startup for links, so a renewed certificate reaches them after a restart. A link carries a task grant per question: a node runs a task only for a question installed there under a key the call's grant verifies, but any node of the same authority may install a question of its own. The leg size
is Arrow's in-memory measure, which counts a buffer two arrays share twice, so it errs towards going across. A combine
that ran out on this node is started again across, and the work it did here is lost. A waiting question holds its
`runtime.max_concurrent_queries` slot. Only an empty pool is refused, so a retry is truthful: a pool already at its
largest plans across what it has, and a question too large for it is refused for its working set. A resolved address
counts as a worker, so a host that also names a serving node counts that node. A node is read as lost only when its link
reports itself unavailable: a connection refused, reset or timed out. Any other failure of a link, and the same failure
relayed by another node, is an internal error.
Whether a failed TLS handshake reads as lost is not measured. Nothing re-plans a question onto the nodes that remain, and
a node lost while it streams an answer is not measured, only one that nothing listens on.

`security.outbound.transport_anchors` (a PEM bundle path, or `system`) sets the trust anchors for the DataHub,
OpenMetadata, Foundry and Entropy readers. These are re-read on the same interval. The old material stays in use when a new one does not load.

### A worker node

`server.role: worker` runs a node that holds no data. It opens no catalog and no source, and does not read
`server.nodes`. It serves `/health`, `/metrics` behind its token, and the worker transport to clients whose certificate
the node authority signed. `/v1`, `/mcp`, Flight and the documentation answer `404`. It needs a binary built with
`--features distributed`, which every release is; any other build refuses the role at startup.

```yaml
server:
  role: "worker"
  tls_certificate: "/tls/node.pem"
  tls_key: "/tls/node-key.pem"
  tls_node_authority: "/tls/nodes-ca.pem"
security:
  tls_termination: "in-process"
```

A combining worker needs neither `security.access_token` nor `security.inbound`. In
production or off-host it still needs `security.metrics_token` and `rate_limit.enabled`.

`server.role: reading-worker` is the worker that reads a granted leg's partitions. It is configured as above, and it
declares the sources it reads and a catalog in a file or a variable, so it needs `security.identity` like any node with
a source. At startup it opens its catalog and each source the catalog reads that its own `sources:` declares. A source
the catalog reads and `sources:` does not declare is not opened and needs no credential there. Before it reads a
partition, it certifies the leg against its own catalog. It refuses a leg that its catalog defines differently, or a
leg of a source it did not open. It also checks that the grant's verifier is admitted by that source. Declare matching
`security.inbound` verifier definitions on serving and reading nodes, and list their ids in each source's `admitted_by`
when more than one verifier is declared. A single declared verifier is admitted by default. These declarations do not
open a human listener on a reading worker; the worker trusts the authenticated granting node's verifier attestation.
It reads as its own declared service user for the source. The chart's worker pool
runs `worker`, and each of its `readingWorkers.groups` runs `reading-worker`.

Limit: a catalog counts only when a file or a variable declares it. Reading workers read PostgreSQL and Oracle partitions as their configured service user, and BigQuery partitions
with the forwarded caller token at a declared pool. ClickHouse has no reading arm yet. The catalog and the sources
are read once, at startup.
`server.nodes` and `tools.run_sql` are accepted and unused. `/metrics` reports the transport series
alone. The worker carries the limits of the node links above.

#### What the across-nodes acceptance shows

`.github/workflows/tpch-across-nodes.yml` starts four machines over TPC-H at scale factor 10: a serving node, two
reading workers and PostgreSQL. It asks each listed question of one node that holds the whole star, of the federated
catalog on one node, and of the serving node with its two reading workers. A listed question must answer on the reading
workers with the rows of the one-node answer, in the same order. PostgreSQL's statement log must show the reading
workers, and not the serving node, reading each split leg's ranges.

Limit: it covers the lookup legs of one PostgreSQL source at one scale factor. The fact leg is read whole on the
serving node. Every node reads PostgreSQL as one role and nobody signs in, so it says nothing about who reads. The
one-node answer and the serving node share the semantic compiler, so a defect in their shared plan agrees with
itself. A `part` table of exactly two streams' rows has no slack, so a question over its unfiltered leg may be refused
`result_too_large`. A question over the 10,000-row answer cap is not asked. It measures no load and no read speed. It is
advisory: it runs on dispatch and on a change to the code that it names, never on a schedule.

## A published container port

A published port (`docker run -p`, or a `ports:` entry in a compose file) lets callers reach the container from outside it.
Inside the container, loopback is the container, so the bind is `server.host: "0.0.0.0"`. sutura sees a bind that other
hosts can reach. It does not see where the port is published, so it applies the [off-host](#start-up-refusals) rules.
There is no setting that names a published port.

| Setting                                       | Value                                                                      |
| --------------------------------------------- | -------------------------------------------------------------------------- |
| `server.host`                                 | `0.0.0.0`                                                                  |
| `security.access_token` or `security.inbound` | One of them ([Who is asking](#who-is-asking))                              |
| `security.metrics_token`                      | A value that differs from the access token                                 |
| `rate_limit.enabled`                          | `true`. It is the default in production                                    |
| `security.tls_termination`                    | The value that is true for the deployment ([TLS](#tls)). `none` is refused |

A port-forward to the loopback of a host has no value of its own: no value of `security.tls_termination` states it.
For callers on the same machine and nothing else, publish no port. Use `--network host` and the loopback bind, as in
[Run it](#run-it).

## The log

`telemetry.format` is `bunyan` (one JSON object per line) or `pretty`. `json` and `human` are accepted spellings of the
same two. The default is `bunyan` in production and `pretty` elsewhere. `telemetry.service_name` (default `sutura`) is
the `name` field of each bunyan record. `telemetry.filter` is `info` by default, and `RUST_LOG` overrides it. The log
goes to standard output.

```yaml
telemetry:
  format: bunyan
```

Audit records (`answered` and `refused`, and `raw_answered` and `raw_refused` for raw SQL) use the same stream and format.
A question or a raw SQL call that fails, for example because the data system does not answer, writes `failed` or
`raw_failed`, with the kind of failure in `failure`. The cause stays on the error line of the request.
The start-up line shows `log_format` and whether the configuration set it.

## Stop

`SIGTERM` or an interrupt drains the open connections and the running questions, and logs why the process stopped.
`runtime.shutdown_grace_seconds` (default `15`, above 0 and at most 300) is the budget for the whole stop. A question
that still runs when the budget ends is left running, and the process exits. Keep the budget below the kill timer of
the orchestrator.
