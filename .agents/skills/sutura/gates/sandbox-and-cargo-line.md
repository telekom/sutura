# The sandbox and the cargo line

What `just validate` can see that nothing else can, and why a hand-written cargo line disagrees with the gate. Routed from `SKILL.md`.

## Only `just validate` counts as verified

It runs the nix checks, which build **their own copy of the tree** - the only way to catch a file
the build needs and that copy does not have. Every other command reads the real tree and cannot see
that class of bug.

Two ways to lose a file, both of which have happened:

- **The copy is GIT-DERIVED.** An untracked file is invisible to it, so a new module compiles under
  `cargo` and then does not exist in the sandbox. `git add -N` is enough.
- **`flake.nix`'s source filter drops things.** Its arms match a REPO-RELATIVE path. They used to
  match the absolute one, which made the whole `||` chain short-circuit to true - a nix source root
  IS `/nix/store/<hash>-source`, so the arm written for our own `nix/` directory matched every path
  in the tree and the filter dropped nothing. **So the rule `flake.nix` states is live rather than
  theoretical: any directory a build or a test reads has to be named there.**

**The blast radius is narrower than that sounds, and worth knowing before believing a green run:**
`clippy`, `doctest`, `fmt`, the xtask package and the release builds read the *filtered* copy, while
`nextest`, `hygiene`, `crap` and `api-docs` each set `src = ./.` and read the whole tree - which is
why the gates that inspect repo files are unaffected. It does not reach the dependency closure at
all: crane synthesises that from the manifests, so it does not move whatever the filter does.

**A check can also fail on an unmodified tree with nothing lost, and it cost a session before it
was named.** The checks decompress one dependency closure for their `target/`, and a build script
may have baked the absolute `$OUT_DIR` it ran in into the code it generated - `utoipa-swagger-ui`
does, into `include_bytes!` literals (a `rust-embed` `#[folder]` up to v9). A linux build
directory is `/build` for every derivation so the literal still resolves; a darwin one is
`/nix/var/nix/builds/nix-<pid>-<random>/`, so it resolves nowhere and a THIRD-PARTY crate fails to
compile in a check that changed nothing -
`just validate` red at `checks.nextest` before running a test, on `main`. `flake.nix`'s
`inheritedArtifacts` pairs every `cargoArtifacts` with `nix/purge-baked-out-dirs.sh`, which
regenerates output naming a directory it no longer sits in. **What it does not reach:** a generated
file naming some OTHER absolute directory, or a path written into a compiled artifact rather than
the output directory's bytes. The sibling `$unitDir/output` is also outside the search, but stale
directive bytes alone are not a broken compiler input: Cargo rewrites the previous literal
`OUT_DIR` in parsed directive values. The script header records the source, independent probe and
its limits, plus a closure scan whose detection time is NOT rebuild cost. None establishes general
relocation safety. The existing four-unit actual-script fixture checks the unit AND its fingerprint
and proves the `output`-only unit SURVIVES; it holds the detector's scope, not Cargo's rewrite.

**And that pairing was a SHAPE rather than a mechanism for as long as nobody asked.** One attrset
makes it hard to separate by accident and holds nothing against `//`, which updates one level deep:
a consumer binding `preBuild` after the pairing keeps the artifacts and loses the sweep, silently.
`check-warm-start` holds it now, and the unit it counts is the transferable part - a **taking**, one
binding of crane's own `cargoArtifacts`, not a line, a file or an occurrence of the word `purge`.
Measured on the tree that added it: 13 occurrences of that identifier across the `.nix` files and
**2 takings**, and two takings written on ONE line still count as two. Each is attributed to what
receives it (the constructor, or an `import`ed module that inlines the sweep itself), an
unattributed one is a refusal - `inherit cargoArtifacts;` included, which has no `=` for a binding
scan to find - and `preBuild` may be bound nowhere else **inside the artifact flow**, a scope
derived as the files naming either identifier rather than the whole tree, because an unrelated
module's legitimate `preBuild` is not this rule's business. **The warm start was the
route that never called the constructor at all**, and its own fix is by construction rather than by
gate: the sweep lives in `cargoWarmStart` after the export it resolves, so all five consumers get
it from one owner instead of three of them inheriting a purge from whichever ran first. **An
ordering is not a mechanism** - and neither is a position, so the gate reads the ORDER (the sweep
below the export) and the NAMES (the variable the sweep resolves against the variable the warmer
exports) rather than trusting either.

**A green `validate` is scoped to ONE TARGET, and that is the third way to lose code from it.**
`just ci` reads `builtins.currentSystem`, so a darwin host builds `checks.aarch64-darwin.clippy`
while CI builds `checks.x86_64-linux.clippy`. Same derivation function, same
`--workspace --all-targets --all-features -- -D warnings`, different target triple - so an item
behind `#[cfg(target_os = "linux")]` compiles to NOTHING locally and both verdicts are true at once.
`builders` is empty on a developer host and `extra-platforms` is `x86_64-darwin`, so
`.#checks.x86_64-linux.*` cannot be built here at all: its plan is ~900 derivations for a system
this machine refuses. **Measured at cost on `telekom/sutura#929`:** two compile errors in a
file-wide-gated test module reached CI's clippy leg while every local `validate` reported clippy
green, and the same file at that commit still passes `just lint` locally at exit 0 with zero
`error[E`. Caching was ruled out separately - the store held a valid output for that tree's darwin
clippy derivation, which makes those greens correct reports about a different target. **The fix is
not to remember it: gate the TESTS and never the module**, so type-checking (which is
target-independent) stays under the local gate and only `/proc` or an `ioctl` is Linux-only. And it
is not just clippy - `nextest`, `doctest` and `crap` read the same `cfg`, so nothing local judges a
whole-file-gated item.

**`flake.nix` cannot be fully modularised.** `apps.<name>`, the `packages = ` block and the
`checks = {` block must stay in it, because two xtask gates scan that file for them **textually**
and both fail closed on finding none. A `nix/` module holds what an app or a check *points at*,
never the declaration.

## Never hand-write the cargo line

`just lint` and `just test` ARE the gates' invocations. A hand-written line diverges:

The gate adds **`-D warnings`**, so a bare run turns a `restriction`-category finding into a
warning that a grep for `^error` does not see. It passes locally and fails the gate. (This shell's
bare `cargo` used to be a cranelift nightly while the gates ran on a separate stable toolchain, so
a hand-written line diverged twice; the stable/nightly split is gone, so that half no longer
applies - the shell's bare `cargo` IS what the gates and CI run.)

Another part of the shell environment still **follows cargo into other checkouts and breaks builds
there**: if a developer has opted into cranelift, `CARGO_UNSTABLE_CODEGEN_BACKEND` and
`CARGO_PROFILE_DEV_CODEGEN_BACKEND=cranelift` are set, and the two DuckDB path variables are
unscoped regardless. Measured, not theorised: a control build of a C++-linking crate from this
shell aborted with an uncaught foreign exception behind millions of unwind-table errors, because
cranelift's unwind tables cannot carry an exception across the C++/Rust boundary. The same suite is
green with the four unset. **A red run from this shell in another repo is unexplained until you
unset them.** No gate can see a build somewhere else, which is exactly why it is written down.

`just test-only '<nextest filterset>' [profile]` is `just test` handed a filterset (`-E`) and, with the optional
profile, a Cargo profile (`--cargo-profile`, so a hosted proof venue can align with `checks.nextest`'s `ci`
profile), with no doctest leg: use it for a kill table, one mutation per run, with `NEXTEST_PROFILE=nofailfast`
for a complete table. An empty filterset runs everything, and a filtered green verifies only what it selects
(`just validate` is the gate).

Whole-workspace mutation discovery needs `ci`: run 43609822119 recorded the existing deep-bound cell
`an_expression_chained_past_the_bound_is_not_planned` aborting under the default test profile before
any mutant ran. The profile correlation is a venue diagnosis, not proof that every deep leg is safe;
aligning with `checks.nextest` avoids that abort, and an abort is never kill credit. Bare `just test`
keeps the default profile and can still hit it.

`xtask/src/tasks/test_only.rs` holds that `test-only` carries no command of its own and compares `test`'s every non-comment line (the shebang included).

**Local Rust gates run on the shell's nightly cargo, matching CI.** The formatter, changed-package,
doctest and clippy hook entries run the same `cargo` as the corresponding `just` tasks - there is no
separate stable-toolchain indirection anymore, so a recipe cannot diverge from its hook. What holds that is
execution: the gate-entry regression in `xtask/src/hooks.rs` runs the `fmt`, `lint` and
`check-changed` recipe bodies against fake tools. `just test` is deliberately outside that
enumeration because executing its body would provision a database - there the line is held by
review.

**Pinned Nix routes do not require the dev shell.** `nix/run-gate.sh` probes host cargo (the
shell's nightly when one is active) and falls back to the pinned Nix check; it clears the two
inherited cranelift variables before the Nix route. The two push-tier checks - secret scanning and
the supply-chain gate - need no local Rust toolchain.
