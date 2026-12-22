---
title: Datahub graceful load
description: A DataHub catalog drops one unusable element rather than refusing the whole bundle, by default.
---

# Datahub graceful load

Status: **accepted**.

By default, `sutura-catalog-datahub` now drops one unusable element - a column, a description, a
relationship, a metric, a dimension, a duplicate model name, a relationship or metric naming a
model that was itself dropped - and keeps loading the rest of the bundle, rather than refusing
the whole load (`github.com/telekom/sutura#2138` part a). `catalogs.<name>.strict: true` restores
the hard-refusal behaviour, for an operator who wants it back. `strict` defaults to `false`.

`strict: true` is not a byte-for-byte replay of the refusals the pre-#2138 code made: it also
refuses elements that code accepted silently, because the only way to express "treat every one of
these as a hard error" is to refuse them under the same policy as everything else `strict` covers.
`fields: []` is the clearest example - the pre-#2138 reader let an empty field list through, while
`strict: true` now refuses it by the same [`SkipReason::NoFields`](../../crates/sutura-catalog-datahub/src/report.rs)
name non-strict mode counts instead of dropping.

This amends every per-element refusal `docs/adr/0016-what-datahub-can-carry.md` and its own
amendments describe as the adapter's behaviour - an unusable column, an unusable description, an
unmapped platform, a duplicate model name, a dangling relationship endpoint, a relationship naming
more than one column per side, an unmapped cardinality, a metric with no metric info or no
dialects, an unusable dimension - none of those is a hard refusal any longer by default. 0016
itself is not superseded: the capability model it documents (what a `dataset`, `semanticModel` or
`metric` entity can carry, the `sutura` structured-property transport, the HTTP `AspectReader`'s
wire shapes) is unchanged by this decision. Only the *consequence* of an element not fitting that
model changes - from "refuse the load" to "drop the element, count it, keep going" - and `strict`
is the knob back to 0016's original consequence.

Every dropped element is a typed [`SkipReason`](../../crates/sutura-catalog-datahub/src/report.rs)
variant, not a string: `NoFields`, `NoSchema`, `UnmappedPlatform`, `InvalidTablePath`, `InvalidModelName`,
`DuplicateModel`, `InvalidColumn`, `InvalidColumnDescription`, `InvalidDescription`,
`InvalidPrimaryKey`, `InvalidRelationship`, `InvalidMetric`, `InconsistentMetric`, `InvalidDimension`,
`InvalidMetricDescription`, `MalformedEntity`, `DanglingRelationshipEndpoint`,
`RelationshipDroppedModel`, `MetricDroppedModel`, `RelationshipOutOfScopeModel`,
`MetricOutOfScopeModel`. Each carries a stable `code()` for counting and a human `Display`
message; neither is a surface a caller matches string content against.

**A relationship or metric naming a model that collided (and so was itself dropped) cascades
rather than failing the whole load.** `RelationshipDroppedModel`/`MetricDroppedModel` are their own
`SkipReason` variants, distinct from a relationship or metric naming a model no dataset ever
offered at all. That case refused the load even in non-strict mode, as a content defect; the
amendment of 2026-12-22 below, by order of the owner, leaves such a metric or relationship out instead. A model
name collision itself drops every colliding dataset, not just the second one seen - "first wins"
would silently serve a definition nobody chose over another nobody chose either.

**The same cascade covers a model a scope filter excludes** (`catalogs[].environments`,
`exclude_environments`, `urn_prefixes`, `exclude_urn_prefixes` - `github.com/telekom/sutura#2138`
part c). A dataset failing a declared filter is never offered as a model candidate, in either
mode; a relationship or metric that still names that model is dropped and recorded as
`RelationshipOutOfScopeModel`/`MetricOutOfScopeModel` rather than the collision-only
`RelationshipDroppedModel`/`MetricDroppedModel`, so a report reader can tell "excluded on purpose"
from "lost to a collision or an unusable field" apart.

**Storage and logging are bounded per reason, not by one flat queue
(`github.com/telekom/sutura#2152` part b).** `LoadReport` keeps an exact `total` and a per-`code`
count as plain numbers, but retains the `Skip` detail itself - entity, platform, element path,
label - for at most the catalog's `offenders_per_reason` examples (default `OFFENDERS_PER_REASON`,
5; 1 to 100 when declared) *per distinct reason code*, so a reason
with few offenders (two `duplicate_model`) is never crowded out of the retained examples by a
reason with many (454 `invalid_column`) the way a single shared, encounter-order queue would. The
report's retained examples are therefore at most the catalog's `offenders_per_reason` times
`REPORTED_SKIP_REASON_COUNT` (115 by default, 2,300 at 100), still a bounded number of examples for
the life of the catalog (`DataHubCatalog::last_report`) regardless of how dirty the source is. A fresh load logs one `tracing::warn!` summary with offender lines rendered GROUPED by
reason - every reason that occurred gets its own retained examples named, with a trailing `"+N
more <reason>"` marker per reason whose count exceeds what was retained, rather than one marker for
the whole list. A refresh logs only the exact per-reason *count deltas* against the previous load -
what newly broke, what cleared - not a second full dump; the `new`/`changed`/`cleared` example
lines underneath that are best-effort, drawn only from each load's retained examples, because
retention itself is bounded. The same per-reason bound, rather than a shared flat one, is what
`sutura_domain::pinned::CatalogLoadStatus::merge` now applies when folding more than one catalog's
status together (`MERGED_OFFENDER_LIMIT_PER_REASON`, or the largest declared limit when that is
higher), and what the CLI's `catalog-status` and the
HTTP `GET /catalog/status/detail` renderers both group their offender output by before display -
the previous single flat bound existed at every one of these four places independently, and each
had to be fixed on its own.

Limits: `strict` is a per-catalog key, not per-element - a deployment cannot ask for one dataset to
hard-refuse while another is graceful. The bounded example lists mean a status surface reading
`last_report` back can name at most the catalog's `offenders_per_reason` offenders per occurred reason, set
accurately described by the exact counts; which specific elements are outside that bound is not
reconstructable from the report alone, only that there were more. `strict: true` and non-strict
mode share one assembly path -
`read_with_skips` runs either way, and `strict` decides only whether a collected skip becomes a
report entry or an early `Err`. That shared path is what keeps the two modes from being
independently maintained error handling that could silently diverge over time; it is not a proof
that they never will - a future change to one branch of `strict` without the other is still a
review-time risk, not one this structure rules out mechanically.

## Amendment, 2026-12-22: a metric that cannot be built is dropped

The consistency check also refuses a metric over its own declaration: a measure, filter, time or
dimension column its model does not declare, no grain, a dimension reached through a relationship
that does not start at the metric's model, a join that may duplicate rows or a chain that does not
join up, a dimension reached through a relationship the catalog does not have, an empty value
allowlist or one of more than 64 values, and a cross-model ratio with an anchor or a term that has
no value over no rows or cannot be re-aggregated. Those refused the whole load
(`github.com/telekom/sutura#2311`).

By default such a metric is now dropped and counted as `InconsistentMetric`, the element naming the
column or dimension, or `metric` where the cause names neither (no grain, an anchor on a cross-model
ratio, a ratio term's aggregate), and the rest loads. The report records the element, not which cause
refused the metric. `strict: true` still refuses on the first of them, naming it. A name or
label collision between metrics was already dropped this way; the loop in `settle.rs` now absorbs
these causes as well.

What still refuses the load: a metric naming a model the catalog does not declare (its own, or a
ratio term's), as the decision above keeps, and every cause raised for a model or a relationship.
`SharedCalendarNotReachable` refuses too, because one cause covers both a calendar model the catalog
does not declare and a missing relationship.

A dimension that names a relationship the catalog does not have is `UnknownRelationship`. The check
raises it only for one metric's dimension, whether the relationship was never declared, the reader
dropped it, or the load dropped it because its model was dropped or scoped out, so it drops that
metric like the causes above. It was a refusal until this amendment.

A DataHub document cannot declare a shared calendar, so no load reaches any of the four
shared-calendar causes. Three of them drop the metric they name, and only a direct test of `absorb`
covers them. `SharedCalendarNotReachable` stays a refusal.

Each dropped metric spends one of the 32 assemblies, so a load with 32 such metrics is refused as
`Reassembly`.

## Second amendment, 2026-12-22: one inconsistent record does not refuse the load

The owner's order: a load never stops loading the rest of the catalog. A record the consistency
check refuses is logged and counted, and the good ones are served. This reverses the decision above
that a metric or relationship naming a model no dataset offered refuses the load, and it replaces
three statements of the previous amendment: what still refuses the load, that
`SharedCalendarNotReachable` stays a refusal, and the bound of 32 assemblies
(`github.com/telekom/sutura#2311`).

The order covers the consistency check only. The reader still refuses the read, in both modes, for
a transport, authentication or error-status failure, for the shared read deadline, for one entity
whose page is over `max_response_bytes` at a page size of one, for a paging refusal (among them more
than 100,000 entities of one type), for a page that is not JSON, and for a page whose envelope is
not the shape the reader expects (no `entities` array, or a `scrollId` that is neither text nor
null).

**What is left out.** By default the consistency check's refusal leaves out the one record it names,
and the load is assembled again without it:

- a metric on a model no dataset offers (`UnknownModel`), or with a ratio term on one that no dataset
  offers or that was dropped (`UnknownTermModel`): counted as `InconsistentMetric`, the element
  naming that model;
- a relationship with a model at either end no dataset offers, with a join column its model lacks, or
  to a files-source model: counted as `InvalidRelationship`, the element naming the model or the
  column;
- two relationships sharing a name: counted as `InvalidRelationship`, the element `relationship`. Every
  relationship of that name is left out, as a model or metric collision leaves out every twin.

A metric whose dimension reaches a relationship left out is refused as `UnknownRelationship` in a
later round, one metric per round, and left out as well. `strict: true` is unchanged: it assembles once and refuses on the
first cause, naming it.

The code also leaves out a metric for `SharedCalendarNotReachable` (element: the calendar model) and
a relationship for a contradicted comparison (element: `relationship`). A DataHub document declares
neither a shared calendar nor a comparison, so no load reaches them and only a direct test of
`absorb` covers them.

**Logging.** The skips this change adds name the parsed model, column, dimension or label as their
element, or the word `relationship` or `metric` where the cause names none. A skip the converter
already produced can carry the raw column text that failed to parse as its element. At startup the load logs one warning for each retained skip, at most
five for each reason, then one summary line with the exact count of each reason, and skips past five
of one reason are counted, not logged by name (`LoadReport::log_startup`). A refresh logs only what
changed from the previous load (`LoadReport::log_refresh`).

**The bound.** Each round that continues leaves out a name it had not left out, and a name is a
metric or a relationship of the snapshot. So a load takes at most one assembly more than the snapshot
holds metrics and relationships, and that is the bound, in place of 32. A round past it is
`DataHubError::Reassembly`, a guard against a loop that does not end. A load that has left out every
metric and relationship it holds can still be refused, by a cause that names no record (a byte cap
over models alone); that is `Inconsistent`, not `Reassembly`. No cell covers `Reassembly`.

**The cost.** Each record left out costs one assembly of the whole catalog: every dataset,
relationship and metric is converted again and the check runs again. A catalog with `n` records left out
costs at most `n + 1` assemblies, so the work grows as `n` times the size of the catalog. The
loop is iterative, so `n` does not deepen the stack. Measured once, in a debug build on one machine,
for metrics on a model no dataset offers: 100 beside one sound metric took 57 ms, 400 took 854 ms and
1600 took 13.8 s; 400 beside 400 sound metrics took 1.7 s and 800 beside 800 took 6.8 s. A release
build was not measured.

The reader's entity bound caps the metrics: 100,000 `metric` entities, one metric each.
It does not cap the relationships. The reader keeps every element of the `relationships` array of
each `semanticModel` entity, and the bound counts entities, not elements. So the rounds are bounded
by the bytes per entity (`max_response_bytes`) and by what one read transfers within the deadline.
`DefinitionsTooLarge` does not cap defective records either, because it runs after every
consistency check and counts the kept records only. Each round converts the whole snapshot again.
The read deadline does not bound assembly time. A refresh assembles on a blocking thread, and the
bundle served before it keeps serving until it finishes. The first load runs before the server
serves.

**The one refusal left.** `DefinitionsTooLarge` is a byte cap over the whole set of definitions
(`max_definitions_bytes`). No choice of records to leave out until it fits can be made fairly, and
choosing one would be a policy the owner has not given, so a catalog over the cap is refused in both
modes. Five other causes never reach the loop. `DuplicateModel`: `convert_model` skips every dataset of
a colliding name first. `UnknownPrimaryKeyColumn`: only `Model::with_primary_key` raises it.
`DuplicateDimension`, `TwoDimensionsOneLabel` and `MetricShadowsTimeBucket`: only `Metric::new`
raises them, and `convert_metric` already skips on it.

**Not covered.** The planner finds some relationships by search, not by name (`resolve.rs` and
`plan/federated.rs` in `sutura-semantic`), so a plan could resolve differently once a defective
relationship is left out. No cell covers it.

## Third amendment, 2026-12-22: a dataset with no schema aspect is `no_schema`

A `dataset` entity with no `schemaMetadata` aspect is counted as `no_schema`, not `malformed_entity`.
Nothing in such an entity is malformed: it holds no columns. A `schemaMetadata` aspect that is
present with the wrong shape is still `malformed_entity`. `strict: true` refuses both exactly as
before. The reason code is new on the wire. A `no_schema` skip names the element
`schemaMetadata.value.fields`, a path inside the absent aspect, because the strict refusal and the
skip use one element string.
