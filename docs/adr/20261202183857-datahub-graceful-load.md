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
variant, not a string: `NoFields`, `UnmappedPlatform`, `InvalidTablePath`, `InvalidModelName`,
`DuplicateModel`, `InvalidColumn`, `InvalidColumnDescription`, `InvalidDescription`,
`InvalidPrimaryKey`, `InvalidRelationship`, `InvalidMetric`, `InconsistentMetric`, `InvalidDimension`,
`InvalidMetricDescription`, `MalformedEntity`, `DanglingRelationshipEndpoint`,
`RelationshipDroppedModel`, `MetricDroppedModel`, `RelationshipOutOfScopeModel`,
`MetricOutOfScopeModel`. Each carries a stable `code()` for counting and a human `Display`
message; neither is a surface a caller matches string content against.

**A relationship or metric naming a model that collided (and so was itself dropped) cascades
rather than failing the whole load.** `RelationshipDroppedModel`/`MetricDroppedModel` are their own
`SkipReason` variants, distinct from a relationship or metric naming a model no dataset ever
offered at all - that case is a content defect (a typo, a genuinely unknown model) and still hard
refuses the load even in non-strict mode, because it is not a graceful-degradation case. A model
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
label - for at most `OFFENDERS_PER_REASON` (5) examples *per distinct reason code*, so a reason
with few offenders (two `duplicate_model`) is never crowded out of the retained examples by a
reason with many (454 `invalid_column`) the way a single shared, encounter-order queue would. The
report's total retained-example storage is therefore bounded at
`MAX_RETAINED_OFFENDERS = OFFENDERS_PER_REASON * REPORTED_SKIP_REASON_COUNT`, still a bounded
memory cost for the life of the catalog (`DataHubCatalog::last_report`) regardless of how dirty the
source is. A fresh load logs one `tracing::warn!` summary with offender lines rendered GROUPED by
reason - every reason that occurred gets its own retained examples named, with a trailing `"+N
more <reason>"` marker per reason whose count exceeds what was retained, rather than one marker for
the whole list. A refresh logs only the exact per-reason *count deltas* against the previous load -
what newly broke, what cleared - not a second full dump; the `new`/`changed`/`cleared` example
lines underneath that are best-effort, drawn only from each load's retained examples, because
retention itself is bounded. The same per-reason bound, rather than a shared flat one, is what
`sutura_domain::pinned::CatalogLoadStatus::merge` now applies when folding more than one catalog's
status together (`MERGED_OFFENDER_LIMIT_PER_REASON`), and what the CLI's `catalog-status` and the
HTTP `GET /catalog/status/detail` renderers both group their offender output by before display -
the previous single flat bound existed at every one of these four places independently, and each
had to be fixed on its own.

Limits: `strict` is a per-catalog key, not per-element - a deployment cannot ask for one dataset to
hard-refuse while another is graceful. The bounded example lists mean a status surface reading
`last_report` back can name at most `OFFENDERS_PER_REASON` offenders per occurred reason, set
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
