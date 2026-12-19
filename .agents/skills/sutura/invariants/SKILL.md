---
name: invariants
description: The guarantees held by a type, a lint or a gate - and, for each, the limit it does not cover. The limit column is the point: it is what no grep of the code will tell you. Open before changing a mechanism or claiming anything is enforced.
---

# Invariants

Held by a **type, a lint, a hook or a gate - never by recall.** Changing one is an architecture
decision. **A row that loses its mechanism gets deleted, not demoted to advice**; a rule that never
had one belongs in `secure-by-design` instead.

`cargo xtask --help`, `clippy.toml` and the workspace lint table tell you *what* runs. These files
exist for the other column: **what each control does not reach.** An overstated control spends
trust a reviewer needed elsewhere, so an overstated claim is itself the defect.

House pattern: a `compile_fail` doctest always comes with a compiling twin differing by exactly the
line under test, verified non-vacuous by unmarking it. A `compile_fail` with no twin proves the
snippet is broken, not that the rule holds.

Every topic file is tables of *guarantee | held by | does not reach*. Open the one for the code you
are changing, not all of them.

## Before you...

| Before you... | Open |
| --- | --- |
| change the tool surface, a refusal, the audit record, a mount, or an MCP session | `.agents/skills/sutura/invariants/surface-and-audit.md` |
| touch `run_sql`, the `/mcp` or `/v1` serving conditions, or `ServableSettings` | `.agents/skills/sutura/invariants/raw-sql-and-serving.md` |
| touch admission, the request timeout or any adapter's deadline | `.agents/skills/sutura/invariants/admission-and-deadlines.md` |
| touch a plan, a dialect, a result label or a federated combine | `.agents/skills/sutura/invariants/plan-and-statement.md` |
| touch a boot refusal (pre-flight, declared key, anchor), a catalog adapter or the DataHub read | `.agents/skills/sutura/invariants/bundle-and-catalog.md` |
| touch inbound identity, a posture, a credential or outbound TLS trust | `.agents/skills/sutura/invariants/identity-and-transport.md` |
| touch result size, memory, spend, metrics or the driver probe | `.agents/skills/sutura/invariants/resources-and-spend.md` |
| touch `check-boundaries`, the conformance packs, `check-newtype-leaks` or `check-serde-parse` | `.agents/skills/sutura/invariants/gates-boundaries.md` |
| touch the docs gates, the `repo` census, the guidance absences or `check-worktree-state` | `.agents/skills/sutura/invariants/gates-docs-and-census.md` |
| touch a nix check, a tier script, the hygiene sweep or devenv | `.agents/skills/sutura/invariants/gates-nix-and-tiers.md` |

## What no gate here reads

Every gate reads something - a manifest, a file, a line, prose. **None reads for a missing CALL.**
The `absences` row (`gates-docs-and-census.md`) reads the opposite direction - a call that REFUTES a
documented absence - so it cannot tell you that nothing calls something, only that something now
does. `sutura_domain::expression` and `sutura_sql::expression` are complete, tested, reachable from
nothing, and every gate passes over them. Same shape as a `disallowed-methods` entry that reads as
enforcement while resolving to nothing.

So when adding a mechanism, ask what would fail if it were absent, and check the answer is not
"nothing, because nobody calls it". `../query-surface/SKILL.md` and `../identity/SKILL.md` hold the
built-and-not-wired inventory, and **none of it may be cited as an invariant.**
