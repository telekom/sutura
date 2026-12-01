---
title: Mixed catalog precedence
description: A deployment mixing catalog kinds, and how a definition collision between them resolves.
---

# Mixed catalog precedence

Status: **accepted**.

A deployment may declare catalogs of more than one `kind` (markdown, OKF, data contract, RDBMS,
and any linked metadata adapter the binary was built with). Each `catalogs.<name>.precedence`
is a configured `u32` weight, defaulting per `CatalogKind::default_precedence` to an ordering of
datahub/openmetadata/cube > rdbms > okf/data-contract > markdown, so an unconfigured mix favours
the adapter that already asserts ownership over hand-written text. Operators may override any
entry's weight explicitly.

Every entry opens through its own existing single-kind opener - no new trait, no dyn-safe
`SemanticCatalog` abstraction. The composition root (`crates/sutura-cli/src/catalog.rs`, shared
by `serve` and `mcp`) loads each opened catalog to its own `PinnedDefinitions`, then feeds every
bundle with its precedence weight into `sutura_app::assemble::assemble_weighted_bounded`. A
collision between two contributors defining the same metric or element keeps the higher weight's
definition, silently; an actual collision at equal weight is a typed startup refusal
(`CompositionError::MetricCollision`/`ElementCollision`) naming both source catalogs and the
colliding entity. A non-colliding entity from any kind survives untouched.

This replaces the former `RdbmsWithMarkdown` special-cased variant: an RDBMS entry's native
dictionary allowlist (when it declares one) is still checked against every model in the full
composed mix after loading, not only against markdown contributors - the one behavior the
general path preserves from the path it replaces. More than one RDBMS entry declaring a native
allowlist for the same source alias still refuses, by source name.

The mixed-kind machinery (`MixedEntry`, `MixedCatalog`, `open_mixed_catalogs`, `load_mixed`) lives
in `crates/sutura-cli/src/catalog/mixed.rs`, split out of `catalog.rs` to keep both files under
the thousand-line `max-lines` gate; `catalog.rs` still owns the single-kind `OpenedCatalogs`
variants and the one, now general, `load_rdbms_only`-style per-kind loaders.

Limits: precedence resolves a collision between contributors; it does not merge two definitions
of the same entity, rank partial overlaps, or examine which fields differ. A tie is refused
rather than guessed, by design - breaking the tie is the operator's call, not sutura's.
