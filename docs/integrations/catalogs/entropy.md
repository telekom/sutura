---
title: Entropy Data (experimental)
description: Experimental. Read marketplace products and contracts as queryable catalog definitions.
---

# Entropy Data (experimental)

!!! warning "Experimental"

    This catalog is verified against a loopback fixture, a disposable Entropy Community Edition
    marketplace over plain loopback HTTP, and, by hand and once, a hosted test instance: API-key and
    OAuth client-credentials sign-in over TLS, a catalog of about a hundred products, search and
    certified-metric queries. No CI job has run it against a hosted instance, and the hosted run
    was small. Release builds do not include it:
    build `sutura-cli` with `--features entropy`. Its configuration and behaviour can change
    without notice until a CI venue verifies it against a hosted instance.

Build with the optional `entropy` feature to read an Entropy Data marketplace.
Entropy Data Open Data Product Standard (ODPS v1) output ports may refer to an Open Data Contract Standard (ODCS v3) contract. The reader loads product details, referenced contracts, and the paged contract index. It accepts ODCS v3 contracts and ODPS v1 products. A matching source binding supplies the warehouse for each product-linked schema. Bindings are optional: schemas with no server or no matching binding remain visible as metadata-only models. Contracts that no product references are also visible as metadata-only models; their server declarations never create a source binding.

Discovery reads marketplace metadata only. It does not connect to a bound warehouse; warehouse access begins when a query runs.

```yaml
catalogs:
  - name: marketplace
    kind: entropy
    version: published-1
    endpoint: https://marketplace.example.com
    api_key_file: /run/secrets/marketplace-reader
    audience: open
    metric_property: sutura_metrics
    bindings:
      - match:
          type: postgres
          host: warehouse.example.com
          database: analytics
        source: warehouse
```

Declare the referenced source under `sources:`. A PostgreSQL binding must match the database configured on that source. BigQuery uses the server project and dataset. DuckDB uses an unqualified table on the attached file. A bad item never refuses the load: it is skipped, logged and counted, and it gets no query route. A port whose server conflicts with its contract's, names no type, does not pick one of several contract servers, or matches more than one binding yields no model, relationship or metric: it is dropped, never bound on a guess and never demoted to metadata only. A contract that several ports reach is one claim when they all resolve it to the same binding and server; when they resolve it differently every such port is dropped (`ambiguous_binding`). Metadata-only models cannot be queried, and only a contract with no server or no matching binding becomes one; relationships and certified metrics that depend on them are omitted. A schema, relationship or certified metric that is malformed is skipped on its own and the contract's other items stay. The catalog load status counts these skips and omitted definitions, one count per reason code, and keeps up to 5 offenders per reason (product or contract id, port or schema name) behind the same grant as DataHub's. The log carries the same offenders and one summary line with the counts. The only remote text either carries is a product, contract, port, schema, metric, namespace or concept identifier or name, at most 128 bytes with no control, format or bidirectional character; anything else shows as `(unnamed)`. This status describes dropped or unusable definitions: a retained standalone metadata model is successful discovery output and does not increase its count. A model name that more than one contract schema claims is served to none of them, whatever the product order (`duplicate_model`, once per served-or-standalone dropped claimant); a contract a port reaches but the load drops still claims its model names and its certified metric names, so no other claimant can take its model names; a certified metric name declared by more than one reached contract, or by one with no query route, is served by none of them and is not open to a semantic-model metric either (`contested_metric`); a standalone contract yields its name to a routed one (`duplicate_unreferenced_model`). The marketplace credential limits the contract index entries sutura can discover; the catalog audience limits which discovered models callers can see. An `entropy` catalog can be combined with catalogs of other kinds; a model-name collision resolves by the configured `precedence`, as for any mixed deployment.

To use OAuth client credentials, replace `api_key_file` with an `oidc` block containing `token_endpoint`, `client_id` and `client_secret_file`. Set `scope` only if the issuer requires it. Both modes use the deployment identity to read metadata. The catalog audience controls visibility in sutura, and each warehouse controls access to its data.

## Certified metrics

Set the named ODCS custom property to an array of entries. Each entry supplies the metric name and the same certified definition format that sutura reads from DataHub. For example:

```json
[
  {
    "name": "revenue",
    "definition": {
      "model": "orders",
      "measure": {"simple": {"aggregate": "sum", "column": "amount"}},
      "time_column": "order_date",
      "grains": ["month"]
    }
  }
]
```

A dimension entry takes an optional `answer_label`, with one meaning in every catalog that reads this format. A caller still groups by the dimension's name and the answer column carries the label, so a dimension named `period` loads when it declares another label. The label has the grammar of a metric's label (see [Answer label](#answer-label)), and its skip codes differ. A label that is not text, is not an identifier or folds to `period` skips the metric (`invalid_metric`). A dimension whose label (its name when it has none) folds to `period`, spells its own metric's name or spells a table the metric reads skips the metric (`inconsistent_metric`). Two metrics that give one dimension name different labels are both skipped (`inconsistent_metric`), so a label can remove another author's metric. A disagreement between metrics of two combined catalogs refuses startup (`CompositionError::Definitions`), and on a refresh the bundle already served is kept. `null` counts as no label.

Set `physicalName` on a schema or column when the warehouse name differs from the contract name. A schema-level foreign key within one contract can become a many-to-one join when its target column is unique or is the whole primary key. Composite and property-level relationships, and keys without a unique target, are skipped and counted (`invalid_relationship`).

A read pages the product list and the contract list, and a list entry that is a whole document (it names its kind, its version and, for a product, its output ports) stands in for its own document, so a catalog needs one request per list page. Only a bare or cut-down entry is fetched by id, one request each, one after another. A hosted instance answered each by-id request in about a quarter of a second, so a catalog of about a hundred products whose list entries are all bare took about 25 seconds and can pass the default read deadline when a proxy adds latency. Set `deadline_seconds` on the catalog entry to a value that fits the marketplace, and expect a catalog of a thousand products to need minutes. A product or contract that is legacy, unsupported or mis-identified is skipped and counted, not refused. A product list entry that does not parse is skipped (`invalid_product`) and its id still counts toward a repeated-id refusal. A contract list entry that does not parse (`invalid_contract`) is skipped when no product links it; when a product does, the contract is fetched by id, and the read is refused if that document does not parse either. A contract list entry with no `schema` key is fetched by id too, which only matters for a contract a product links, because a standalone contract is read from the list. The read refuses on a failed sign-in, an unreachable host, a non-success answer on a list or detail endpoint, a body over the byte budget, the deadline, a repeated product in the list, a list that is not an array, or an empty page that advertises another. An agent identity that signs in with OAuth cannot read semantic models or concepts: the marketplace answers 403, so leave `semantic_models` and `semantic_concepts` off for it.

The adapter searches the loaded snapshot. The deadline covers the marketplace scan, and the response byte cap covers the combined product index, details, contract and semantic-model list bodies and, with `semantic_concepts`, the namespace and concept list bodies. Runtime query identity and spending policy come from each source's configuration.

## Ossie semantic models

Set `semantic_models: true` on the catalog entry to also read the marketplace's Apache Ossie semantic models (`GET /api/insights/semantic-models`) as certified metrics. The key must be able to read them: it is off by default so a key without access keeps loading, and when on, a non-success answer refuses the load.

```yaml
catalogs:
  - name: marketplace
    kind: entropy
    semantic_models: true
    # ...
```

A metric is read only when its `OSSIE_SQL_2026` expression is one aggregate over one dataset field: `SUM`, `AVG`, `MIN`, `MAX`, `COUNT`, `COUNT_DISTINCT(ds.field)` or `COUNT(DISTINCT ds.field)`. Its vendor extension must name a time field in `time[0]` on the same dataset, because a certified metric needs a time column. `grains` in that extension picks the grains; without it every calendar grain (day to year) is offered. Dataset fields other than the aggregated and time columns are not exposed as dimensions.

A dataset resolves to a loaded model by its `data_contract` and `schema`. Each field read must be exactly one column of that schema, written as its physical name (`physicalName`, else the name). Anything else is refused and counted in the catalog load status, one count per reason: nested calls, arithmetic, filters, `*`, a missing time field, an unknown dataset or field, a field name a dataset declares twice (`ossie_metric_repeated_field`), or a field that is an expression. A model with any dataset that does not resolve to a loaded, bound model is skipped whole and counted, which is how the marketplace's own built-in analytics model is handled. A metric name that a contract metric already uses is skipped and the contract metric wins; a name two semantic models both define is skipped for both (`ossie_metric_collision`). A malformed semantic model is skipped and counted (`ossie_document`). A semantic-model list that advertises a next page, which the reader does not follow, refuses the load.

The free-text `formula` on a native concept is metadata only. sutura does not read it and no metric is built from it.

### Answer label

The vendor extension may also hold `answer_label`. A caller still asks for the metric by its name. The
answer column carries the label. The label is an identifier: ASCII, at most 63 bytes, no leading digit,
and not `period` in any letter case, which is the label of the time-bucket column. A metric named
`period` loads only when it declares a label:

```json
{
  "name": "period",
  "expression": {
    "dialects": [{"dialect": "OSSIE_SQL_2026", "expression": "SUM(subscriptions.mrr_cents)"}]
  },
  "custom_extensions": [
    {
      "vendor_name": "ENTROPY_DATA",
      "data": "{\"time\": [\"subscriptions.month\"], \"answer_label\": \"period_value\"}"
    }
  ]
}
```

The loaded metric is `period` and its answer label is `period_value`. A metric named `period` with no
`answer_label` is skipped and counted as `ossie_metric_definition`.

A label that cannot be used skips metrics. It does not refuse the load, except as the last bullet says:

- A label that is text but not an identifier, or folds to `period`, is counted as
  `ossie_metric_answer_label`. A value that is not text is counted as `ossie_metric_extension`.
- A metric whose label spells the name or the label of a contract metric is skipped and the contract
  metric stays (`ossie_metric_collision`).
- Semantic-model metrics under labels that fold together are all skipped, and so is a metric whose
  label spells the name of another semantic-model metric. Each is counted as `ossie_metric_collision`.
  A metric with no label answers under its name. So when the other metric answers under a label that
  is not its own name, only the labelled metric is skipped. When it answers under its name, with no
  label or with a label that spells its name, both are skipped.
- A metric whose label spells the name of a table it reads is found only when the definitions are
  assembled, and is counted as `inconsistent_metric`. Each such metric spends one of the assemblies
  that [What a bad item does, and what still refuses](#what-a-bad-item-does-and-what-still-refuses)
  limits to 32. Past that the whole load is refused.

A metric's label is read from a semantic-model metric only. A contract metric's definition has no
such field at its top level, and an unknown field there skips the metric (`invalid_metric`). A
semantic-model metric has no dimensions. A dimension's label is read from a contract metric, as
[Certified metrics](#certified-metrics) says.

When catalogs are combined, precedence compares metric names only. A label that collides with a metric
of another catalog is not resolved by precedence. The combined definitions are assembled once more, and
a collision there refuses startup (`CompositionError::Definitions`). On a refresh the same collision
keeps the bundle already served.

No cell runs a labelled Entropy metric or dimension through a data system. The catalog cells check
the loaded label and the skips above. No cell covers a dimension label that spells a table, or two
dimensions of one metric under one label.

## Semantic concepts

Set `semantic_concepts: true` and `concept_link_base` on the catalog entry to also read the marketplace's native semantic concepts and show them as descriptive metadata on the models and fields they are linked to. It is off by default. The semantics API is **experimental** and may change, and it needs an organization-scoped key; when the option is on, a 403, a 404 or any other non-success answer refuses the load.

```yaml
catalogs:
  - name: marketplace
    kind: entropy
    semantic_concepts: true
    concept_link_base: https://marketplace.example.com/acme/semantics/
    # ...
```

`concept_link_base` is the marketplace's own concept link prefix, `https://<host>/<organization>/semantics/`. It is required when `semantic_concepts` is on and refused when it is off. It must be an `https` URL, or an `http` URL on a loopback IP address, with no credentials, query or fragment, and it must end in `/semantics/`.

What is read: `GET /api/semantics/experimental/namespaces`, then `GET /api/semantics/experimental/namespaces/{namespace}/concepts` for each namespace. Both go through the same bounded reader as every other read: same sign-in, deadline, response byte cap, no redirects, one origin. A next page, a body that is not a list, more than 256 namespaces and more than 20,000 concepts each refuse the load. A repeated namespace, a repeated concept ID in one namespace, an unsafe namespace and an invalid concept are skipped and counted; no copy of a repeated one resolves, and a concept is metadata only, so skipping one never widens access. Exactly 256 namespaces and exactly 20,000 concepts are read. An IRI that two concepts share does not refuse the load: it is counted as `ambiguous_concept_iri` and resolves neither concept, which stay reachable by namespace and ID.

A contract names a concept with an ODCS `authoritativeDefinitions` entry of type `semantics`. The link resolves only if its `url` starts with `concept_link_base` and the rest is `<namespace>/<concept id>`, or if it equals a listed concept's exact `iri`. The rest must be exactly two segments, each percent-decoded once and neither `.` nor `..`; a query, a fragment and one trailing slash are ignored. A link to another organisation or another host resolves nothing, even when it names a namespace and concept that exist here, because the concept it names is not this marketplace's. The base is compared as text, so a differently spelled equivalent URL, such as another host case, does not match. The link can sit at three levels:

- the **contract root**: describes every model of that contract;
- a **schema**: describes that model;
- a **property**: describes that field.

A link that names no listed concept is counted in the catalog load status as `unresolved_concept_link` and ignored, as are links past the first 8 on one level (`concept_link_over_cap`). A model's level is its schema's own links and its contract's root links together, schema links first, so root links are the ones that fall past the cap; a root link past it is counted once for each schema of the contract. A property is its own level. Text that a description refuses (control or invisible characters) is dropped and counted as `invalid_concept_text`. A tag or a glossary term is also screened with this adapter's own set of invisible characters, which is wider than a description's (it includes variation selectors and the Arabic letter mark, which a description accepts), and is dropped and counted the same way. A description with no room for its concept lines under the 4 KiB limit keeps only the contract's own prose, drops that level's concept lines whole and counts `concept_text_dropped`. Concept text also counts toward `max_definitions_bytes`: when it would push a model over the budget it is dropped for that model and counted as `concept_text_over_budget`, and the model loads without it. None of these refuses the load.

Limit: the budget check compares each model's serialized size with the budget left. When concept text on earlier models leaves a later model or certified metric no room, the whole load is built again without any concept text and counted once as `concept_text_over_budget`. A catalog that is over `max_definitions_bytes` even without concept text is still refused, as before.

Some limits drop text silently, without a count: a concept's tags past the first 16, a tag or glossary name over 64 bytes, a concept line past 1,024 bytes, and `ai_context` strings past the first 16 or nested deeper than 4 levels.

What a model and field get: the contract's own description stays first and is never replaced; one `Concept <name> (<kind>): <description>. Unit: ... Better when: ... Context: ...` line per concept follows it. Context is the string values of `ai_context`. The concept's tags become model tags, and its ID, name and business name become the model's glossary terms. On a model with no source binding, field links also set the field's tags and glossary terms; on a bound model a field gets the prose only. This text is searched by the same catalog search as every other description, so a query for "recurring revenue" finds the model linked to that concept.

Limits, stated plainly:

- A concept is metadata only. It never changes who can see a model, a query plan, or a result, and it never becomes a certified metric.
- Concept text is searchable. The load status counts dropped concept text and unresolved links, not the text. `GET /v1/catalog?model=<name>` returns a model's description, tags and glossary terms as `model_metadata`, after its metrics, for a model that is not metadata-only and that the caller may see. A caller with an audience grant sees none for a model with no audience of its own. `prompt.catalog_prose: omitted` withholds the description and terms. Tags are still served, because a tag is a label and not prose here; the agent surface's text rendering labels them as untrusted catalog prose, so an operator who wants concept tags withheld too has no setting for it. The text gets what the metrics leave of the listing's 128 KiB byte bound and is never cut short: text that does not fit is left out whole and flagged `model_metadata_omitted`. The `describe_catalog` tool on `/mcp` serves a model's text only with `prompt.list_physical_schema`; the HTTP listing serves it always.
- The free-text `formula` is never read, compiled or parsed, and is not searchable.
- A concept's `classification` is ignored. It does not change visibility; the catalog `audience` alone decides that.
- Search matches a concept's words only on models the caller can already see; a hidden model returns no hit and no count.
- The list endpoint is deprecated upstream in favour of the ontology export, and the whole API is experimental; a change there can refuse the load until this reader is updated.

## Served test

The served fixture uses a loopback fake by default and a local DuckDB file. To run it against a disposable marketplace, set both `SUTURA_ENTROPY_TEST_ENDPOINT` and `SUTURA_ENTROPY_TEST_KEY_FILE`; the named product and contract must already exist and be visible to that key. Set neither to use the loopback fixture. The loopback run proves the sutura reader and query path; only the provisioned run checks a live marketplace deployment.

## What a bad item does, and what still refuses

Skipped, logged and counted (`repeated_*`, `invalid_*`, `conflicting_server`, `ambiguous_binding`, `duplicate_model`, `metric_model` and the other codes in the load status): a port, schema, relationship, certified metric, product, contract, semantic model, namespace or concept that is wrong. The rest loads.

Still a refusal, because no trustworthy catalog is left: a failed sign-in or token, an unreachable host, a non-success answer on a list or detail endpoint, a body over the byte budget, the deadline, a next page on a list that is not paged, an empty page that advertises another, a repeated product in the list, a list or envelope that is not valid, entity caps (one cap bounds the linked and the standalone contracts together, and the same constant bounds the Ossie metrics compiled), the definitions budget, more than 32 assemblies (each assembly after the first drops the one metric or relationship the consistency check names, so a load with that many such causes is refused rather than re-assembled without bound; a metric name that one contract declares twice is dropped and counted as `contested_metric`, and does not spend assemblies), an invalid `concept_link_base` (a startup refusal), and an empty result: when every item is skipped and no model is left, the load is refused with no usable models.

Limits: a detail document of a listed product that is not valid JSON still refuses the read. The offender list is gated like DataHub's; only the counts belong to a counts-only surface. A contract that only a skipped product linked appears as a standalone metadata model with no query route. A consistency failure the final check cannot name as one metric or relationship still refuses the load.
