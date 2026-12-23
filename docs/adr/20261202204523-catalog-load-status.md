---
title: Catalog load status
description: What the last catalog load or refresh dropped, by reason, and the mechanism that
  reports it over every surface - `github.com/telekom/sutura#2138` part d.
---

# Catalog load status

Status: **accepted**.

## Decision

`SemanticCatalog` gains a default method, `load_status`, returning `CatalogLoadStatus { total,
counts: BTreeMap<&'static str, usize>, offenders: Vec<SkippedElement> }` - what the adapter's own
last `load()` dropped, by reason and (bounded) by element, read back rather than recomputed. The
default returns empty: an adapter that cannot drop anything (`sutura-catalog-local`'s markdown kind,
today) need not override it, and a third variant added to `OpenedCatalogs` is not forced to invent a
reason it has none of.

One function, `crate::catalog::load_status`, merges every open catalog's own value (one `merge` per
variant, `Mixed` through its per-entry `catalog.load_status()`) into one `CatalogLoadStatus` - the
same shape `crate::serve::refresh::merged_status` already produced for a poll, now shared rather than
duplicated. `CatalogLoadStatus::merge` sums `total`, merges `counts` reason by reason, and
concatenates `offenders`; `with_offenders` is the one constructor that populates the list at all -
`sutura-catalog-datahub`'s `From<&LoadReport>` is its one caller, so `total`, `counts` and
`offenders` are always derived from the same report.

`SkippedElement` (`urn`, optional `platform`, optional `element` path, `reason`) is the per-drop
record behind `offenders`. It is strictly more sensitive than the counts - a urn (and sometimes a
platform or element path) is exactly the value a counts-only surface must never leak - so it is read
through a second, narrower capability rather than folded into the first. The status surface is
therefore two capabilities, not one:

| Capability                                | Scope                          | What it adds over the other                                                      |
| ----------------------------------------- | ------------------------------ | -------------------------------------------------------------------------------- |
| `Capability::DescribeCatalogStatus`       | `sutura:catalog.status`        | `total` and `counts`, no element ever named                                      |
| `Capability::DescribeCatalogStatusDetail` | `sutura:catalog.status.detail` | the same `total`/`counts` plus `offenders` (URN, platform, element path, reason) |

Holding `sutura:catalog.status` does not imply `sutura:catalog.status.detail`; a caller without the
detail scope gets `403 insufficient_scope` from the detail route, not a truncated list. It is
exposed on these surfaces, each reading the same underlying value:

| Surface                            | What it reads                                                                                                                                           |
| ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `sutura catalog-status` CLI        | `crate::catalog::load_status` after its own `load()`, through the declared `catalogs:` tree; prints offenders and exits non-zero whenever `total() > 0` |
| `GET /v1/catalog/status`           | `Surface::catalog_status()`, set at boot and on every refresh - counts only                                                                             |
| `GET /v1/catalog/status/detail`    | the same `Surface::catalog_status()`, rendered with `offenders` included                                                                                |
| `describe_catalog_status` MCP tool | the same `Surface::catalog_status()` - counts only                                                                                                      |
| `sutura_catalog_skips_total` gauge | `Surface::catalog_status().total()`, set at boot and on every refresh                                                                                   |

**`DescribeCatalogStatusDetail` is never advertised on the MCP surface, at any scope.** It is
excluded from `tools/list` the same way `Capability::RunRemoteLeg` (the node-to-node channel) is:
both are operator/infrastructure surfaces, not something an agent is ever offered a tool for,
regardless of what the caller's token carries. The CLI and `GET /v1/catalog/status/detail` are the
only two surfaces that can render an offender.

## Rationale

**Counts only, never a name or a value.** What dropped is already visible, in full, through `GET
/catalog`/`describe_catalog` to a caller holding that capability - this is a strict subset, never a
wider one. It earns its own capability (`Capability::DescribeCatalogStatus`, scope
`sutura:catalog.status`) anyway, rather than reusing `DescribeCatalog`'s: a deployment that wants an
operator dashboard to see *how much* is dropping without granting it the full catalog text is a
real, narrower posture, and collapsing the two scopes would take that posture away by
construction - the opposite of "state the limit next to the claim." **A new capability was
considered and rejected as reuse of `DescribeCatalog`'s scope**, specifically because a grant for
the smaller disclosure must not imply the larger one.

**A new MCP tool, not a field on an existing one.** `describe_catalog` already answers "what is in
the bundle"; folding status into its response would mean every caller of that tool pays for a
second concept it did not ask for, and - more directly - would attach the SMALLER capability's data
to the LARGER capability's tool, so a caller granted only `sutura:catalog.status` would have no tool
to call at all. This is a deviation from a looser reading of the issue (which could be read as "add
a field"), made because the capability split above requires a dispatch point of its own: one tool
per capability, the same rule every other entry in `sutura_app::Capability` already follows.

**Cheap and reload-free by construction.** `load_status` reads a value the adapter's own `load()`
already recorded; it never re-reads the source. The CLI command therefore still calls `load()`
before `load_status()` - the method is meaningless before a load has run at all (see
`SemanticCatalog::load_status`'s own doc), and the CLI is the one caller of this value that does
not already have a load behind it the way `serve`/`mcp`'s boot path does.

**A second capability for offenders, not a field gated behind an "if scope allows" check inside the
first tool/route.** The same reasoning that split `DescribeCatalogStatus` from `DescribeCatalog`
applies a second time: a deployment that wants the dashboard to see *how much* without seeing *which
URN* is a real, narrower posture, and a single response shape that conditionally includes
`offenders` would make that posture a matter of what the handler happens to check rather than what
the capability declares. Keeping it off MCP entirely - rather than advertising the tool and letting
an un-scoped caller see a 403 - follows `RunRemoteLeg`'s precedent: an operator surface is not
offered to an agent as something to attempt, scope held or not.

## Limits

- **Only `sutura-catalog-datahub` overrides it today.** It reduces its own `LoadReport` (parts a-c)
  to this type's `From<&LoadReport>`; `sutura-catalog-local`'s markdown kind has no concept of a
  drop and keeps the trait's empty default. A third adapter that can drop something gets a value
  only once it writes its own override - this type does not make that happen on its own.
- **A refresh's status is the LAST poll's, not a running total.** `crate::serve::refresh::poll_once`
  overwrites rather than accumulates, so a caller reading the gauge or the route between two polls
  sees only the most recent one - a transient drop that self-heals on the next successful poll is
  indistinguishable here from one that never happened.
- **The count is catalog-agnostic.** Two different catalogs dropping for the same reason string are
  merged into one number; nothing here says which catalog, model or document a drop came from - that
  detail, if an adapter logs it, is in the process log, not in this value.
- **Held by the same type across every surface, not re-verified per surface.** A transport that
  renders `CatalogLoadStatus` wrong renders it wrong everywhere at once; there is no independent
  computation at each surface to catch a transport-level divergence. `crate::catalog::load_status`
  and `crate::serve::refresh::merged_status` performing the identical merge is the thing to watch for drifting apart - they are two functions, not one, because one is in the CLI
  composition root and the other in the served refresh path, and the shared logic is
  `CatalogLoadStatus::merge` itself rather than a single call site.
- **`offenders` is bounded by the producing adapter, not by this type.** `CatalogLoadStatus` itself
  enforces no cap; `sutura-catalog-datahub`'s own retention limit decides how many elements survive
  into `with_offenders`, so a caller cannot infer "this many total offenders existed" from
  `offenders().len()` once a load drops more than that bound - only `counts` is exact.
- **One type, two capabilities, no independent re-check that a response actually honoured the
  split.** `CatalogStatusBody` and `CatalogStatusDetailBody` are two wire types in `sutura-http`
  precisely so a route can only serialise the shape its own `#[utoipa::path]` declares - but nothing
  here stops a future surface from reading `CatalogLoadStatus::offenders()` under the counts-only
  capability's handler; that boundary is enforced by which handler is wired to which scope, not by
  the domain type refusing to hand the list back.
- **`offenders` arrives in merge/encounter order, not reason order - `#2152` part b.**
  `CatalogLoadStatus::offenders_by_reason()` is the one place that groups it (`BTreeMap`, sorted by
  reason code), so the CLI's `catalog-status` and the HTTP detail route render identically instead
  of each carrying its own grouping loop. `merge` itself caps retention at
  `MERGED_OFFENDER_LIMIT_PER_REASON` per reason (or the largest declared `offenders_per_reason`
  when that is higher), not a flat cap across all reasons, so a rare
  reason's offenders survive a merge against a common one rather than being crowded out by it; the
  total a merge produces is still bounded by `sutura-catalog-datahub`'s own finite
  `SkipReason` set (`REPORTED_SKIP_REASON_COUNT`), never by how many elements it actually skipped.

## Amendment, 2026-12-22: each skip states its effect

`CatalogLoadStatus` gains `effects`, a tally of skips by `SkipEffect`: `dataset_left_out`,
`dataset_degraded`, `other_element_left_out` or `other_element_degraded`. A `SkippedElement` may
carry the `effect` of its own skip. The adapter states the effect where it skips: in
`sutura-catalog-datahub`, `SkipReason::effect` is one `match` with no wildcard arm, so a new reason
must choose, except `malformed_entity`: each site that raises it must call `Skip::stating`. Nothing
in the compiler or a gate forces that, and a site that forgets reports `effect: null` and is left
out of `effects`. The key is new on every surface that renders `counts`; no existing key changes, and
`sutura_catalog_skips_total` is unchanged. `merge` sums `effects` as it sums `counts`. A producer
that states no effect adds none, so a merged `effects` can sum to less than `total`:
`sutura-catalog-entropy` states none. The `per_catalog` entries of a mixed deployment carry no
`effects`.
