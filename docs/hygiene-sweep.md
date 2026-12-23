# The hygiene sweep, split by what a docs diff can change

`just hygiene` runs every gate registered as `Kind::Hygiene` in `xtask/src/task_table/`. Each declares a
`Reads` there: `Code` if a diff of `docs/*.md` and `mkdocs.yml` alone cannot change a byte the gate reads,
`Prose` if it can. The two tables below are that classification, and `check-gate-classification` fails
unless they equal the declarations in both directions.

No workflow skips the sweep on such a diff today. `ci.yml` builds `hygiene` on every pull request,
`publish` in `docs.yml` builds it on a push to `main` or a tag, and `verify` does not (#982), so the groups
state what a skip would defer rather than a skip in force.

**The limit.** The gate compares names. It does not read a gate's code, so a gate whose inputs grow into
`docs/` while its `Reads` still says `Code` passes. `check-crap` sat in the wrong group that way.
There is deliberately no count: a gated number stays green while a new gate joins unclassified.

## Reads code

A diff of `docs/*.md` and `mkdocs.yml` cannot change a byte any of these reads.

| Gate | What it reads |
| --- | --- |
| `check-boundaries` | the domain crate's manifest and the Rust under `crates/` |
| `check-jscpd` | the Rust under `crates/` and `xtask/`, plus `devco/dup-ignore`, for copied blocks (#474) |
| `check-ignored-tests` | the Rust under `crates/` and `xtask/`, plus `devco/ignored-tests`, for `#[ignore]`d tests not named in the baseline (#1037) |
| `check-pins` | `flake.nix` and `pixi.toml` |
| `check-nix-platform` | every `.nix` file this repository tracks, for a platform predicate read off the deprecated `stdenv` alias |
| `check-warm-start` | `xtask/src/causality.rs`, `nix/purge-baked-out-dirs.sh`, every `.nix` file |
| `unused-deps` | every member manifest and that member's own Rust |
| `check-unreachable-public-modules` | every member crate's Rust, and every first-party crate's Rust, for which `pub` module has no cross-first-party reference (#131) |
| `check-arrow` | `Cargo.lock` and `devco/arrow-majors-allow` |
| `check-lock-coverage` | every `Cargo.lock` the repo walk finds, and `.github/dependabot.yml` |
| `check-vendor-count` | `VENDOR.md`'s mimalloc row, `Cargo.toml` and `REUSE.toml` |
| `check-mimalloc-defines` | `.cargo/config.toml`, `nix/mimalloc.nix` and the vendored `libmimalloc-sys/build.rs`, for the allocator's one define list |
| `check-shared-client` | `Cargo.lock` |
| `check-attribution-owner` | the ABSENCE of `ATTRIBUTION.md` at the repo root, and `.github/workflows/release.yml` for whether the release still generates the attribution asset |
| `check-api-pages-untracked` | the ABSENCE of any tracked path under `docs/api/`, from the repository file listing |
| `check-serde-parse` | the Rust under `crates/` |
| `check-newtype-leaks` | the Rust under `crates/` |
| `check-unsafe` | the root manifest's `members` list, then every crate root each member's layout produces under `crates/`, `xtask/` and `dev/` - for `#![forbid(unsafe_code)]` - plus every `.rs` under those members for an `expect`/`allow` of the same lint |
| `check-answer-path-caches` | the Rust under `crates/sutura-app/src`, `crates/sutura-domain/src` and `crates/sutura-flight/src` - for a `HashMap`/`BTreeMap` field whose value type is one read off the answer path |
| `check-boot-order` | the Rust under `crates/` - the two declared composition roots for the order, every other file for whether it *calls* the pre-flight without being declared |
| `check-one-bound` | the Rust under `crates/`, for how many execution bounds each crate builds, plus which crates have a `src/main.rs` and are therefore a process |
| `check-bounded-wait` | the Rust in `xtask/src/compose.rs` and under `xtask/src/compose/`, for how many files can be blocked by a child process |
| `check-worktree-state` | the Rust under `crates/`, `xtask/` and `dev/`, and the shell under `nix/*.sh` - for every acquisition of a machine-shared filesystem root, and whether anything keys the path it builds |
| `check-conformance-bindings` | the Rust and the manifests under `crates/` - the golden matrix's `data_systems` registry against the crates holding a conformance binding |
| `check-catalog-opened-once` | the non-test Rust of every `crates/sutura-catalog-*/` crate and of `crates/sutura-bounded-read/`, chosen by directory-name prefix, with each `sutura-catalog-*` workspace member's `src/lib.rs` a file it must judge - for a path-based `std::fs` read, qualified or through `use std::fs`, outside the registered reads in the shared walk and in `sutura-catalog-wren`'s import |
| `check-refusal-coverage` | the Rust and snapshots under `crates/`, and one allow file per enrolled enum (`devco/refusals-unprovoked-allow`, `devco/startup-refusals-unprovoked-allow`, `devco/validation-refusals-unprovoked-allow` - an absent one means no exceptions). The enrolled set is a DECLARED list of three enums in `xtask/src/refusals.rs`, not every refusal-shaped enum in the tree |
| `check-feature-remedies` | the string literals under `crates/*/src/` and each crate's own `Cargo.toml` |
| `check-expect-thresholds` | every tracked `*.rs` |
| `check-examples` | the directories under `examples/`, and the Rust that reaches for one |
| `check-fuzz` | the fuzz crate's manifest, targets, seeds and the fuzz workflow - none of it under `docs/` |
| `check-claim-mutations` | `devco/claim-mutations/*.patch`, for whether each still `git apply`s against the work tree (#950) - none of it under `docs/` |
| `check-skills` | `.agents/skills/**` and the router - prose, and none of it under `docs/` |
| `check-scope` | the `justfile`, which no other gate reads |
| `check-inconclusive` | the `justfile`, `devenv.nix`, `flake.nix`, `nix/*.nix` and everything `crate::workflows::sources` walks - for what each venue does with exit 3 |
| `check-hook-tiers` | `.pre-commit-config.yaml` |
| `check-devenv-shell` | `devenv.nix` and every module its `imports` reach - which attributes assign a shell body, and whether the value goes through the wrapper ShellCheck reads |
| `check-workflows` | `.github/**`, against the outputs `flake.nix` declares - plus `devco/required-contexts` for which jobs gate, and `README.md`, `REUSE.toml` and `devco/scorecard-publication` for whether a badge's claim has a mechanism behind it |
| `check-version-bump` | `.github/workflows/version-bump.yml` - whether its release commit still formats the changelog, updates and stages `fuzz/Cargo.lock`, and runs the structural sweep before it commits (#1150) |

## Reads prose

Each of these reads at least one file such a diff can change.

| Gate | What it reads that a docs diff can change |
| --- | --- |
| `check-guidance` | every `.md`, `.nix`, `.yml`, `.yaml`, `.toml` and `.sh` in the tree, for stale phrases, a version beside a pinned name, contradicted claims, counts and cited task names; every published `.rs` file for cited task names only |
| `check-docs` | the nav, the links and the assets of the docs pages |
| `check-shipped-binaries` | the documented `cargo build --features` under `docs/**`, against the features `nix/shipped.nix` probes |
| `check-crap` | `docs/crap.md`, for the `cargo-crap` version `nix/crap.nix` pins |
| `check-gate-classification` | the two tables on this page |
| `check-venues` | `docs/where-identity-is-proven.md`, the venue map; it also reads `.github/workflows/ci.yml` |
| `check-prose` | Markdown, for a filler phrase or an emoji bullet; the phrase list is `xtask/src/prose/patterns.rs` |
| `text-hygiene`, `line-endings` | whitespace and CRLF in a page |
| `max-lines` | the line count of a page, against the line cap |
