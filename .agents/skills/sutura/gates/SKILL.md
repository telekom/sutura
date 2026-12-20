---
name: gates
description: What a green run actually covers - what `just validate` can see that nothing else can, the two ways to lose a file from the nix sandbox, which gates fail open versus closed, and the checks that pass while the thing they describe is broken. Open when a gate is unfamiliar or a check passed that should have failed.
---

# What a green run means

`just --list` and `cargo xtask --help` tell you what exists. These files are about what each thing
covers, because the expensive mistake here is believing a green run said more than it did.

Open the one for the gate you are changing or doubting, not all of them.

## Before you...

| Before you... | Open |
| --- | --- |
| add a file the build reads, gate code by `cfg(target_os)`, hand-write a cargo line, or trust a green `validate` | `.agents/skills/sutura/gates/sandbox-and-cargo-line.md` |
| add a pin, a gate or a hook, choose whether a gate fails open or closed, or touch the fuzz legs | `.agents/skills/sutura/gates/owners-hooks-and-fuzz.md` |
| touch the site build, `check-api-docs` or `check-docs` | `.agents/skills/sutura/gates/docs-and-site-gates.md` |
| touch `check-guidance`, a claim, a count it reads or a pinned version in prose | `.agents/skills/sutura/gates/guidance-gates.md` |
| touch `check-examples`, `check-shipped-binaries` or `check-venues` | `.agents/skills/sutura/gates/examples-and-shipped-binaries.md` |
| touch `check-workflows`, a gate that reads a language, a counted claim or `check-worktree-state` | `.agents/skills/sutura/gates/scans-lexers-and-paths.md` |
| touch `ship-check`, `hook-coverage`, a required CI context or a wiring assertion in a test | `.agents/skills/sutura/gates/ci-hooks-and-test-claims.md` |
| add tests, split a test file at the 1000-line cap, or add a crate or a feature | `.agents/skills/sutura/gates/causality-plan.md` |
| declare a `Claim-Cell:`, `Weakens-Test:` or `Live-Cell:` trailer | `.agents/skills/sutura/gates/causality-trailers.md` |
| read a causality verdict, its `measured` count, or the scan that names the tests | `.agents/skills/sutura/gates/causality-verdicts.md` |
| touch how causality picks its base, its exit 3 handling or its target directory | `.agents/skills/sutura/gates/causality-base-and-venues.md` |
| move test code under a `Cleanup-Split:` trailer | `.agents/skills/sutura/gates/causality-cleanup-split.md` |
