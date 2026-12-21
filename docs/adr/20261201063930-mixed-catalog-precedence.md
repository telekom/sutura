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
definition, and logs the drop at `info`; an actual collision at equal weight is a typed startup refusal
(`CompositionError::MetricCollision`/`ElementCollision`) naming both source catalogs and the
colliding entity. A non-colliding entity from any kind survives untouched.

Metric names that differ only in ASCII case count as one metric in that comparison. Notes that
name the dropped twin's own spelling (glossary entries, caveats, worked examples) then fail the
composition without naming a source, where an exact twin's notes resolve against the winner. The
failure is closed: nothing is served.

This replaces the former `RdbmsWithMarkdown` special-cased variant: an RDBMS entry's native
dictionary allowlist (when it declares one) is still checked against every model in the full
composed mix after loading, not only against markdown contributors - the one behavior the
general path preserves from the path it replaces. More than one RDBMS entry declaring a native
allowlist for the same source alias still refuses, by source name.

The mixed-kind machinery (`MixedEntry`, `MixedCatalog`, `open_mixed_catalogs`, `load_mixed`) lives
in `crates/sutura-cli/src/catalog/mixed.rs`, split out of `catalog.rs` to keep both files under
the thousand-line `max-lines` gate. `catalog.rs` still owns the single-kind `OpenedCatalogs`
variants and their per-kind loaders (`load_rdbms_only` and its siblings, one per `CatalogKind`);
`mixed.rs` calls the same per-kind loaders, one per declared entry, rather than duplicating them.

**A single-kind deployment that sets a non-default `precedence` is a typed startup refusal**
(`InvalidCatalogSettings::PrecedenceOnSingleKind`), not a silently-ignored key: with one kind
declared there is nothing for the weight to resolve, and a written weight that did nothing would
be the one thing a configuration key must never do.

**`native_selection` stays the gate on mixing RDBMS into a non-RDBMS-only deployment.** The former
`RdbmsWithMarkdown` path only ever ran an RDBMS entry alongside markdown when that entry declared
`native_selection` (its own dictionary allowlist); `open_mixed_catalogs` keeps exactly that
restriction (a startup refusal naming the catalog, `crates/sutura-cli/src/catalog/mixed.rs`)
rather than widening it, because an RDBMS entry's dictionary is usually everything the database
exposes, including tables the deployment did not mean to certify - a markdown or metadata-adapter
entry has always had to declare what it contributes, and an RDBMS entry gets to skip that
declaration only inside the allowlist it opted into.

Limits: precedence resolves a collision between contributors; it does not merge two definitions
of the same entity, rank partial overlaps, or examine which fields differ. A tie is refused
rather than guessed, by design - breaking the tie is the operator's call, not sutura's. **A
higher-weight definition may expose more columns, a wider audience, or a looser type than the one
it replaced** - precedence picks a winner by declared weight, not by which definition is narrower
or more conservative; an operator raising a kind's default weight to resolve one collision also
raises it for every other collision that kind wins. **Which catalog won a given collision is
logged, not carried in the served bundle.** Overriding a collision emits a structured
`tracing::info!` naming the element, the winning source and the dropped source
(`crates/sutura-app/src/assemble.rs`). The composed `PinnedDefinitions`' manifest
(`ContributionManifest`) names every WINNING catalog across the whole bundle, but at the
bundle's granularity, not the entity's - it says catalog `rdbms-1` contributed something, not
which model it won, or that it won rather than being the only contributor to that model. An
operator reconstructing which element a given weight decided, and against which other
definition, needs the startup log, not the served manifest.
