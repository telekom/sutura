---
name: dependencies
description: Dependency currency here - why the engine owns the Arrow major, how to tell a harmless duplicate from a blocking type boundary, the four escalation steps in order, and when a requirement needs a tilde. Open before bumping, patching, vendoring or resolving a version conflict.
---

# Dependency currency

**The target is the newest set of versions that resolve together on the day the work is done** -
not the newest of each crate, which is not a coherent set, and not whatever a record happened to
name when it was written.

A version number in a design record is stale before anybody builds from it. So a record states the
**constraint** - what the code needs to be true of a dependency - and where a number is unavoidable
it carries the date it was checked and an instruction to re-check.

**The compiler is not an exception, and this paragraph is where the exception used to be.** It
said a page may quote the nightly in `rust-toolchain.toml` with no date beside it, because
`check-guidance` compared every version written next to that file name against the pin and failed
when no page stated one - so the rule REQUIRED the copy in order to have something to compare. The
`versions` check refuses the copy instead: a version beside the name of anything this repo pins is
a failure wherever a comment or a page writes it, and a `nightly-<date>` is refused on its own.
The pin is `rust-toolchain.toml` - authoritative rather than indicative, read by rustup and by nix,
and transcribed nowhere. Where a version in prose survives at all it is because nothing here pins
the thing, and it still carries the date it was checked.

That rule applies to any figure, not just versions: **a bare count with no command and no date
attached is one nobody can check.** This repo has had the same test tally wrong six times in one
file. Write the command beside the number, and state its blind spot - an anchored
`grep -c '^#\[test\]$'` answers zero for tests in an indented inline `mod tests`.

## Arrow's major belongs to the engine

`sutura-exec-datafusion` is THE engine. **Its Arrow major is the workspace's Arrow major, and every
other Arrow-consuming dependency conforms to it.** Not the reverse, and not a negotiation per
adapter: a data source is replaceable and the engine is not, so the engine sets the type
vocabulary. Downgrading the engine to match an adapter is not on the table.

## A duplicate and a type boundary are different problems

Getting this backwards wastes a week in either direction.

| | What it costs | How urgent |
| --- | --- | --- |
| **A duplicate** - two majors present, no first-party code crossing between them | Build time, and supply-chain surface: two copies to patch when one has an advisory | Real, bounded, **not** a correctness risk |
| **A type boundary** - first-party code holds a value from one major and hands it to something expecting the other | It does not compile; or, forced across FFI, it is undefined behaviour | Blocking. Nothing ships through it |

**The test for which one you have is not the lock file - it is whether any first-party crate names
the type.** The last Arrow split was a duplicate: the `duckdb` crate pulled 58 while
`sutura-exec-duckdb` named no Arrow type, and it closed when that adapter moved onto ADBC
(`telekom/sutura#913`) and the crate left the lock.

## The mechanism

`deny.toml` sets `multiple-versions = "warn"`, and that stays: denying it needs a skip list of
dozens of entries that rots on every `just update`, and **a gate that fails on correct code gets
disabled** - the same reasoning `allow-wildcard-paths` already carries there.

So the mechanism is narrow and aimed at the case that matters: `cargo xtask check-arrow` reads
`Cargo.lock` and fails when the Arrow family spans more than one major, unless every major present
is named in `devco/arrow-majors-allow` with a date and a reason. It is a hygiene gate, so
`just validate` runs it. It checks the whole `arrow-*` family rather than the `arrow` crate alone,
because a transitive dependant can pin `arrow-schema` by itself and that is the same defect. Warn
is what let the current split arrive unremarked - the `deny.toml` comment predicted it, deferred
it, and was right - so the gate exists to make the *next* one arrive in a diff.

**It reads the allowlist on EVERY run, and compares both ways.** It used to return before opening
the file whenever the lock held one major, so the day a split closed it printed `ok - one Arrow
major` and the row permitting that split stayed, permitting nothing, its dated paragraph intact.
Now a row naming a major `Cargo.lock` does not hold fails the gate - the same direction `max-lines`
and `check-refusal-coverage` take on their own annotated allowlists. The engine's own row is a row
like any other and must be kept current; the alternative was a marker in the file saying which row
is the engine's, and nothing would check that marker.

**Reading it on every run is what made three more things load-bearing, and each is worth more than
the sentence it replaced.** *A failed read used to be indistinguishable from an empty file* -
`unwrap_or_default()` - which was survivable only while it fed a verdict that went red anyway, and
fail-open the moment it fed a PASS asserting the list is clean. Now only `NotFound` is
configuration and every other error is a fault, the same seam the docker gate draws between *no
container runtime* and *an input I could not read*. *The pass line names what it read*, as a pair
from two different places - packages in the lock, the Arrow family among them, and the row count -
because one number cannot witness itself: a broken family filter and a lock with no Arrow both
read zero. *A row must carry all three fields*, since a bare `<major>` permitted the split while
the headline called it explained, and a major named twice loses the earlier paragraph in a
`BTreeMap`. **What it still cannot read is the DATE**: the position must be filled, the value is
never parsed, and the allowlist's own header says so.

## When the newest set cannot be made compatible

**Do not vendor, inline, fork or pin back on your own judgement. Raise it.** In preference order,
and each step is only reached because the one above it failed:

1. **Bump the conforming crate** to a release that already agrees with the engine.
2. **Disable the feature that pulls the conflicting version**, where the code does not use it.
   Cheapest possible outcome and the easiest to miss.
3. **`[patch.crates-io]` on the DEPENDENT crate - never on the shared dependency.** Written out
   because the obvious form does not work and the failure is silent: `[patch]` replaces a SOURCE, so
   it cannot widen a requirement, and against disjoint requirements cargo reports `patch ... was not
   used in the crate graph` as a *warning* and keeps the old version. *Verified against this
   workspace.* What works is patching the crate that declares the stale requirement, with its own
   manifest line changed - also one line, also no fork - and it must be proved by a build rather
   than assumed.
4. **Vendor**, last, and never silently: `VENDOR.md` takes upstream repo, licence, commit, date and
   local changes, the `cargo-deny` licence gate applies, and *"inspired by" is not a licence
   position*. The real cost is not the patch - it is that **a vendored copy makes us the security
   response for it**, permanently and invisibly after the first commit.

**Step 1 was available for the Arrow case and was taken, which is why the order is not
decoration:** `duckdb-rs` had simply not bumped, so the fix went upstream as a one-line manifest
change rather than living here as a patch, with both legs measured on the same toolchain and
feature set and zero source changes needed.

An escalation raised at step 4 states four things: which crates conflict; whether it is a duplicate
or a type boundary; what each of the four options costs; and what breaks if nothing is done. Without
those it is a question, not a decision.

## A requirement that encodes something else needs a tilde, not a caret

A caret requirement is the right default, and there is one shape where it is actively wrong: **a
crate whose version encodes the version of a native library it expects to find.** The `duckdb`
crate's second semver component was the DuckDB C release, which is what `nix/duckdb.nix` supplied,
and the crate's own README recommends a tilde for exactly this reason.

Under a caret, `just update` may move the crate to a release expecting a newer native library than
the sandbox provides. **It links and then fails at runtime on a missing symbol** - the worst shape
of failure available, because the build is green and the fault appears when the code runs. So such a
dependency pins with `~`, and the reason goes next to the pin rather than in a commit message.

`cargo xtask check-shared-client` is the related gate on the other side: it holds that the HTTP
client resolves as ONE `ureq`, the version `docs/adr/0018`'s cost was measured against, and that
none of the two client crates `docs/adr/0023`'s no-client measurement forbids resolves in the lock
at all.

`cargo xtask check-mimalloc-defines` is the gate for the allocator, which is a registry crate
(`mimalloc` and `libmimalloc-sys`, one exact version, C included). It holds five things: the two defines
(`MI_SECURE=4`, `MI_PADDING_CHECK_BYTES=1`) are ONE closed list, `.cargo/config.toml`'s `[env]
MIMALLOC_DEFINES`, which `nix/mimalloc.nix` copies into the crane derivations and writes no second copy
of; the root `Cargo.toml` pins `mimalloc` with `=MAJOR.MINOR.PATCH`, `features = ["secure"]` and no `path`, `git`,
`registry` or `package`; `Cargo.lock` holds both packages at that version from the crates.io index with a
checksum; and the config has no other `[env]` key, no `[build]` `rustc-wrapper`, `rustc-workspace-wrapper`
or `rustc`, no extensionless `.cargo/config`, no `[source]` or `[patch]` table, no `[target.*.mimalloc]` table and
no top-level key other than `target`, `env`, `build`, `source` and `patch` (`paths` overrides dependencies);
in `Cargo.lock` only `mimalloc` depends on `libmimalloc-sys` and only `sutura-cli` on `mimalloc`. It reads text, and only those parts of the config file. A registry build script is not gated: it
reads its own environment. The crates.io checksum shows a download is the published crate, not that the
published C is the upstream tag. The header of
`xtask/src/mimalloc_defines.rs` lists the limits; `VENDOR.md` says what the runtime read-back shows and
that it runs for one triple only. Bumping the allocator is a `Cargo.toml` edit to the pin, so the
`cross-link` suite is selected by `**/Cargo.toml`, and by `Cargo.lock` for a lock-only change.
Dependabot's `patch-level` group excludes both crates, so each bump arrives alone.

## Dependabot pull requests: what lands alone, what needs a human

Measured 2026-12-23 over the 40 newest Dependabot PRs (`gh pr list --author "app/dependabot"
--state all --limit 40`, then the check runs of every commit of each PR). 17 merged with no human
commit. The required checks on `main` are `ci`, `ci-aggregate` and `pr-title`
(`gh api repos/telekom/sutura/rules/branches/main`); the `audit` job of `security-audit.yml` is not
required, and #2325 reads `UNSTABLE` for that reason.

| Cause of a red | PRs | What handles it | Human needed |
| --- | --- | --- | --- |
| Stale `npmDepsHash` on the first head | 2059, 2124, 2189, 2307, 2325, 1850 | `refresh-npm` in `dependabot-action-inputs.yml` commits the hash (#1968, 2026-11-18) | only 1850, which is older |
| Stale `devco/action-inputs` | 1950, 2060, 1601, 1501 | `refresh` in the same file (#1616, 2026-10-27) | only 1601 and 1501, which are older |
| Duplicate `pull_request` runs for one head, two cancelled | 2061 | `labels: []` in `dependabot.yml` (#2062, 2026-11-23) | no |
| A bump rewrote vendored manifests under `vendor/` | 1735, 1736, 1739, 1750-1754 | `members = []` in `fuzz/Cargo.toml` (#1756); no `/fuzz` PR since 2026-11-03 | no |
| An advisory already in the base lock | 1601, 1602, 1850, 1852, 2325 | nothing, on purpose: `ci` runs `nix run .#deny` when a lock changes and `security-audit.yml` scans the deck's npm lock | yes: fix the advisory, then merge `main` into the PR |
| The bumped package broke the build or a test | 2307, 2249, 2248, 1952, 1605, 1604 | nothing | yes |
| A major bump edits `Cargo.toml` | 2308 | `refresh-cargo` refuses it; `ignore` in `dependabot.yml` stops a known-incompatible one | yes |

Limits.

- `refresh-cargo` (#2250, 2026-12-14) has refused one PR (2308). None of the 40 carries a
  `reconcile Cargo locks` commit, so its reconcile path is unobserved on a real Dependabot PR.
- A human commit on top of a Dependabot head can leave a red maintenance check: `refresh-npm` failed
  with `unexpected changed path` on the fix commit of #2307. It is not a required check. The jobs
  run on every head, so they also refresh a record that a human edit made stale; a skip for human
  heads would drop that.
- Cooldown does not help here. Dependabot applies a 3-day default to version updates and none to
  security updates (options reference, `cooldown`). #2307 opened at 17:15 UTC on 2026-12-21 with
  `@slidev/cli` 53.5.1 (published 2026-12-17) and not 53.5.2 (published 2026-12-21, 01:25 UTC);
  `@slidev/addon-comark` was first published with 53.5.0, on 2026-12-16. A longer cooldown moves
  the break by days and does not remove it.
- The security-updates group (`applies-to: security-updates`) would merge concurrent security PRs.
  Only #2325 of the 40 has a security-update branch name (a package and version, not a group).
