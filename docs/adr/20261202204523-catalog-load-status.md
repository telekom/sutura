---
title: Catalog load status
description: What the last catalog load or refresh dropped, by reason, and the mechanism that
  reports it over every surface - `github.com/telekom/sutura#2138` part d.
---

# Catalog load status

Status: **accepted**.

## Decision

`SemanticCatalog` gains a default method, `load_status`, returning `CatalogLoadStatus { total,
counts: BTreeMap<&'static str, usize> }` - what the adapter's own last `load()` dropped, by reason,
read back rather than recomputed. The default returns empty: an adapter that cannot drop anything
(`sutura-catalog-local`'s markdown kind, today) need not override it, and a third variant added to
`OpenedCatalogs` is not forced to invent a reason it has none of.

One function, `crate::catalog::load_status`, merges every open catalog's own value (one `merge` per
variant, `Mixed` through its per-entry `catalog.load_status()`) into one `CatalogLoadStatus` - the
same shape `crate::serve::refresh::merged_status` already produced for a poll, now shared rather than
duplicated. It is exposed on four surfaces, reading the same value each time:

| Surface                            | What it reads                                                                               |
| ---------------------------------- | ------------------------------------------------------------------------------------------- |
| `sutura catalog-status` CLI        | `crate::catalog::load_status` after its own `load()`, through the declared `catalogs:` tree |
| `GET /v1/catalog/status`           | `Surface::catalog_status()`, set at boot and on every refresh                               |
| `describe_catalog_status` MCP tool | the same `Surface::catalog_status()`                                                        |
| `sutura_catalog_skips_total` gauge | `Surface::catalog_status().total()`, set at boot and on every refresh                       |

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
- **Held by the same type across four surfaces, not re-verified per surface.** A transport that
  renders `CatalogLoadStatus` wrong renders it wrong everywhere at once; there is no independent
  computation at each surface to catch a transport-level divergence. `crate::catalog::load_status`
  and `crate::serve::refresh::merged_status` performing the identical merge was flagged in review as
  the thing to watch for drifting apart - they are two functions, not one, because one is in the CLI
  composition root and the other in the served refresh path, and the shared logic is
  `CatalogLoadStatus::merge` itself rather than a single call site.
