# Why this file exists, since it is a fair question
# ------------------------------------------------
# It does one job that nothing else in the repo can: **it makes the build a function of
# pinned inputs instead of a function of the machine.**
#
# Concretely, three things depend on that:
#
#   1. Reproducible release artifacts. `nix build .#oci` yields the same image digest from
#      the same source, so "which build is running in production?" is answerable. A
#      Dockerfile gives you the same *recipe*, not the same *result* - `apt-get install`
#      resolves differently next Tuesday.
#   2. One toolchain definition, not two. The dev shell and the release build both read
#      `devco/rust-toolchain-nightly.toml` (the single pinned nightly). With a Dockerfile
#      alongside a devenv you have two places to bump a compiler and one of them will be
#      forgotten.
#   3. Cross-compilation without a cross-toolchain per developer. `nix build
#      .#sutura-aarch64-unknown-linux-gnu` works from an x86_64 host with no local setup,
#      which is what makes shipping both Linux architectures cheap rather than a project.
#
# What it does NOT do: it is not the development environment (that is devenv.nix, which
# this flake also exposes), and it is not required to hack on the code - plain `cargo
# build` works fine. It is required to *ship*.
#
# Cranelift: deliberately absent here. It is a development-only codegen backend (see
# Cargo.toml); CI and every shipped artifact use the default backend, because a bug that
# reproduces under one backend and not the other is a genuinely bad afternoon.
{
  description = "sutura - an identity-aware semantic data runtime for AI agents";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    crane.url = "github:ipetkov/crane";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    jscpd-src.url = "github:kucherenko/jscpd/v5.3.2";
    jscpd-src.flake = false;
    # The ADBC BigQuery driver, self-built from source so every release triple -
    # including the two static musl ones - gets a hermetic, reproducible native
    # driver (telekom/sutura#913). Apache-2.0. The Go driver's `go/pkg` facade
    # (c-shared, `-tags driverlib`) is what `adbc_driver_manager` dlopens.
    bigquery-adbc-src.url = "github:adbc-drivers/bigquery/go/v1.14.1";
    bigquery-adbc-src.flake = false;
    # The ADBC PostgreSQL driver (`c/driver/postgresql`, C++ over libpq), self-built
    # per release triple like the BigQuery one (telekom/sutura#913). Apache-2.0.
    # GitHub archives expand export-subst abbreviations that can grow at the same revision.
    arrow-adbc-src.url = "git+https://github.com/apache/arrow-adbc?ref=refs/tags/apache-arrow-adbc-24&shallow=1";
    arrow-adbc-src.flake = false;
  };

  outputs = { self, nixpkgs, flake-utils, crane, rust-overlay, jscpd-src, bigquery-adbc-src, arrow-adbc-src, ... }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        basePkgs = import nixpkgs {
          inherit system;
          overlays = [ (import rust-overlay) ];
        };
        pkgs = basePkgs // import ./nix/dev-tools.nix { pkgs = basePkgs; };

        # The source root as a string, so the filter below can match a REPO-RELATIVE path.
        # `./.` is the flake source, and in every build that is a store path - which is the
        # whole reason the filter cannot match on the absolute one. See the filter's header.
        srcRoot = toString ./.;

        src = pkgs.lib.cleanSourceWith {
          src = ./.;
          # Keep the toolchain file: crane's source filter drops non-Cargo files, and
          # without it the pin is invisible to the build. The single pin is
          # devco/rust-toolchain-nightly.toml.
          #
          # Keep `vendor/` WHOLESALE, and this is load-bearing rather than tidy: the vendored
          # crates are path dependencies or `[patch]` entries, so cargo has to read their manifests
          # to resolve the workspace at all, and crane's filter is written for first-party Rust and
          # drops both them and any non-Rust file they carry. Without this the build fails in
          # `cargo check` with "failed to read vendor/<crate>/Cargo.toml".
          #
          # Keep `crates/*/tests/**` WHOLESALE, and this one is the trap. crane keeps Cargo
          # inputs, which means `.rs`, `Cargo.toml` and `Cargo.lock` - so the golden suites'
          # committed `.snap` snapshots are dropped. insta reads those at RUN TIME, and
          # `checks.nextest` sets `INSTA_UPDATE = "no"` precisely so a missing snapshot FAILS
          # rather than being written and passed - so the symptom is every snapshot in the suite
          # reported absent at once, which reads as a catastrophe and is one deleted clause.
          # `just test` in the dev shell reads the real tree and would not notice, so `just ci`
          # is the only thing that catches it.
          #
          # **The corpus moved out from under this clause and the clause still carries the
          # snapshots.** The golden suite used to hold its own e-commerce catalog under
          # `crates/sutura-app/tests/fixtures`; it now reads `examples/single-player`, the same
          # directory the CLI example test reads. So the `examples/` clause below is load-bearing
          # for TWO test targets rather than one, and this clause is load-bearing for the
          # snapshots of both. Deleting either because "the fixtures moved" is exactly the
          # CI-only failure this block exists to warn about.
          #
          # THE RULE, because this filter has now bitten three times and each clause below is one
          # of them: **any directory a build or a test READS has to be named here.** crane keeps
          # Cargo inputs only, so everything else is absent from the sandbox while being present
          # in the dev shell - which makes this the one bug class local gates cannot see. The
          # three: the golden suites' snapshots under `crates/*/tests`, `defaults.yaml` under
          # `crates/*/src`, and `examples/` - the corpus BOTH `sutura-cli`'s example test and
          # `sutura-app`'s golden suite read. Adding a data directory means adding a clause, and
          # `just validate` is what proves it.
          #
          # Keep non-Rust files under `crates/*/src/**` for the same reason, one layer in, and
          # this one bit for real: `sutura-config` holds its defaults as `defaults.yaml` beside
          # the code and reads them with `include_str!`. crane dropped the file, so CI failed
          # with `couldn't read crates/sutura-config/src/defaults.yaml` while every local build
          # passed - `include_str!` resolves against the real tree in the dev shell and against
          # the FILTERED copy in a nix build. A data file next to the code that reads it is a
          # normal thing to write, so the filter has to expect it rather than the author having
          # to remember this. `.rs` still goes through crane's own filter below.
          #
          # EVERY ARM MATCHES THE REPO-RELATIVE PATH, and that is not style. Matching the
          # ABSOLUTE path is what made this filter inert for its whole life: a nix source root
          # IS `/nix/store/<hash>-source`, so `.*/nix(/.*)?$` - written for our own `nix/`
          # directory - matched EVERY path in the tree, `.*` absorbing the store prefix and
          # `/nix` landing on the store's own segment. The `||` chain then short-circuited to
          # true for everything, so the filter dropped NOTHING and every check depended on the
          # entire tree. Verified both ways, and the second half is why nobody caught it:
          # `builtins.match ".*/nix(/.*)?$" "/nix/store/deadbeef-source/justfile"` matches,
          # while the same regex against `/home/x/sutura/justfile` does not - from a working-tree
          # root it behaves exactly as intended, so no local experiment can show the bug.
          #
          # `builtins.match` is a WHOLE-STRING match. `.*/` was glue for "somewhere in the
          # path", and deleting the glue is the fix - not adding `^`, which was never missing.
          # `$` goes for the same reason: it read as an anchor and was never doing anything.
          #
          # Only the `nix` arm actually collided, checked one arm at a time against
          # `/nix/store/<hash>-source/justfile`, because `nix` is the only arm whose name is
          # also a segment of the store prefix - `store` would be the next. Anchoring all seven
          # is free (the kept file set is byte-identical to fixing that one arm alone, measured
          # over this tree) and puts the collision out of reach of the next arm somebody adds.
          #
          # `\\.` and not `\.`: inside a Nix `"…"` string `\.` is just `.`, so those two regexes
          # were spelling a wildcard while reading as a literal dot. Inert here - no sibling
          # file collides - and wrong the moment one does.
          #
          # WHAT THIS FILTER ACTUALLY REACHES, because the comment below used to overstate it in
          # both directions. What reads the filtered copy: `ciArtifacts`, the native and cross
          # release packages, `packages.xtask`, `checks.clippy` and
          # `checks.fmt`. What does not: `checks.nextest`, `checks.doctest`, `checks.hygiene`,
          # `checks.crap` and `checks.api-docs` each take `wholeTree` and read the whole tree, so this
          # filter never protected them and a prose edit re-runs all five by design, and `checks.helm-chart` and
          # `checks.postgres-linked-driver` read `wholeTree` too.
          #
          # It does NOT reach the dependency closure, which is the expensive half. crane builds
          # `sutura-deps` from a DUMMIFIED source it synthesises out of the manifests, so that
          # derivation is byte-identical either side of this fix - checked with
          # `nix-store -q --references` on each consumer, one `sutura-deps` before and the same
          # one after. What a prose edit used to cost was every filtered-src check's own compile
          # of our crates (clippy's is ~40 s warm here) plus the five unfiltered ones.
          filter = path: type:
            let rel = pkgs.lib.removePrefix (srcRoot + "/") (toString path); in
            (builtins.match "devco/rust-toolchain-nightly\\.toml" rel != null)
            || (builtins.match "vendor(/.*)?" rel != null)
            || (builtins.match "crates/[^/]+/tests(/.*)?" rel != null)
            || (builtins.match "crates/[^/]+/src(/.*)?" rel != null)
            || (builtins.match "crates/[^/]+/corpus(/.*)?" rel != null)
            || (builtins.match "examples(/.*)?" rel != null)
            # `xtask` is a repo-inspection tool, so its tests read repo files by design - and it
            # is `checks.nextest` that runs them, on `wholeTree`, so this arm is not what carries
            # them. It is here for `nix/*.nix` itself. `docs/` stays out by the file: it holds the
            # generated API pages and churns, and matching all of it would put every prose edit in
            # the derivation hash of each filtered-src check - see the blast radius above, which is
            # narrower than this comment used to claim, and which was zero until the arm below was
            # anchored.
            || (builtins.match "nix(/.*)?" rel != null)
            || (builtins.match "docs/crap\\.md" rel != null)
            # Keep `charts/` WHOLESALE, for the reason every arm above states in its own
            # words: any directory a build or a test reads has to be named here, and #149's
            # chart is neither Cargo input nor documentation - it is a `helm template` input
            # a later check will build a derivation over. Absent, `charts/` exists in git and
            # in the dev shell, and is an empty directory to every filtered-src derivation.
            || (builtins.match "charts(/.*)?" rel != null)
            || (craneLibFor system).filterCargoSources path type;
        };

        # The WHOLE tree, for the five checks that judge every file rather than the Rust ones -
        # `nextest`, `doctest`, `hygiene`, `crap` and `api-docs`. Each used to write `src = ./.` for itself.
        #
        # **It is a binding rather than five literals because of the NAME, and the name is
        # load-bearing.** `src` above is `lib.cleanSourceWith` with no `name`, which defaults to
        # `source`, so every filtered-src derivation unpacks into `/build/source`. A bare `./.` is
        # the flake source, whose store path already carries its own hash in the name, so those
        # derivations unpacked into `/build/<hash>-source` instead - a DIFFERENT absolute path for
        # the same tree.
        #
        # That mattered because a build script may bake an absolute path into generated code, and
        # one here does - `utoipa-swagger-ui`, whose generated `embed.rs` names its own `$OUT_DIR`
        # in `include_bytes!` literals (a `rust-embed` `#[folder]` up to v9), which arrives in
        # these checks by decompressing `sutura-deps`. Under one source-root name a linux check
        # reuses that literal successfully; under two it did not, and `checks.nextest` failed in a
        # THIRD-PARTY crate while `checks.clippy` passed on the same tree.
        # `nix/purge-baked-out-dirs.sh` carries the whole failure and both build roots.
        #
        # `filter` is the trivial one, so nothing is dropped - the whole point of these five is
        # that nothing is. But **agreement is no longer the mechanism**: see the two limits.
        #
        # **TWO LIMITS, and the first is the one to read before believing this bought anything
        # else.** It is NOT what makes these four checks reuse `sutura-deps`: they decompress that
        # artifact and then compile the closure anyway - `tokio`, `ring`, `rustls`, `arrow`,
        # `parquet` - and the green run after this change still compiles 80 crates, now under
        # `/build/source`. Whatever discards the artifact is something else and is untouched here,
        # so the `nextest spent 57 minutes compiling` note further down is NOT explained by this.
        # What changed is only that a recompile of a crate with a baked path now succeeds.
        # **Second, and it is why the name stopped being load-bearing:** a darwin build directory
        # is `/nix/var/nix/builds/nix-<pid>-<random>/`, unique per derivation, so the roots cannot
        # be made to agree there AT ALL - and while agreement WAS the mechanism, `just validate`
        # exited 1 at `checks.aarch64-darwin.nextest` on an unmodified tree, before a single test
        # ran. That is #325's F9, and `inheritedArtifacts` below is what fixes it: whatever baked a
        # build root is regenerated rather than required. The `name` stays because it costs nothing
        # and changing it would rehash every check for no gain.
        wholeTree = pkgs.lib.cleanSourceWith {
          src = ./.;
          name = "source";
          filter = _path: _type: true;
        };

        # The single pinned toolchain as a package, for the tools that need `cargo` on PATH
        # rather than a crane derivation around it: an app's wrapper, the api-docs child, the
        # dev shell. One toolchain, nightly, exactly what every gate and every build use.
        toolchain = (import ./nix/toolchains.nix { rustPkgs = pkgs; }).nightly;

        # The pinned cargo, for the one workflow that has to touch Cargo.lock.
        cargoWrapper = import ./nix/cargo-wrapper.nix { inherit pkgs toolchain; };

        # WRITES the API pages - into the ignored `docs/api/`, for `just api` - and `checks.api-docs` below is the gate that proves they generate: the two
        # must run one flag list, which is why one file defines the writer. In `nix/api-docs.nix` because this file was at
        # the 1000-line limit `cargo xtask max-lines` enforces; that module's header carries the
        # rest, including why the seam is here rather than at the checks.
        apiDocsWriter = import ./nix/api-docs.nix { inherit pkgs toolchain; };
        fuzzRunner = import ./nix/fuzz.nix { inherit pkgs toolchain; };
        fuzzCompileRunner = import ./nix/fuzz-compile.nix { inherit pkgs toolchain; };

        # The one crane lib, over the one pinned nightly toolchain: the native build, the cross
        # builds, every gate and every shipped artifact all run the same compiler.
        craneLibFor = sys:
          (crane.mkLib pkgs).overrideToolchain toolchain;

        # Native build: what `nix build` and `nix flake check` use.
        craneLib = craneLibFor system;

        # The copy/paste detector (issue #474); body in nix/jscpd.nix.
        jscpd = import ./nix/jscpd.nix { inherit pkgs craneLib inheritedArtifacts; src = jscpd-src; };

        # The meetup deck as a static site; body in nix/slides.nix.
        slides = import ./nix/slides.nix { inherit pkgs; };

        # The workflow parser, including hash-pinned upstream support for `concurrency.queue`.
        actionlint = import ./nix/actionlint.nix { inherit pkgs; };

        # The text formatter, with its Markdown, TOML and YAML plugins pinned rather than fetched
        # from a URL at run time; body and argument in nix/dprint.nix.
        dprint = import ./nix/dprint.nix { inherit pkgs; };

        # The DuckDB the local Warehouse adapter mounts as its ADBC driver, resolved by the SAME file
        # devenv.nix imports so the dev shell and CI cannot open two different libduckdbs.
        duckdb = import ./nix/duckdb.nix { inherit pkgs; };
        postgresTier = import ./nix/postgres-tier.nix { inherit pkgs; };
        # TPC-H generated from the pinned DuckDB with its `tpch` extension linked in, one derivation
        # per scale factor (`nix/tpch-data.nix`), failing the build unless the row counts are the
        # specification's.
        tpchData = import ./nix/tpch-data.nix { inherit pkgs; };

        # The refusal-rate measurement at one scale. The served binary is the shipped one, so the
        # latencies are a release build's. Not `exec`'d, so the trap that stops a tier this run
        # started still fires.
        tpchRefusalRate = scale: {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-tpch-refusal-rate-sf${toString scale}" ''
            set -euo pipefail
            export PATH="${shipped.nativeBinaries.sutura}/bin:${postgresTier.tier}/bin:${postgresTier.package}/bin:${pkgs.python3}/bin:$PATH"
            export SUTURA_POSTGRES_ADBC_DRIVER="${postgresAdbcHostDriver}"
            export SUTURA_DUCKDB_ADBC_DRIVER="${duckdbHostDriver}"
            # `nix/with-tier.sh`'s Postgres arm without its ClickHouse one, which this corpus never reads.
            rc=0
            sutura-postgres-tier status >/dev/null 2>&1 || rc=$?
            if [ "$rc" = 1 ]; then trap 'sutura-postgres-tier stop || true' EXIT; fi
            sutura-postgres-tier start
            python3 ${./nix/tpch-refusal-rate.py} --corpus ${./nix/tpch} --data ${tpchData.tpchSf scale} "$@"
          '');
        };
        # `sutura-dev agree`: the one comparison policy of two answers (`dev/src/agree.rs`), behind
        # the default-off `agreement` feature, so the across-nodes acceptance judges with it and
        # with no second copy. Built on `ciArtifacts` as `packages.xtask` is. Nothing ships it.
        suturaDevAgree = craneLib.buildPackage (ciArgs // inheritedArtifacts ciArtifacts // {
          pname = "sutura-dev";
          cargoExtraArgs = "--package sutura-dev --features agreement";
          doCheck = false;
          meta.mainProgram = "sutura-dev";
        });

        # TPC-H across nodes against one node, in four NixOS VMs (`telekom/sutura#828`) -
        # `nix/tpch-across-nodes.nix` says what it observes and what it does not. The served binary
        # is the shipped one, so the times are a release build's. A function of the scale; SF10 is
        # the first published scale that splits both tables, and `apps.tpch-across-nodes` is it.
        #
        # AN APP AND NOT A CHECK, for two reasons that are both gates. `just ci` builds every check
        # and this adds a VM test of about 13 minutes at SF10 (runs 42342552818 and 42343995219 of
        # `.github/workflows/tpch-across-nodes.yml`). And `check-workflows` refuses a literal `nix
        # build` of anything but a check in a pull-request workflow, which this one is. The app
        # holds the test as a dependency, so it is built before the script runs and a failed
        # test leaves nothing to copy. A stub on any other system, for `multi-node`'s reason.
        tpchAcrossNodes = scale:
          let
            test = import ./nix/tpch-across-nodes.nix {
              inherit pkgs scale;
              sutura = shipped.nativeBinaries.sutura;
              postgresDriver = postgresAdbcHostDriver;
              duckdbDriver = duckdbHostDriver;
              agree = suturaDevAgree;
              inherit (tpchData) cli;
              data = tpchData.tpchSf scale;
              inherit (tpchData) dimensions;
              corpus = ./nix/tpch;
            };
          in
          {
            type = "app";
            program = builtins.toString (
              if system == "x86_64-linux" then
                pkgs.writeShellScript "sutura-tpch-across-nodes-sf${toString scale}" ''
                  set -euo pipefail
                  if [ "$#" -ne 2 ] || [ "$1" != --out ]; then
                    echo 'usage: nix run .#tpch-across-nodes -- --out DIR' >&2
                    exit 2
                  fi
                  mkdir -p "$2"
                  cp -L ${test}/results.json ${test}/ranges.md "$2"/
                ''
              else
                pkgs.writeShellScript "sutura-tpch-across-nodes-not-on-${system}" ''
                  echo 'only x86_64-linux runs the VM test' >&2
                  exit 1
                ''
            );
          };

        # The ClickHouse execution venue, on Postgres's pattern: `checks.nextest` and `just test`
        # start the same script, so the golden matrix's `clickhouse` cells execute in both.
        clickhouseTier = import ./nix/clickhouse-tier.nix { inherit pkgs; };

        # The identity provider's CI venue, on the same pattern and from the same one file the
        # `keycloak-tier` app runs, so the sandbox and a developer's shell cannot drift.
        keycloakTier = import ./nix/keycloak-tier.nix { inherit pkgs; };


        # The CRAP gate's two tools, from the SAME file devenv.nix imports so the dev shell and
        # CI cannot score with two different versions. See nix/crap.nix for which one comes from
        # nixpkgs, which is a hash-pinned prebuilt, and why.
        crap = import ./nix/crap.nix { inherit pkgs; };

        commonArgs = {
          inherit src;
          # Named explicitly: the root manifest is a virtual workspace with no [package],
          # so crane cannot infer these and would fall back to a placeholder - which shows
          # up as derivations called `cargo-package-*` and makes a build log say nothing
          # about what it built.
          pname = "sutura";
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).workspace.package.version;
          strictDeps = true;
          # .cargo/config.toml routes EVERY target through clang + lld, the two apple ones included, and the
          # Nix sandbox has neither unless we say so: linking differently here than in the dev shell is the drift.
          nativeBuildInputs = [ pkgs.clang pkgs.lld ];
          # `buildInputs` and not `nativeBuildInputs`: a library the built artifact links against,
          # not a tool that runs during the build, and `strictDeps = true` above makes the
          # distinction load-bearing rather than stylistic. `libiconv` is what `-liconv` resolves to
          # on a mac, where rustc emits it for every link and nix keeps it out of the SDK.
          buildInputs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isDarwin [ pkgs.libiconv ];
          # Put `vendor/` back REAL after crane dummifies the tree for `buildDepsOnly`, and this is
          # the trap behind `[patch.crates-io]`: crane stubs every crate it finds, vendored ones
          # included, so a patched crate with REGISTRY dependents (datafusion-physical-plan, which
          # a dozen datafusion crates import) becomes an empty `lib.rs` they then fail to compile
          # against. `sutura-deps` exits 101, and the rustc error sits above the 25 log lines CI
          # shows. A vendored crate only path crates import was stubbed harmlessly, since its
          # importers were stubs too. `./vendor`, not `src`, so the dependency build is keyed on
          # the vendored sources alone. Limits: any `vendor/` edit rebuilds the whole dependency
          # closure; only a `buildDepsOnly` built from these args gets it, and every other crane
          # call built from them carries it as an env var nothing reads; the vendored crates
          # compile in the dependency build. GitHub Actions run 51393562822 shows the final
          # `sutura-<triple>` derivation of each `cross-link` leg recompiling a registry crate,
          # `libmimalloc-sys`, after unpacking the dependency artifacts (370 `Compiling` lines on the
          # x86_64 musl leg). The same log shows `arrow-ipc` and `datafusion-physical-plan`, both
          # vendored, recompiled there.
          extraDummyScript = ''
            rm -rf $out/vendor
            cp -r ${./vendor} $out/vendor
          '';
          # The mounted DuckDB ADBC driver every DuckDB cell opens (`nix/duckdb.nix`). A run-time path
          # nothing links: only the NATIVE args carry it, and the cross builds link the archive.
          # The allocator's security defines, read from `.cargo/config.toml` (`nix/mimalloc.nix`). The
          # per-target C flags are added where the target is known, in `nix/shipped.nix`.
        } // duckdb.env // mimalloc.env;

        # The shipped binary carries its own dependency list: `cargo auditable` adds one ELF
        # section naming the crates it was really built from, and `syft` reads it back out - so the
        # SBOM cannot drift from the artifact, because it is inside it. `nix/auditable.nix` carries
        # the argument for embedding rather than generating a sidecar, and the two correctness
        # notes: why the profile flag is computed rather than taken from crane's helper, and why
        # the tool goes on the final build and never on the args `buildDepsOnly` reads.
        auditable = import ./nix/auditable.nix { inherit pkgs; };

        # The licensing gate and the tool it runs, from one expression so `checks.reuse` and
        # `apps.reuse` cannot resolve to two versions. `src = ./.` and NOT the filtered source:
        # this gate judges every file, and crane's filter keeps only Cargo inputs - against it the
        # check would pass having read a fraction of the tree. `nix/reuse.nix` carries the rest,
        # including what the check cannot catch.
        licensing = import ./nix/reuse.nix { inherit pkgs; src = ./.; };

        # The chart's own gate (#149 branch 1): `helm` and `kubeconform`, pinned, over
        # `charts/sutura`. `wholeTree` for `reuse`'s reason - this reads no Cargo input, and
        # crane's own `src` above drops anything outside its filter's arms.
        chart = import ./nix/helm-chart.nix { inherit pkgs; src = wholeTree; };

        # The two profiles we ship.
        #
        # `release` is the default and is cheap to build on purpose (thin LTO, 16 codegen
        # units). `release-performance` adds fat LTO and a single codegen unit: minutes
        # slower, for a binary worth shipping only once throughput has been measured. Both
        # are declared in Cargo.toml; this is where they become build targets.
        releaseArgs = commonArgs // { CARGO_PROFILE = "release"; };

        # Dependencies, compiled ONCE and reused by the build and by every check. This is
        # ONE dependency closure for everything CI does except ship a binary, at opt-level 0.
        #
        # Measured, on the run that first got there: `nextest` spent 57 minutes compiling to run
        # **1.567 seconds** of tests, because every test binary links DataFusion, Arrow and
        # DuckDB. At this profile the same check builds and runs in 1 min 5 s. Our own crates are
        # small; the minutes were all dependencies, which is exactly what opt-level 0 on the
        # closure addresses.
        #
        # Named in BOTH places, and that is half the fix. `clippy`, `nextest`, `doctest` and
        # `crap` were built from `commonArgs`, which sets no `CARGO_PROFILE`, while the artifacts
        # they inherited were built as `release`. Cargo stores artifacts per profile and the two
        # derivations are provably different - `pkb4gj15` against `v7whyzp6f` - so a check could
        # not reuse deps built under the other profile. `nix eval` now shows one drv hash across
        # every consumer.
        #
        # There is deliberately no second, smaller closure. An `xtask`-only one was tried: it
        # made `checks.hygiene` standalone-cheap but gave CI two dependency builds and two cache
        # entries for one dependency set, which is the opposite of what a shared cache is for.
        # At opt-level 0 the full closure is cheap enough that scoping it buys less than the
        # duplication costs.
        #
        # `release` stays for the shipped binary and the cross artifacts - the only place an
        # optimised build is worth paying for.
        ciArgs = commonArgs // { CARGO_PROFILE = "ci"; };
        # `doCheck = true` STATED and not defaulted, which `cargo xtask check-warm-start` requires
        # of every `buildDepsOnly`: that pass is a SECOND codegen of the whole closure, and here it
        # is earned - `checks.nextest` builds a test binary per crate, so the dev-dependency
        # artifacts it caches are ones that check would otherwise compile itself. `nix/jscpd.nix`
        # carries the measurement for the other answer, where nothing consumes them.
        # `--all-features` MATCHES WHAT THE CONSUMERS ASK FOR, and that is the whole point: `clippy`,
        # `nextest` and `doctest` each pass `--all-features`, while this dependency build did not - so
        # every feature-gated dependency fell outside the shared artifacts and was recompiled by each
        # consumer. Measured before this line existed: `checks.nextest` recompiled 67 third-party
        # crates every run while `clippy` recompiled none. The cost is a larger artifact, which is a
        # real trade against a cache that is already over its allocation - so this is the change to
        # re-measure first if the hit rate moves the wrong way.
        ciArtifacts = craneLib.buildDepsOnly (
          ciArgs
          // {
            doCheck = true;
            cargoExtraArgs = "--workspace --all-features";
          }
        );


        # ARTIFACTS BUILT IN ANOTHER DERIVATION, AND THE ONE THING THAT MAKES THEM SAFE TO INHERIT,
        # as a single attrset - so a consumer cannot take the artifacts without the regeneration.
        # A build script in this closure bakes the absolute `$OUT_DIR` it ran in into the code it
        # generates, and a darwin build directory is per-derivation, so the inherited literal names
        # nothing. `nix/purge-baked-out-dirs.sh` carries the measured failure - `just validate` red
        # at `checks.nextest` on an unmodified tree - the detector, its cost and what it misses; it
        # is a tracked `.sh` rather than a string here so `just lint-workflows` shellchecks it.
        # NOT folded into `commonArgs`: `buildDepsOnly` inherits nothing, so the sweep would be a
        # no-op in the producer while moving `sutura-deps`' hash and rebuilding ~80 crates for it.
        #
        # HELD BY `cargo xtask check-warm-start` RATHER THAN BY THE SHAPE OF THIS BINDING, which is
        # #336: one attrset makes the pairing hard to separate by accident and holds nothing at all
        # against `//`, which updates one level deep - a consumer binding `preBuild` after this one
        # loses the sweep with no error and nothing red. That gate reads every binding of
        # `cargoArtifacts` in every nix file, attributes each to whatever receives it, and refuses a
        # second `preBuild` anywhere: a phase this file does not own is exactly the shape that
        # displaces this one. A `preBuild` needed for another reason therefore composes HERE, where
        # it runs beside the sweep instead of in place of it.
        inheritedArtifacts = artifacts: {
          cargoArtifacts = artifacts;
          preBuild = builtins.readFile ./nix/purge-baked-out-dirs.sh;
        };

        # What a BARE cargo needs to build this workspace (the linker, the libraries an app
        # inherits from nothing, and the warm start that reuses the dependency closure). In
        # `nix/cargo-env.nix` because this file was at the 1000-line limit; that module's header
        # carries the reasoning. `cargoVendorDir` is crane's vendor dir for `ciArgs`, so an app
        # resolves out of the SAME registry the artifacts were built against.
        inherit (import ./nix/cargo-env.nix {
          inherit pkgs duckdb;
          cargoArtifacts = ciArtifacts;
          cargoVendorDir = craneLib.vendorCargoDeps ciArgs;
        }) cargoLinkEnv cargoWarmStart;

        # `fuzz/`'s OWN vendor directory, for the one thing `checks.hygiene` and `checks.nextest`
        # need it for: `check-boundaries` reads `fuzz/Cargo.toml`'s graph as a second, DECLARED
        # cargo workspace (`xtask/src/boundaries/second_workspace.rs`, `telekom/sutura#863`), and
        # the network-isolated sandbox has no registry to resolve `libfuzzer-sys` from -
        # `cargoVendorDir` above is crane's vendor dir for the ROOT lock only, and never contains
        # it. Vendored separately rather than merged into the same directory: the two lockfiles can
        # pin different versions of a shared crate, and one combined `[source]` block can only point
        # `crates-io` at one directory. `xtask/src/main.rs`'s `run_cargo_metadata` is the other half
        # - it points `CARGO_HOME` at this directory for a satellite manifest ONLY, and only when
        # this variable is set, so a developer's shell (which sets nothing here) keeps resolving
        # fuzz's graph over the network exactly as it does today.
        fuzzVendorDir = craneLib.vendorCargoDeps { src = ./fuzz; };

        # What the allocator's build script reads from the environment: the security defines, and
        # per target the C flags that differ from upstream's. In `nix/mimalloc.nix`.
        mimalloc = import ./nix/mimalloc.nix { inherit (pkgs) lib; };

        # WHAT A RELEASE PUBLISHES: the shipped binaries, the cross matrix over them, and the
        # images. In `nix/shipped.nix` - it was fourteen lines under this cap when taken out,
        # and #111 adds a SECOND shipped executable; that module's header carries the reasoning,
        # incl. why `binaries` is a LIST rather than a `--package` per derivation.
        #
        # `apps.<name>`, the `packages = ` block below and the `checks = {` block after it all
        # stay HERE, because `xtask/src/pins.rs` and `xtask/src/workflows.rs` scan this file for
        # them textually and both fail closed on finding none. A module holds what a package or a
        # check POINTS AT, never the declaration.
        shipped = import ./nix/shipped.nix {
          inherit pkgs nixpkgs system crane rust-overlay craneLib commonArgs
            inheritedArtifacts auditable mimalloc adbcDrivers postgresAdbcDrivers duckdbAdbcDrivers clickhouseAdbcDrivers postgresTier
            postgresAdbcHostDriver duckdbHostDriver wholeTree;
          inherit (commonArgs) version;
        };

        inherit (shipped) binaries crossPackages imageTargets;

        # The ADBC BigQuery driver packages, some binding-visible here so `packages.*`, a `checks`
        # entry and every SHIPPED artefact's link point at the same triples: the four release
        # triples, and a darwin host's own. `shipped` above reads this for the `c-archive` half - a
        # release artefact carries its own driver.
        adbcDrivers = import ./nix/bigquery-adbc-drivers.nix {
          pkgs = pkgs;
          bigqueryAdbcGoSource = "${bigquery-adbc-src}/go";
          buildDriver = import ./nix/bigquery-adbc.nix;
        };

        # The ADBC PostgreSQL driver packages, the same four triples. A separate set, not merged
        # into `adbcDrivers`, because `checks.adbc-driver-bigquery` counts that set's values.
        postgresAdbcDrivers = import ./nix/postgres-adbc-drivers.nix {
          inherit pkgs;
          src = arrow-adbc-src;
        };

        # The ADBC DuckDB driver archives, the same four triples and a separate set for the same
        # reason. No source input: `nix/duckdb-adbc.nix` says why nixpkgs' `duckdb` is the driver.
        duckdbAdbcDrivers = import ./nix/duckdb-adbc-drivers.nix { inherit pkgs; };

        # The ADBC ClickHouse driver, the same four triples and a separate set for the same reason,
        # and this host's own build beside it: the mounted driver for `checks.nextest` and the dev
        # shell, where no archive is linked (only the musl triples link one).
        clickhouseAdbcDrivers = import ./nix/clickhouse-adbc-drivers.nix { inherit pkgs crane; noArtifacts = inheritedArtifacts null; };
        clickhouseAdbcHost = import ./nix/clickhouse-adbc.nix {
          inherit pkgs crane;
          noArtifacts = inheritedArtifacts null;
          crossSystemName = system;
        };
        clickhouseAdbcHostDriver = "${clickhouseAdbcHost}/lib/libadbc_driver_clickhouse${pkgs.stdenv.hostPlatform.extensions.sharedLibrary}";

        # The PostgreSQL driver THIS host mounts - for `checks.nextest` and the dev shell, where no
        # archive is linked (only the musl triples link one). Every `kind: postgres` source is
        # answered over ADBC, so the tier-backed cells need a driver wherever the tier runs; on
        # darwin this is the one build of it, on linux the native gnu one.
        postgresAdbcHost = import ./nix/postgres-adbc.nix {
          inherit pkgs;
          src = arrow-adbc-src;
          crossSystemName = system;
        };
        postgresAdbcHostDriver = "${postgresAdbcHost}/lib/libadbc_driver_postgresql${pkgs.stdenv.hostPlatform.extensions.sharedLibrary}";
        # The DuckDB this host mounts, from the one file the dev shell reads (`nix/duckdb.nix`), so a
        # Nix build of the binary and `devenv.nix` cannot open two different libduckdbs.
        duckdbHostDriver = duckdb.env.SUTURA_DUCKDB_ADBC_DRIVER;

        # #149 branch 5's runner - `nix/kind-smoke.nix` carries what it proves and what it does
        # not. `shipped.localImages.oci` is the SAME native image `nix build .#oci` builds, so
        # this loads the one a developer would, not a second build of it.
        kindSmokeRunner = import ./nix/kind-smoke.nix {
          inherit pkgs;
          chartHelm = chart.helm;
          ociImage = shipped.localImages.oci;
        };

      in
      rec {
        # WHAT `nix build .#<name>` OFFERS, and every name in it but `xtask` comes from
        # `nix/shipped.nix`'s `binaries` list rather than from a line here:
        #
        #   * `sutura`, `sutura-operator`                     - the native release binaries
        #   * `<binary>-performance`                          - the same, fat LTO
        #   * `<binary>-<triple>`, plus `-performance` and `-ci` siblings - the cross matrix
        #   * `oci`, `oci-operator`, and `-performance` siblings - the local Linux images
        #   * `oci-<key>`, `<key>` being `<triple>` or `operator-<triple>` - one per shipped artifact
        #   * `<binary>-<feature>-<triple>-ci`                - the feature-on link probes
        #   * `feature-probes-<triple>`                       - which of those exist, as a file
        #   * `<binary>-all-features-<musl-triple>-performance-probe` - #685 step 1: every
        #     optional feature, fat LTO, on musl - not a shipped artefact either
        #
        # The HTTP surface is `sutura serve`, folded into `sutura` by `github.com/telekom/
        # sutura#685` step 2 - `sutura-serve` used to be a second entry here. `sutura-operator`
        # is the second entry now, shipped as `sutura` is
        # (`docs/adr/20261030193029-operator-sizes-the-worker-pool.md`, Decision 15).
        # `docs/serving.md` is where the deployment shape lives. The probes and their manifests
        # are the entries here that are NOT shipped artifacts - see `probeFeatures`.
        packages = crossPackages // shipped.ociImages // shipped.nativeBinaries
          // shipped.localImages // shipped.featurePackages // shipped.probeManifests
          // shipped.allFeaturesProbes // shipped.linkedDriversTests // {
          default = shipped.nativeBinaries.sutura;

          # This host's mounted PostgreSQL ADBC driver, so the dev shell names the SAME derivation
          # `checks.nextest` carries (`devenv.nix`'s `SUTURA_POSTGRES_ADBC_DRIVER`).
          adbc-driver-postgresql-host = postgresAdbcHost;
          # And this host's mounted ClickHouse driver, for the same reason.
          adbc-driver-clickhouse-host = clickhouseAdbcHost;

          slides = slides;

          # The npm advisory scanner `security-audit.yml` runs over the deck's lock.
          osv-scanner = pkgs.osv-scanner;

          # The Pulumi CLI, as a package as well as an app, so `nix build .#pulumi` works from CI.
          pulumi = pkgs.pulumi;

          # The copy/paste detector, as a package as well as an app. This is the SAME derivation
          # `checks.hygiene` carries on `nativeBuildInputs` and `apps.jscpd` points at, so CI, the
          # `nix run .#jscpd` route and the dev shell all see one jscpd - the pinned `jscpd-src`
          # build from `nix/jscpd.nix`. The devenv module references this attribute so the
          # local shell cannot resolve a different engine than the sandbox attests with.
          jscpd = jscpd;

          # `ciArtifacts` on its own, so a job can realise and publish exactly the shared
          # dependency closure without also compiling a first-party binary (#980, #981): every
          # other package below INHERITS this same artifact rather than rebuilding it, so building
          # any of them would realise it as a side effect too, but a caller that wants ONLY this
          # closure - `pr-cache`'s PR-scoped publish, the main-push writer - names it directly.
          deps = ciArtifacts;

          # The dependency closures under what the jobs after `ci` build, each on its own so
          # `cachix-push.yml`'s `downstream-deps` job publishes them without compiling a
          # first-party crate on top: the native `-ci` one `bigquery-driver-check` links, the
          # native release one under `.#oci` that `kind-smoke` loads, and the musl release one the
          # demo container runs. Nothing published them before, so each of those jobs compiled its
          # closure from source on every run. `.cargoArtifacts` of a real package rather than a
          # second `buildDepsOnly`, so each is that package's own input by construction.
          deps-native-ci = crossPackages."sutura-${shipped.hostRustTarget}-ci".cargoArtifacts;
          deps-native-release = shipped.nativeBinaries.sutura.cargoArtifacts;
          deps-musl-release = crossPackages.sutura-x86_64-unknown-linux-musl.cargoArtifacts;
          # The release checks also build both ARM targets; the CI-profile cache is distinct.
          deps-aarch64-gnu-release = crossPackages.sutura-aarch64-unknown-linux-gnu.cargoArtifacts;
          deps-aarch64-musl-release = crossPackages.sutura-aarch64-unknown-linux-musl.cargoArtifacts;

          # The gate binary on its own, so CI can run the `classify` app with
          # nothing but `nix` on the runner.
          #
          # `ciArtifacts`: this binary is what CI's `classify` app runs, and
          # `classify` is the FIRST step, so on a cold cache whatever it waits for is on the
          # critical path before the pipeline can decide what to run. That step was 23.9 minutes
          # on the push that added the engine. At opt-level 0 it is a fraction of that, and it is
          # the same closure every gate uses rather than a second one.
          xtask = craneLib.buildPackage (ciArgs // inheritedArtifacts ciArtifacts // {
            # Keep workspace manifests, with real sources for the two crates linked here.
            cargoVendorDir = craneLib.vendorCargoDeps ciArgs;
            src = craneLib.mkDummySrc (ciArgs // {
              extraDummyScript = ciArgs.extraDummyScript + ''
                rm -r $out/xtask $out/dev
                cp -r ${./xtask} $out/xtask
                cp -r ${./dev} $out/dev
                cp --remove-destination ${./Cargo.toml} $out/Cargo.toml
              '';
            });
            pname = "xtask";
            cargoExtraArgs = "--package xtask";
            doCheck = false;
            meta.mainProgram = "xtask";
          });

        }
        // adbcDrivers // postgresAdbcDrivers // duckdbAdbcDrivers // clickhouseAdbcDrivers
        // pkgs.lib.optionalAttrs (system == "x86_64-linux") {
          # Dependency input only; the sign-in test remains in ordinary CI.
          deps-postgres-kerberos-ci = shipped.linkedDriversTests.adbc-postgres-kerberos-x86_64-unknown-linux-musl-test.cargoArtifacts;
        };

        # `nix flake check` IS the gate. Every entry reuses `cargoArtifacts`, so the
        # dependency tree is built once for the whole set, not once per check.
        # Deliberately does NOT include the package: `nix flake check` runs its entries in
        # arbitrary order, and the release build must come AFTER lints and tests, not
        # alongside them. CI builds the package as an explicit later step. The single
        # exception is `adbc-driver-bigquery` below - it only has to not break, and the
        # reviewer found nothing in CI realised it, so it earns a slot here.
        checks = {
          # The deck builds on every pull request that `docs.yml` starts, and `docs.yml` publishes
          # this same output. A check and not only a package, because ordinary CI may build a
          # `checks.` output and refuses any other literal `nix build`.
          slides = slides;

          # The self-built ADBC BigQuery driver, as a gate with a REAL venue: the
          # reviewer found nothing in CI realised these packages, so a broken driver
          # would sail a green PR. `nix flake check` realises this derivation, which
          # has each cross-triple `libadbc_driver_bigquery.so` build (four, and a darwin
          # host's own) as an input and fails if any of them is missing. This is the one
          # place the driver has to build before a PR can be green.
          #
          # **It was fail-open and the message was the tell.** The first shape looped
          # over `$buildInputs` and then printed a literal "all four triples built",
          # so `buildInputs = [ ]` exited 0 over zero drivers - and so does any
          # expected count DERIVED from the same list (`0 -eq 0`). The floor is
          # therefore a literal: four is what `nix/bigquery-adbc-drivers.nix`
          # declares (five on a darwin host, which also builds its own), and a
          # further triple has to fail here until somebody bumps it,
          # which is the right amount of friction for a release-artefact set.
          # `attrValues` rather than four hand-written attribute names so this gate
          # cannot name a driver the driver file no longer builds.
          #
          # **BOTH driver shapes, since `telekom/sutura#929`'s sixth finding.** Each
          # triple builds a `.so` for a mounted driver AND a `.a` the published
          # artefact links in, and a gate asserting one of two would leave the
          # release half unmeasured - the archive is the ONLY route the two static
          # musl artefacts have. `crates/sutura-adbc/build.rs` refuses an
          # archive-less directory, so an absent `.a` would fail a release build
          # rather than ship a mounted fallback; this is the cheaper place to find
          # out, on every pull request and on every system.
          #
          # **The limit, beside the claim: this LOADS nothing.** It is a
          # file-existence test plus a literal count, so it establishes that each
          # triple's two files build and no more - a driver that builds and
          # cannot be opened passes here. The venue that RUNS one is `ci.yml`'s
          # `bigquery-driver-check` job (`bash nix/bigquery-driver-check.sh`,
          # `sutura doctor` against the release artefacts), and it is
          # `x86_64-linux` only.
          adbc-driver-bigquery = pkgs.runCommand "adbc-driver-bigquery-check" {
            buildInputs = builtins.attrValues adbcDrivers;
            declared = if pkgs.stdenv.hostPlatform.isDarwin then 5 else 4;
          } ''
            found=0
            for d in $buildInputs; do
              for shape in so a; do
                test -f "$d/lib/libadbc_driver_bigquery.$shape" \
                  || { echo "missing libadbc_driver_bigquery.$shape in $d" >&2; exit 1; }
              done
              found=$((found + 1))
            done
            test "$found" -eq "$declared" \
              || { echo "built $found ADBC driver triples and this system declares $declared" >&2; exit 1; }
            mkdir -p "$out"
            printf '%d ADBC driver triples built\n' "$found" > "$out/result"
          '';

          # The self-built ADBC PostgreSQL driver: `adbc-driver-bigquery`'s gate, and its limit,
          # for the second driver - the four triples' `.so` and self-contained `.a` exist, against
          # a literal four. `nix/postgres-adbc.nix` also LINKS a probe against the archive, so a
          # member missing from it fails the build. Loading and running it is
          # `nix/shipped.nix`'s `linkedDriversTests`, which links `crates/sutura-adbc` against these.
          # It also holds `conninfo.rs`'s `KEYWORDS` to this libpq's `PQconninfoOptions`, row for
          # row, so a libpq that adds a connection keyword fails here until the keyword is classified.
          # Textual on both sides: a row written another way is a mismatch, never a pass.
          adbc-driver-postgresql = pkgs.runCommand "adbc-driver-postgresql-check" {
            buildInputs = builtins.attrValues postgresAdbcDrivers;
          } ''
            libpq=$(sed -n '/^static const internalPQconninfoOption PQconninfoOptions\[\] = {/,/^};/p' \
              ${pkgs.libpq.src}/src/interfaces/libpq/fe-connect.c | grep -oE '^[[:space:]]*\{"[a-z_]+",' | tr -d ' \t{",')
            table=$(sed -n '/^const KEYWORDS/,/^];/p' ${./crates/sutura-adbc-postgres/src/conninfo.rs} \
              | grep -oE '(^|\()[[:space:]]*"[a-z_]+",' | tr -d ' \t(",')
            test "$(printf '%s\n' "$libpq" | wc -l)" -gt 40 \
              || { echo "read no PQconninfoOptions table from libpq ${pkgs.libpq.version}" >&2; exit 1; }
            test "$libpq" = "$table" \
              || { echo "conninfo.rs KEYWORDS is not libpq ${pkgs.libpq.version}'s keyword list:" >&2;
                   diff <(printf '%s\n' "$libpq") <(printf '%s\n' "$table") >&2; exit 1; }
            found=0
            for d in $buildInputs; do
              for shape in so a; do
                test -f "$d/lib/libadbc_driver_postgresql.$shape" \
                  || { echo "missing libadbc_driver_postgresql.$shape in $d" >&2; exit 1; }
              done
              found=$((found + 1))
            done
            test "$found" -eq 4 \
              || { echo "built $found ADBC PostgreSQL driver triples and this release declares 4" >&2; exit 1; }
            mkdir -p "$out"
            printf '%d ADBC PostgreSQL driver triples built\n' "$found" > "$out/result"
          '';

          # The DuckDB driver archives: `adbc-driver-postgresql`'s count, for the third driver.
          # Each archive's own build links a probe against it - `-static` on musl - and refuses
          # one defining a generic ADBC name (`nix/duckdb-adbc.nix`); running it is
          # `linkedDriversTests` again.
          adbc-driver-duckdb = pkgs.runCommand "adbc-driver-duckdb-check" {
            buildInputs = builtins.attrValues duckdbAdbcDrivers;
          } ''
            found=0
            for d in $buildInputs; do
              test -f "$d/lib/libduckdb_adbc.a" || { echo "missing libduckdb_adbc.a in $d" >&2; exit 1; }
              found=$((found + 1))
            done
            test "$found" -eq 4 \
              || { echo "built $found ADBC DuckDB driver triples and this release declares 4" >&2; exit 1; }
            mkdir -p "$out"
            printf '%d ADBC DuckDB driver triples built\n' "$found" > "$out/result"
          '';

          # The ClickHouse driver: `adbc-driver-postgresql`'s count, for the fourth driver. Four triples
          # build, so each musl archive exists and `nix/clickhouse-adbc.nix`'s build phase has
          # refused one that holds a COMDAT group or defines anything but `AdbcClickhouseInit`, and linked
          # a C and a Rust probe against it;
          # a gnu triple also carries the `.so` a deployment mounts. Running it is `linkedDriversTests`
          # again, and only on x86_64-linux.
          adbc-driver-clickhouse = pkgs.runCommand "adbc-driver-clickhouse-check" {
            buildInputs = builtins.attrValues clickhouseAdbcDrivers;
          } ''
            found=0
            for d in $buildInputs; do
              test -f "$d/lib/libadbc_driver_clickhouse.a" || { echo "missing libadbc_driver_clickhouse.a in $d" >&2; exit 1; }
              found=$((found + 1))
            done
            test "$found" -eq 4 \
              || { echo "built $found ADBC ClickHouse driver triples and this release declares 4" >&2; exit 1; }
            mkdir -p "$out"
            printf '%d ADBC ClickHouse driver triples built\n' "$found" > "$out/result"
          '';

          # `--all-features` is load-bearing, not thoroughness for its own sake: the
          # adapters are feature-gated and default-off, so the default feature set is
          # nearly empty. Without it, clippy and the tests would cover none of them and
          # would still report success.
          clippy = craneLib.cargoClippy (ciArgs // inheritedArtifacts ciArtifacts // {
            cargoClippyExtraArgs = "--workspace --all-targets --all-features -- -D warnings";
          });

          nextest = craneLib.cargoNextest ((ciArgs // inheritedArtifacts ciArtifacts // {
            # THE UNFILTERED TREE, and this is what ends a bug class rather than patching its
            # fourth instance. `xtask` is a repo-inspection tool, so its tests read repo files
            # BY DESIGN - `nix/crap.nix` against `docs/crap.md`, `devco/max-lines-ignore`, the
            # workflows. Both golden suites read the one corpus under `examples/` and their own
            # committed snapshots under `crates/*/tests`. Every one of those is
            # invisible under crane's filter, so each new one was a green local run and a red
            # CI step: three found that way already, and the fourth was found here.
            #
            # It costs nothing where the cost would matter. `ciArtifacts` above still builds
            # from the FILTERED source, and that is the expensive derivation - the dependency
            # closure. This only widens what the cheap half sees: our own crates, and the tests.
            # `checks.hygiene` has been doing exactly this since it was written, for the same
            # reason, and the filter clauses stay because clippy and the release build read them.
            src = wholeTree;
            cargoNextestExtraArgs = "--workspace --all-features";
            # `insta` writes a `.snap.new` beside a snapshot that did not match and then fails. In
            # a sandbox that file goes nowhere anybody will read, so this turns the failure into a
            # diff in the log and nothing else. It is also the setting that makes a MISSING
            # snapshot a failure rather than something quietly created and passed.
            INSTA_UPDATE = "no";
          }) // {
            # The disposable demo's fake-child contract is stdlib-only and runs from the same
            # unfiltered source tree as the Rust tests, before the tier is provisioned. One
            # exception: `test_dev_down_only_demo_scopes_the_docker_teardown_it_issues` runs the real
            # `xtask` CLI against a faked `docker`, so THIS check now also builds `xtask` before the
            # `cargoNextest` build below does. The test reads the exported `CARGO_PROFILE` and builds
            # `--workspace --all-features --bin xtask` under it, so that build lands in the warm `ci`
            # closure: a bare `cargo run -p xtask` built the dev profile, whose 37 third-party units
            # the closure does not hold, cold, ahead of every Rust cell.
            #
            # `pkgs.git` is NOT only for that faked `docker` contract. `xtask`'s own causality gate
            # shells to a real `git` (`causality::worktree::git`, called from `causality::claim`,
            # `causality::rot` and `causality::membership`), and most of those callers turn a
            # missing binary into an empty string rather than a panic. Measured by stripping `git`
            # from `PATH` before this exact `cargo nextest run -p xtask --all-features`: 1835
            # passed became 23 failed, every one of them in that subsystem
            # (`github.com/telekom/sutura#952`).
            #
            # NO CELL HOLDS THAT `Command::new("git")` FAILS TO SPAWN once PATH cannot resolve it -
            # that is true independent of anything in this repo's own source, so it pins an
            # `std::process` fact rather than a behaviour this diff can be measured against, and
            # `just causality` refused exactly that attempt (`green against base behaviour`).
            #
            # A DIFFERENT subject - that THIS binding names `pkgs.git` - IS a line in this file a
            # cell could hold: `xtask/src/workflows/nix_block.rs::block_source` already hands a
            # caller one `flake.nix` block's raw source, and `check-warm-start` already lexes a
            # binding out of it the same way. A claim cell over that lexed text would only prove
            # the declaration still names `git`, not that the 23 test cells above still need it -
            # not done here, so what is left is this comment: recall, not a mechanism.
            # The shared falsifier test must reach check-jscpd's clone finding, not its
            # missing-binary refusal. Hygiene already uses this same pinned scanner.
            # `openssl` mints the throwaway CA `examples/demo-chatinterface/test_mcp.py` serves its
            # `https://` issuer fake under, so the minting helper's CA-pinned arm runs here.
            nativeCheckInputs = [ postgresTier.tier clickhouseTier.tier pkgs.git pkgs.python3 pkgs.openssl jscpd ];
            # A real Postgres, provisioned from nixpkgs inside this sandbox over a unix socket, so
            # the postgres corpus and differential cells run HERE (in this single sandboxed test
            # pass) rather than in a separate `nix develop` job. `ciArtifacts` - the expensive
            # dependent closure - is untouched, so its cache key does not move; only this cheap
            # derivation gains the server. The same `nix/postgres-tier.nix` script `just test` runs
            # starts and stops it, so the two places cannot drift. `SUTURA_DEV_REQUIRE_TIER` makes a
            # tier that quietly failed to provision a RED run rather than a loud skip.
            # `start` precedes reading the credential it published: the adapter refuses rather than
            # defaulting one (`github.com/telekom/sutura#455`), so this sandbox has to carry all
            # three `SUTURA_POSTGRES_TIER_*` exports into `checkPhase` just as `nix/with-tier.sh`
            # carries them into `just test`. `runHook preCheck` evaluates in the phase shell, so
            # exports there reach the tests.
            # `SSL_CERT_FILE` is the platform root store the ClickHouse driver reads for a connection with no
            # declared TLS root, which the sandbox sets to a file that does not exist (`crates/sutura-adbc/tests/clickhouse.rs`).
            # The ClickHouse tier beside it, started and credentialed the same way: the requirement
            # below is one flag for every tier, so a tier this sandbox did not start would fail its
            # cells closed rather than skip them.
            # `examples/demo-chatinterface` has a hyphen, so `-m unittest examples.demo-chatinterface.test_behavior`
            # cannot be a dotted module path at all - the subshell `cd` makes it the top-level `test_behavior`
            # module instead, which `-m` finds via the cwd it puts at the front of `sys.path`.
            preCheck = "(cd examples/demo-chatinterface && ${pkgs.python3}/bin/python3 -m unittest test_behavior test_mcp -v) && ${postgresTier.tier}/bin/sutura-postgres-tier start && eval \"$(${postgresTier.tier}/bin/sutura-postgres-tier credentials)\" && ${clickhouseTier.tier}/bin/sutura-clickhouse-tier start && eval \"$(${clickhouseTier.tier}/bin/sutura-clickhouse-tier credentials)\" && export SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
            postCheck = "${clickhouseTier.tier}/bin/sutura-clickhouse-tier stop && ${postgresTier.tier}/bin/sutura-postgres-tier stop";
            SUTURA_DEV_REQUIRE_TIER = "1";
            # `check-boundaries`' paired falsifier resolves `fuzz/`'s graph offline - measured
            # without it: `no matching package named libfuzzer-sys`.
            SUTURA_SATELLITE_CARGO_VENDOR_DIR = fuzzVendorDir;
            # The driver every Postgres cell opens, as the composition root would on a host that
            # links none - the tier is useless to an ADBC-only adapter without it.
            SUTURA_POSTGRES_ADBC_DRIVER = postgresAdbcHostDriver;
            # And the ClickHouse driver `crates/sutura-adbc/tests/clickhouse.rs` opens by path.
            SUTURA_CLICKHOUSE_ADBC_DRIVER = clickhouseAdbcHostDriver;
          });

          # The identity tier, brought up and provisioned INSIDE the sandbox: a realm, a client
          # and two subjects, and a token fetched AS each of them before it passes. Body and
          # reasoning in `nix/keycloak-tier.nix`, beside the script it drives.
          keycloak-tier = keycloakTier.check;

          # The Postgres tier's state machine: `status` derived from the one document the harness
          # reads, a stop that cannot stop keeping its claim, and `nix/with-tier.sh`'s three-way
          # decision sourced from the file `just test` sources. `checks.nextest` starts and stops
          # this tier, which says a server came up and nothing about any of those. Body in
          # `nix/postgres-tier.nix` beside the script it drives - the declaration stays here,
          # because two xtask gates read this block textually.
          postgres-tier = postgresTier.check;

          # The ClickHouse tier's state machine, for the same reason as Postgres's: `checks.nextest`
          # starts and stops it, which says a server came up and nothing more. Body in
          # `nix/clickhouse-tier.nix`.
          clickhouse-tier = clickhouseTier.check;

          # The two release-only assertions about a SHIPPED ARTEFACT - one executable per
          # package, and which features it links - are in `nix/shipped.nix`, beside the list
          # and the features paragraph they are assertions about. Declared here, because
          # `checks = {` is the block `nix flake check` and two xtask gates read, and named
          # one per line rather than `inherit`ed, because that is what those gates parse.
          one-binary = shipped.artifactChecks.one-binary;
          shipped-features = shipped.artifactChecks.shipped-features;

          # THE SHIPPED POSTGRES PATH AGAINST THE LINKED DRIVER (`telekom/sutura#913` stage 2) -
          # `nix/shipped.nix`'s `linkedDriversTests` carries what it runs and what it leaves out.
          # Only an x86_64-linux builder can execute the static x86_64-musl test binary, so on any
          # other system this is a stub that says so and proves nothing.
          postgres-linked-driver = shipped.linkedDriversTests."adbc-postgres-tier-x86_64-unknown-linux-musl-test"
            or (pkgs.runCommand "postgres-linked-driver-not-on-${system}" { } "echo 'only x86_64-linux runs the linked musl driver' > $out");

          # Two `sutura serve` processes in two NixOS VMs, one leg crossing between them over Flight
          # and the combine's stages planned across both (`telekom/sutura#828`) - `nix/multi-node.nix`
          # says what it observes and what it does not.
          # A VM test needs a linux builder with KVM, so on any other system this is a stub that says
          # so and proves nothing.
          multi-node =
            if system == "x86_64-linux" then
              import ./nix/multi-node.nix {
                inherit pkgs;
                sutura = shipped.nativeFor {
                  binary = builtins.head shipped.binaries;
                  profile = "ci";
                  features = [ "clickhouse" "node" "flight" "tls" "distributed" ];
                };
                clickhouse = clickhouseTier.package;
                clickhouseDriver = clickhouseAdbcHostDriver;
                example = ./examples/single-player;
                golden = builtins.path { path = ./crates/sutura-app/tests/snapshots + "/recurring-revenue-by-region__rows@postgres.snap"; name = "recurring-revenue-by-region.snap"; };
              }
            else
              pkgs.runCommand "multi-node-not-on-${system}" { } "echo 'only x86_64-linux runs the multi-node VM test' > $out";

          # A serving node, two reading workers and PostgreSQL in four NixOS VMs: a lookup leg split
          # and granted to the readers (`telekom/sutura#828`) - `nix/multi-node-postgres.nix` says what
          # it observes and what it does not. A stub on any other system, for `multi-node`'s reason.
          multi-node-postgres =
            if system == "x86_64-linux" then
              import ./nix/multi-node-postgres.nix {
                inherit pkgs;
                sutura = shipped.nativeFor {
                  binary = builtins.head shipped.binaries;
                  profile = "ci";
                  features = [ "postgres" "tls" "distributed" ];
                };
                postgresDriver = postgresAdbcHostDriver;
                example = ./examples/single-player;
                golden = builtins.path { path = ./crates/sutura-app/tests/snapshots + "/recurring-revenue-by-region__rows@postgres.snap"; name = "recurring-revenue-by-region.snap"; };
              }
            else
              pkgs.runCommand "multi-node-postgres-not-on-${system}" { } "echo 'only x86_64-linux runs the multi-node VM test' > $out";

          # Five VMs with an Oracle lookup split across two readers; the source trace distinguishes
          # metadata parsing from row reads. Forty fixture rows prove placement, not capacity.
          multi-node-oracle =
            if system == "x86_64-linux" then
              import ./nix/multi-node-oracle.nix {
                inherit pkgs;
                sutura = shipped.nativeFor {
                  binary = builtins.head shipped.binaries;
                  profile = "ci";
                  features = [ "oracle" "tls" "distributed" ];
                };
                # 23.26.3, one release behind the `oracle` compose service: the new image needs its own `hash`, which only a pull gives.
                oracleImage = pkgs.dockerTools.pullImage {
                  imageName = "gvenzl/oracle-free";
                  imageDigest = "sha256:33322969a450d72c507b08d7f690d9e1d9b60aebaebc35a75b7c0b8ab4baac77";
                  hash = "sha256-7cFAO4k+2auipVc57gWyn2KukHCSY1X2Jf66U1n4YVk=";
                  finalImageName = "gvenzl/oracle-free";
                  finalImageTag = "23.26.3-faststart";
                };
                walletImage = pkgs.dockerTools.pullImage {
                  imageName = "container-registry.oracle.com/database/free";
                  imageDigest = "sha256:f988b0c04c4c386cd306a2a914c0d7a9702d83acc31b064a28ad8eb6278a8fba";
                  hash = "sha256-zcXS3l3YyfVy/f19URPGGbXgzrjG4PI8VuSmt6BD7b8=";
                  finalImageName = "container-registry.oracle.com/database/free";
                  finalImageTag = "23.26.3.0";
                };
                example = ./examples/single-player;
              }
            else
              pkgs.runCommand "multi-node-oracle-not-on-${system}" { } "echo 'only x86_64-linux runs the multi-node VM test' > $out";

          # A fixed local ClickHouse shard, two granted readers and two fixture callers. The venue
          # records source-side identity and address evidence; it measures neither clusters nor load.
          multi-node-clickhouse =
            if system == "x86_64-linux" then
              import ./nix/multi-node-clickhouse.nix {
                inherit pkgs;
                sutura = shipped.nativeFor {
                  binary = builtins.head shipped.binaries;
                  profile = "ci";
                  features = [ "clickhouse" "tls" "distributed" ];
                };
                clickhouse = clickhouseTier.package;
                clickhouseDriver = clickhouseAdbcHostDriver;
                example = ./examples/single-player;
              }
            else
              pkgs.runCommand "multi-node-clickhouse-not-on-${system}" { } "echo 'only x86_64-linux runs the multi-node VM test' > $out";

          # This chart in a k3s cluster inside a NixOS VM, scaled up by its CPU autoscaler under load
          # and back down (`telekom/sutura#828`) - `nix/k3s-autoscaling.nix` says what it observes and
          # what it does not. A stub on any other system, for `multi-node`'s reason.
          k3s-autoscaling =
            if system == "x86_64-linux" then
              import ./nix/k3s-autoscaling.nix {
                inherit pkgs;
                chartHelm = chart.helm;
                ociImage = shipped.localImages.oci;
                chart = ./charts/sutura;
                example = ./examples/single-player;
              }
            else
              pkgs.runCommand "k3s-autoscaling-not-on-${system}" { } "echo 'only x86_64-linux runs the k3s autoscaling VM test' > $out";

          # This chart's worker pool in a k3s cluster inside a NixOS VM, started by `sutura-operator`
          # for a federated question and stopped once idle (`telekom/sutura#828`) -
          # `nix/k3s-worker-pool.nix` says what it observes and what it does not. A stub on any other
          # system, for `multi-node`'s reason.
          k3s-worker-pool =
            if system == "x86_64-linux" then
              import ./nix/k3s-worker-pool.nix {
                inherit pkgs;
                chartHelm = chart.helm;
                ociImage = shipped.ociImages."oci-x86_64-unknown-linux-musl";
                operatorImage = shipped.localImages.oci-operator;
                chart = ./charts/sutura;
                example = ./examples/single-player;
                golden = builtins.path { path = ./crates/sutura-app/tests/snapshots + "/recurring-revenue-by-region__rows@datafusion.snap"; name = "recurring-revenue-by-region.snap"; };
              }
            else
              pkgs.runCommand "k3s-worker-pool-not-on-${system}" { } "echo 'only x86_64-linux runs the k3s worker pool VM test' > $out";

          # The vendored `oracledb`'s own unit tests for the modules this repository patched, which
          # the workspace's `nextest` never compiles. `nix/vendored-oracledb.nix` says what it runs,
          # and it goes away with the vendored copy.
          vendored-oracledb = import ./nix/vendored-oracledb.nix {
            inherit craneLib;
            inherit (commonArgs) buildInputs;
            cargoVendorDir = craneLib.vendorCargoDeps ciArgs;
            noArtifacts = inheritedArtifacts null;
          };

          # The vendored ClickHouse driver's own unit tests, on this host. `nix/vendored-clickhouse-adbc.nix`
          # says why `nix/clickhouse-adbc.nix` does not run them, and it goes away with the vendored copy.
          vendored-clickhouse-adbc = import ./nix/vendored-clickhouse-adbc.nix {
            inherit pkgs crane;
            noArtifacts = inheritedArtifacts null;
          };

          # A few tools are pinned twice because nix does not run everywhere. `check-pins` fails
          # if pixi.lock disagrees; nix is the authority.

          # nextest deliberately does not run doctests. Zero exist today, so this is cheap
          # now and stays honest as `///` examples appear.
          doctest = craneLib.mkCargoDerivation (ciArgs // inheritedArtifacts checks.nextest // {
            pnameSuffix = "-doctest";
            src = wholeTree;
            doCheck = false;
            buildPhaseCargoCommand = "cargo test --doc --workspace --all-features --profile \"$CARGO_PROFILE\"";
          });

          fmt = craneLib.cargoFmt {
            inherit src;
            inherit (commonArgs) pname version;
          };

          # The structural gates, as a flake check so CI needs only `nix` (devenv is a dev-shell
          # tool); it runs the same xtask binary a developer runs, so the two cannot drift.
          #
          # `wholeTree` and not the filtered source: these gates judge every file in the
          # repo - workflows, Nix files, docs - and crane's filter keeps only Cargo inputs.
          # There is no `.git` in the sandbox, which is why `repo::all_files()` falls back
          # to walking the tree instead of failing.
          #
          # THE PROFILE IS NAMED IN THE COMMAND, and it has to be. `CARGO_PROFILE` in `ciArgs`
          # is a crane convention: crane's own helpers (`cargoClippy`, `cargoNextest`,
          # `buildPackage`) read it and append `--profile`. A hand-written
          # `buildPhaseCargoCommand` is run verbatim, so there the variable is inert and cargo
          # falls back to its default - a different profile, a different `target/` subdirectory,
          # and `cargoArtifacts` that cannot be reused however correctly they were declared.
          #
          # That is not hypothetical. `doctest` had no `--profile` and compiled into
          # `target/debug` while its artifacts sat in `target/ci`, so it rebuilt DataFusion from
          # scratch inside its own derivation and died on `No space left on device` after
          # exhausting the runner's 14 GB. `crap` said `--release` against `ci` artifacts and
          # paid the same tax more quietly. The derivation graph showed one shared closure the
          # whole time - `nix eval` agreed - because sharing an input is not the same as
          # compiling into it.
          hygiene = craneLib.mkCargoDerivation (ciArgs // inheritedArtifacts ciArtifacts // {
            src = wholeTree;
            pnameSuffix = "-hygiene";
            doCheck = false;
            # `check-jscpd` shells to `jscpd`; same expression as `apps.jscpd` (issue #474).
            # `check-claim-mutations` shells to `git apply --check` (issue #950) - and the source
            # store path this derivation builds from has no `.git` at all, so `git ls-files` exits
            # 128 here regardless of whether the binary is on PATH. `repo::all_files` degrades to
            # a filesystem walk over that; `skills::link_problems`'s index read degrades instead
            # to reporting no findings. A patch's applicability has no substitute either way, so
            # this is the one hygiene gate that needs `pkgs.git` for real, not as a fallback.
            nativeBuildInputs = commonArgs.nativeBuildInputs ++ [ jscpd pkgs.git ];
            # `fuzzVendorDir`'s own comment carries the reason: `check-boundaries` reads
            # `fuzz/Cargo.toml`'s graph here, and in `nextest`'s paired falsifier.
            SUTURA_SATELLITE_CARGO_VENDOR_DIR = fuzzVendorDir;
            buildPhaseCargoCommand = ''
              cargo run -q --profile "$CARGO_PROFILE" -p xtask -- hygiene
            '';
          });

          # Every file's licence, answerable by a tool. `nix/reuse.nix` carries the derivation and
          # the argument - including, at length, the one thing this check CANNOT catch, which is a
          # newly vendored file inheriting our licence from `REUSE.toml`'s catch-all.
          #
          # The NAME stays here rather than moving with the derivation: `xtask/src/workflows.rs`
          # scans this file textually for the entries of this block, so a check whose name only
          # exists in a module is a workflow reference that gate cannot verify.
          #
          # NOTE FOR WHOEVER EDITS A COMMENT IN THIS BLOCK, because it cost a debugging round:
          # that scan counts braces PER LINE and does not skip comments when it does so. A comment
          # containing an opening brace with no closing one - quoting this block's own header, for
          # instance - pushes its depth accounting to 2, and every later entry then looks nested
          # and is not collected. It fails loudly rather than silently, which is why this is a note
          # and not a bug report, but the shape is worth knowing before writing an example here.
          reuse = licensing.check;

          # `helm lint`, the refusal render, and `kubeconform` against the pinned schemas -
          # `nix/helm-chart.nix` carries the derivation, the tool pins and what each leg does
          # and does not catch.
          helm-chart = chart.check;

          # The API reference pages under `docs/api/` are GENERATED from the library crates' doc
          # comments and committed nowhere, and this FAILS when the publish run would: it generates
          # them into a temporary directory and scans their links. `just api` shows the pages.
          #
          # It shares the ONE nightly `ci` closure with every other check here: the whole tree is
          # built from the single pinned nightly, so rustdoc's unstable `--output-format json`
          # needs no second toolchain - the child that EMITS the JSON runs the same `toolchain`
          # the closure was built from. `xtask/src/api_docs.rs` reaches it by SHELLING OUT, which
          # is why the profile is NAMED IN THE COMMAND below - see `hygiene`; a spawned child is
          # the worse half: it does inherit `CARGO_PROFILE`, which `ciArgs` puts in the
          # derivation's environment, but cargo reads no variable to choose a profile, so only a
          # flag the child is handed selects one.
          # `SUTURA_API_DOCS_PROFILE` matters because cargo's default `dev` optimises every
          # dependency and build script at `opt-level = 3`. `wholeTree` for `hygiene`'s reason,
          # and SUTURA_API_DOCS_PYTHON is `apiDocsWriter`'s interpreter. MEASURED: 10m01 of
          # PRIVATE phases became 2m10 cold, floored by the rustdoc unit graph.
          #
          # ONE `cargo doc --no-deps --workspace --all-features` is what the gate runs, and
          # `--unit-graph` prices it against the 19 serial `cargo rustdoc -p <lib>` invocations it
          # replaces without building anything - deduplicated on (package, target, mode,
          # features). The workspace run is 567 units, 337 of them `check` and 19 the `doc` units
          # themselves, one per library and one per binary-only target. The serial loop asked for
          # 2448 units across its invocations, a union of 684 distinct ones, and 124 of those 684
          # DO NOT APPEAR in the workspace graph at all. Drop FEATURES from the key and the two
          # graphs are IDENTICAL at 553 units with nothing absent either way, which is the whole
          # finding: the same units, under a different feature resolution. A per-package
          # `--all-features` resolves a shared dependency's features differently from the
          # `--workspace --all-features` that `ciArtifacts` is built under, so those units fell
          # outside the warm closure and were compiled here on every run. That is the same defect
          # this file records against `checks.nextest` at 67 third-party crates, and this gate was
          # the last one carrying it.
          api-docs = craneLib.mkCargoDerivation (ciArgs // inheritedArtifacts ciArtifacts // {
            src = wholeTree;
            pnameSuffix = "-api-docs";
            doCheck = false;
            doInstallCargoArtifacts = false;
            nativeBuildInputs = commonArgs.nativeBuildInputs ++ [ pkgs.python3 ];
            SUTURA_API_DOCS_PYTHON = "${pkgs.python3}/bin/python3";
            buildPhaseCargoCommand = ''
              cargo build -q --profile "$CARGO_PROFILE" -p xtask
              # Read, not assumed, and resolved BEFORE the prefix below overrides it for the child.
              xtask="''${CARGO_TARGET_DIR:-target}/$CARGO_PROFILE/xtask"
              # The binary directly: `cargo run` would have to BE the toolchain's own cargo for
              # the child to inherit it, and then that cargo would compile `xtask`.
              # The child shares the derivation's own target dir: the derivation is already the
              # single toolchain, so ciArtifacts decompressed here is reused instead of
              # rebuilding the 482 rustdoc units (291 rmeta) each run.
              CARGO="${toolchain}/bin/cargo" \
              PATH="${toolchain}/bin:$PATH" \
              SUTURA_API_DOCS_PROFILE="$CARGO_PROFILE" \
              SUTURA_API_DOCS_KEEP="$out/pages" \
                "$xtask" check-api-docs
            '';
            # THE PAGES THE GATE JUDGED, left under `$out/pages` for the docs workflow to copy into
            # `docs/api`. Built here rather than by `nix run .#api-docs` so that the dependency
            # closure's build scripts run in this sandbox and not in the one job that holds a write
            # token, and from the artifacts `ciArtifacts` already holds. A run that refused its pages
            # leaves none, and the derivation fails first.
            installPhaseCommand = ''
              test -f "$out/pages/index.md"
            '';
          });

          # The CRAP gate: cyclomatic complexity weighted by the tests that cover it.
          #
          # A CHECK and not an app, which is the opposite of `deny` below, and the difference is
          # the network. cargo-deny fetches the RustSec database; this needs nothing but the
          # vendored dependency set, a compiler and two tools already in the store. So it can be
          # sandboxed, and being sandboxed is what makes it reproducible.
          #
          # THE SHARED `cargoArtifacts`, and the reasoning is the opposite of what it looks like:
          # the coverage build cannot reuse them at all (`-C instrument-coverage` changes the
          # rustc invocation), so what the shared attribute buys is no SECOND dependency
          # derivation; here they only make `cargo run -p xtask` cheap, and clippy/nextest built them.
          #
          # The instrumented compile itself is the scope: `sutura-domain`, whose dependency set is
          # serde and thiserror. 11 s cold, measured. `SCOPE` in xtask/src/crap.rs carries the
          # cost of every wider option and docs/crap.md says why this one.
          #
          # `wholeTree` rather than the filtered source: the gate reads `.cargo-crap.toml` and
          # `docs/crap.md`, and crane's filter keeps only Cargo inputs.
          #
          # `HOME` because cargo-llvm-cov writes there and a build sandbox has no home directory -
          # without it the run fails on a path it cannot create.
          crap = craneLib.mkCargoDerivation (ciArgs // inheritedArtifacts ciArtifacts // {
            src = wholeTree;
            pnameSuffix = "-crap";
            doCheck = false;
            nativeBuildInputs = commonArgs.nativeBuildInputs ++ [
              crap.cargoCrap
              crap.llvmCov
              pkgs.cargo-nextest
            ];
            buildPhaseCargoCommand = ''
              export HOME="$TMPDIR/home"
              mkdir -p "$HOME"
              cargo run -q --profile "$CARGO_PROFILE" -p xtask -- crap
            '';
          });

          # NOTE: cargo-deny is deliberately NOT a check here. It fetches the RustSec
          # advisory database, and a Nix build sandbox has no network - as a check it could
          # only ever fail, or pass while silently auditing nothing. CI runs it as
          # `nix run nixpkgs#cargo-deny -- check`, which still needs nothing but `nix`.
        };
        # `nix run .#deny` - the supply-chain gate.
        #
        # An app and not a check because it fetches the RustSec advisory database, and a Nix
        # build sandbox has no network: as a check it could only fail, or pass while auditing
        # nothing.
        #
        # It wraps cargo-deny with the PINNED toolchain on PATH rather than relying on
        # `nix run nixpkgs#cargo-deny`, which was tried and does not work: cargo-deny shells
        # out to `cargo metadata`, and `nix run` puts only cargo-deny on PATH. On a runner
        # that happens to ship Rust it would have silently audited using *that* cargo - a
        # second, unpinned toolchain, which is the drift this flake exists to remove.
        #
        # ONE `deny.toml` for every invocation. `fuzz/` is its own cargo workspace (its own
        # manifest, its own lock - see `fuzz/Cargo.toml`'s header), so the root `cargo deny
        # check` above only ever reads the ROOT graph and `fuzz/Cargo.lock` was never
        # advisory-checked at all. The fuzz invocation points `--manifest-path` at it. Same
        # config each time: `deny.toml`'s `[[licenses.exceptions]]`-equivalent `exceptions`
        # entry scopes `libfuzzer-sys`'s NCSA half to that one crate, so it does not need to
        # be in the global `allow` list - which matters because `unused-allowed-license =
        # "deny"` would then fail the ROOT run over an entry the root graph never reaches.
        # What the root config's `allow` list DOES carry that `fuzz/`'s graph does not reach -
        # `CDLA-Permissive-2.0` (the DuckDB/BigQuery TLS cert data set) and the `bzip2-1.0.6`
        # compression codec, neither of which `fuzz/`'s dependency set pulls in - is exactly
        # what `unused-allowed-license` is FOR on the root run and would be a false refusal on
        # the fuzz-only one, so `-A license-not-encountered` disables only that one lint for
        # the fuzz invocation. The driver invocation runs `nix/deny-clickhouse-driver.sh`
        # against the vendored driver's own lock (`nix/clickhouse-adbc.Cargo.lock`), which
        # the root run and the fuzz run never read. `bans`/`advisories`/`sources` stay fully
        # denied in every invocation.
        apps.deny = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-deny" ''
            set -eu
            export PATH="${toolchain}/bin:${pkgs.cargo-deny}/bin:$PATH"
            cargo deny check "$@"
            cargo deny --manifest-path fuzz/Cargo.toml check -A license-not-encountered "$@"
            bash ${./nix/deny-clickhouse-driver.sh} "$@"
          '');
        };

        # `nix run .#keycloak-tier -- start|stop|status` - the identity tier by hand.
        #
        # An app rather than a package on the dev shell's PATH, and the difference is who pays.
        # `devenv.nix` carries the Postgres tier because `just test` provisions it on every run;
        # nothing here reads Keycloak yet, so putting it in the shell would make every contributor
        # fetch a JVM and a 186 MB server on `nix develop` for a tier they will not use. As an app
        # it arrives when somebody asks for it - `just keycloak-tier start` - and `checks.keycloak-
        # tier` is the venue that runs it unattended.
        #
        # The SAME derivation the check runs, from the same file, which is the property that keeps
        # a demo and CI from drifting.
        apps.keycloak-tier = {
          type = "app";
          program = "${keycloakTier.tier}/bin/sutura-keycloak-tier";
        };

        # `nix run .#keycloak-served-test` - the three cells that need a REAL identity provider rather
        # than the mock, on the pattern the since-removed `bigquery-acceptance` app established
        # (#430): an app rather than a check because
        # `checks.*` run once per `wholeTree` build and this leg's own JVM boot is a cost `just
        # validate` should not add to every one of them - `nix/keycloak-tier.nix`'s own header names
        # the same tradeoff for why this tier is not in `checks.nextest`'s `preCheck`.
        #
        # **Unlike BigQuery this needs no secret and no network beyond loopback - the tier is
        # started HERE, by this app, rather than assumed already up.** `sutura-keycloak-tier` is put
        # on `PATH` from `keycloakTier.tier`, the SAME derivation `apps.keycloak-tier` runs by hand,
        # so the tier this test drives is the one `checks.keycloak-tier` already proves comes up
        # clean. NOT `exec`'d into the final command: an `exec` replaces this shell's own process
        # image, which would skip the `trap` below entirely and leave the JVM running after a failing
        # cell - the one outcome a fail-CLOSED test app may not produce.
        apps.keycloak-served-test = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-keycloak-served-test" ''
            set -euo pipefail
            export PATH="${toolchain}/bin:${pkgs.cargo-nextest}/bin:${keycloakTier.tier}/bin:$PATH"

            ${cargoLinkEnv}
            ${cargoWarmStart}
            # Armed BEFORE `start`, ordering from `github.com/telekom/sutura#804`, and only for
            # a tier THIS invocation starts - the conditional `stop`, borrowed from `apps.e2e-
            # datahub-bigquery`'s own pattern.
            # A trap armed only after `start` returns leaves the window during `start` unprotected:
            # a JVM that binds a port then fails provisioning is left running with nothing to tear
            # it down. And an unconditional `stop` on every exit path turns a passing run red the
            # moment `stop` refuses rather than silently no-op-ing (`#803`) - this stops only what
            # it started, never a tier some other caller already has up.
            rc=0
            sutura-keycloak-tier status >/dev/null 2>&1 || rc=$?
            if [ "$rc" = 1 ]; then trap 'sutura-keycloak-tier stop' EXIT; fi
            sutura-keycloak-tier start
            # `exec` inside a SUBSHELL, not the outer script: `check-warm-start` (xtask/src/warm_start.rs)
            # requires a live `exec cargo ` line, on the same theory every other warmed consumer follows -
            # but exec'ing the outer shell here would replace it before the `trap` above ever fires, which
            # is exactly the JVM-left-running outcome this app exists not to produce. The parens make this
            # `exec` replace only the subshell's own process image; the outer shell - and its trap - survive
            # to run `sutura-keycloak-tier stop` once the subshell (and `set -e` above) exits.
            (
              exec cargo nextest run --cargo-profile ci -p sutura-cli --run-ignored only \
                -E 'test(a_real_keycloak_issued_token_is_verified_by_the_composed_binary_and_a_wrong_audience_is_refused) | test(a_real_idp_mints_an_id_token_whose_aud_is_a_third_partys) | test(a_real_idp_exchanges_each_subjects_own_token_for_the_pool_audience)' "$@"
            )
          '');
        };

        # `nix run .#bigquery-declared-principal` - LEG 2 for BigQuery, on the venue that can answer
        # it: do two declared subjects' questions execute as two DIFFERENT principals, neither of
        # them the deployment's own? Each subject becomes its own principal in the declared pool,
        # so no address this venue holds predicts the answer and the cells compare the two answers
        # against each other.
        #
        # An app rather than a `checks.*` entry for `apps.keycloak-served-test`'s reason and one
        # more: it needs a real project, so a build sandbox with no network cannot host it at all.
        # `docs/where-identity-is-proven.md` is where what a green run of it may be cited for lives,
        # and `cargo xtask check-venues` reads the `nix run` line in
        # `.github/workflows/bigquery-declared-principal.yml` as this venue's own anchor.
        #
        # **The pool is back in the picture, which a round of this comment had it out of.** The
        # withdrawn principal switch handed over ONE credential - the deployment's own - plus the two
        # account addresses it was authorized to impersonate; `docs/adr/0018`'s fifth amendment
        # priced that shorter chain and its sixth amendment withdrew it. What ships federates each
        # subject's OWN assertion against the declared pool, so this job places the deployment's
        # credential (the control leg reads it) and one assertion per subject, and no service account
        # is impersonated.
        #
        # `--run-ignored only`, because every live cell is `#[ignore]`d: `just validate` has no network,
        # and a leg that skipped on an absent environment would report green over nothing. They
        # panic naming the variable instead.
        apps.bigquery-declared-principal = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-bigquery-declared-principal" ''
            set -euo pipefail
            export PATH="${toolchain}/bin:${pkgs.cargo-nextest}/bin:$PATH"

            ${cargoLinkEnv}
            ${cargoWarmStart}
            exec cargo nextest run --cargo-profile ci -p sutura-exec-bigquery --all-features               --run-ignored only -E 'test(/declared_principal::/)' "$@"
          '');
        };

        # A hosted app: the test loads its own BigQuery tables through ADBC, then reads the
        # certified metric from the provisioned DataHub tier through the served binary. The
        # Keycloak tier verifies the caller; the BigQuery source uses one shared CI identity.
        apps.e2e-datahub-adbc = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-e2e-datahub-adbc" ''
            set -euo pipefail
            export PATH="${toolchain}/bin:${pkgs.cargo-nextest}/bin:${keycloakTier.tier}/bin:${pkgs.git}/bin:$PATH"
            export SUTURA_BIGQUERY_ADBC_DRIVER="${adbcDrivers."adbc-driver-bigquery-x86_64-unknown-linux-gnu"}/lib/libadbc_driver_bigquery.so"
            for name in GOOGLE_APPLICATION_CREDENTIALS SUTURA_BQ_DATASET; do
              if [ -z "$(printenv "$name" || true)" ]; then
                echo "e2e-datahub-adbc: $name is unset or empty" >&2
                exit 1
              fi
            done
            test -f "$GOOGLE_APPLICATION_CREDENTIALS"
            test -f "$SUTURA_BIGQUERY_ADBC_DRIVER"

            ${cargoLinkEnv}
            ${cargoWarmStart}
            cargo run -q -p xtask -- dev-up --with datahub
            token_file="$(git rev-parse --show-toplevel)/.sutura-dev/datahub-pat"
            cargo run -q -p sutura-dev --features mock-issuer -- mint-pat "$token_file"
            export SUTURA_DATAHUB_TOKEN_FILE="$token_file"
            rc=0
            sutura-keycloak-tier status >/dev/null 2>&1 || rc=$?
            if [ "$rc" = 1 ]; then trap 'sutura-keycloak-tier stop' EXIT; fi
            sutura-keycloak-tier start
            (
              exec cargo nextest run --cargo-profile ci -p sutura-cli --all-features \
                --run-ignored only -E 'test(served_datahub_metric_executes_through_adbc_bigquery) | test(/^delegation_adbc::/)' "$@"
            )
          '');
        };

        # The golden matrix's `bigquery` row, live, as two apps the `bigquery-conformance` CI job runs
        # in order: `bigquery-provision` loads the example corpus and the two-fact tables into the
        # dataset `SUTURA_BQ_DATASET` names, ONCE, and `bigquery-conformance` runs every `bigquery`
        # cell of `sutura-app`'s golden and differential targets, and the two-fact differential,
        # against it through the ADBC driver, under one shared CI identity.
        # Two apps so a failed load stops the job before any cell reads. The cells themselves refuse
        # a missing project, driver or credential by name; the dataset check here is what stops an
        # unset one from skipping every cell green.
        apps.bigquery-provision = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-bigquery-provision" ''
            set -euo pipefail
            : "''${SUTURA_BQ_DATASET:?bigquery-provision: SUTURA_BQ_DATASET is unset or empty}"
            export PATH="${toolchain}/bin:${pkgs.cargo-nextest}/bin:${pkgs.git}/bin:$PATH"
            export SUTURA_BIGQUERY_ADBC_DRIVER="${adbcDrivers."adbc-driver-bigquery-x86_64-unknown-linux-gnu"}/lib/libadbc_driver_bigquery.so"
            ${cargoLinkEnv}
            ${cargoWarmStart}
            exec cargo nextest run --cargo-profile ci -p sutura-app --all-features --run-ignored only -E 'test(=data_systems::the_bigquery_dataset_holds_the_example_corpus)' "$@"
          '');
        };
        apps.bigquery-conformance = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-bigquery-conformance" ''
            set -euo pipefail
            : "''${SUTURA_BQ_DATASET:?bigquery-conformance: SUTURA_BQ_DATASET is unset or empty}"
            export PATH="${toolchain}/bin:${pkgs.cargo-nextest}/bin:${pkgs.git}/bin:$PATH"
            export SUTURA_BIGQUERY_ADBC_DRIVER="${adbcDrivers."adbc-driver-bigquery-x86_64-unknown-linux-gnu"}/lib/libadbc_driver_bigquery.so"
            ${cargoLinkEnv}
            ${cargoWarmStart}
            exec cargo nextest run --cargo-profile ci -p sutura-app --all-features --no-fail-fast -E 'test(/bigquery/) | test(/leg_executing_data_systems_agree_with_the_engines_and_a_legless_one_is_refused/)' "$@"
          '');
        };

        # The Oracle venue (#127): starts the compose `oracle` profile and runs its `#[ignore]`d
        # cells - `sutura-exec-oracle`'s acceptance and importer cells, `sutura-catalog-rdbms`'s live
        # dictionary cells (#972) and `sutura-cli`'s served source-password cell - then `sutura-app`'s
        # golden and differential cells for the `oracle` data system (`nix/oracle-app-cells.sh`): the
        # only venue that executes a statement against a live Oracle, since a nix check has no docker socket. The
        # `oracle-tier` CI job runs it; `just oracle-acceptance` is the by-hand twin. No teardown:
        # the CI runner is ephemeral, and a tier a developer started by hand is neither adopted nor
        # stopped.
        apps.oracle-acceptance = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-oracle-acceptance" ''
            set -euo pipefail
            export PATH="${toolchain}/bin:${pkgs.cargo-nextest}/bin:${pkgs.git}/bin:${pkgs.openssl}/bin:$PATH"

            ${cargoLinkEnv}
            ${cargoWarmStart}
            bash nix/oracle-tier-tls.sh
            export SUTURA_DEV_USER="''${SUTURA_DEV_USER:-sutura}"
            export SUTURA_DEV_PASSWORD="''${SUTURA_DEV_PASSWORD:-$(openssl rand -hex 12)}"
            cargo run -q -p xtask -- dev-up --with oracle
            export SUTURA_DEV_REQUIRE_TIER=1
            export SUTURA_ORACLE_TIER_CA="$PWD/target/oracle-tier-tls/ca.pem"
            if [ "''${SUTURA_ORACLE_SPLIT_CLAIM_PROOF:-0}" = 1 ]; then
              exec bash nix/oracle-split-cells.sh --profile ci
            fi
            set +e
            cargo nextest run --cargo-profile ci -p sutura-exec-oracle -p sutura-catalog-rdbms --all-features \
              --run-ignored only --no-fail-fast -E 'test(/^acceptance::/) | test(/^oracle_provisioned::/)' "$@"
            status=$?
            (
              exec cargo test --profile ci -p sutura-cli --features agent,oracle --test served -- source_password::an_oracle_source_password_reaches_no_reply_and_no_log_line_of_a_served_binary --ignored --nocapture
            ) || status=$?
            bash nix/oracle-split-cells.sh --profile ci || status=$?
            cargo test --profile ci -p sutura-cli --features agent,oracle,rdbms,sql --test served native_oracle_dictionary:: -- --ignored --nocapture || status=$?
            bash nix/oracle-app-cells.sh --profile ci || status=$?
            exit "$status"
          '');
        };

        apps.oracle-native-acceptance = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-oracle-native-acceptance" ''
            set -euo pipefail
            export PATH="${toolchain}/bin:${pkgs.git}/bin:${pkgs.openssl}/bin:${pkgs.python3}/bin:$PATH"
            ${cargoLinkEnv}
            ${cargoWarmStart}
            export SUTURA_ORACLE_CARGO_PROFILE=ci
            export SUTURA_ORACLE_RUN_ACCEPTANCE=1
            if [ -n "''${SUTURA_ORACLE_BASE_SHA:-}" ]; then
              exec bash nix/oracle-native-base-proof.sh "$SUTURA_ORACLE_BASE_SHA"
            fi
            (
              exec cargo test --profile ci -p sutura-cli --features oracle,rdbms --test served --no-run
            )
            if [ "''${SUTURA_ORACLE_CLAIM_PROOF:-0}" = 1 ]; then
              exec bash nix/oracle-native-probe.sh
            fi
            shard="''${SUTURA_ORACLE_ACCEPTANCE_SHARD:-all}"
            case "$shard" in
              all|native|legacy) ;;
              *) printf 'Unknown Oracle acceptance shard: %s\n' "$shard" >&2; exit 2 ;;
            esac
            if [ "$shard" != legacy ]; then
              bash nix/oracle-native-probe.sh
            fi
            if [ "$shard" != native ]; then
              bash nix/oracle-legacy-probe.sh
            fi
          '');
        };

        # The DataHub venue (#1251): starts the compose `datahub` profile and runs the live
        # acceptance cells - the instance reachable, the deployment-defined metric document
        # round-tripping, a dataset page and a relationship page preserving their wire shapes,
        # the golden catalog read back through `HttpAspectReader`, and a bearer-less read refused -
        # failing rather than skipping, under `SUTURA_DEV_REQUIRE_TIER=1`. Both entry points pass
        # `--features http`. The `ci-datahub-tier` CI job runs it; `just
        # datahub-acceptance` is its by-hand twin - the same cells, but this app runs `--profile ci`
        # and forwards its arguments - and nothing checks that the two agree, so keep them aligned by
        # hand; this app's `export SUTURA_DEV_REQUIRE_TIER=1` is what makes the CI leg fail rather
        # than skip. An app for `apps.oracle-acceptance`'s reason: the runner needs the pinned
        # toolchain, the cargo env and the warm start a bare `just` would not have, and a nix check
        # has no docker socket. No teardown: the CI runner is ephemeral, and a tier a developer started by
        # hand is neither adopted nor stopped.
        apps.datahub-acceptance = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-datahub-acceptance" ''
            set -euo pipefail
            export PATH="${toolchain}/bin:${pkgs.git}/bin:$PATH"

            ${cargoLinkEnv}
            ${cargoWarmStart}
            cargo run -q -p xtask -- dev-up --with datahub
            token="$(git rev-parse --show-toplevel)/.sutura-dev/datahub-pat"
            cargo run -q -p sutura-dev --features mock-issuer -- mint-pat "$token"
            export SUTURA_DEV_REQUIRE_TIER=1
            SUTURA_DATAHUB_PAT="$(cat "$token")"
            export SUTURA_DATAHUB_PAT
            exec cargo test --profile ci -p sutura-catalog-datahub --features http --test provisioned -- --ignored --nocapture "$@"
          '');
        };

        # The OpenMetadata venue (#152): starts the compose `openmetadata` profile and runs the live
        # acceptance cells - the serving surface, a bearer-less read refused, and the golden catalog
        # provisioned over the REST API and read back through `HttpSnapshotReader` - failing rather
        # than skipping, under `SUTURA_DEV_REQUIRE_TIER=1`. The `ci-openmetadata-tier` CI job runs it;
        # `just openmetadata-acceptance` is its by-hand twin, and nothing checks that the two agree.
        # An app for `apps.datahub-acceptance`'s reason: the runner needs the pinned toolchain and a
        # docker socket a nix check does not have. No teardown: the CI runner is ephemeral.
        apps.openmetadata-acceptance = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-openmetadata-acceptance" ''
            set -euo pipefail
            export PATH="${toolchain}/bin:${pkgs.git}/bin:$PATH"

            ${cargoLinkEnv}
            ${cargoWarmStart}
            cargo run -q -p xtask -- dev-up --with openmetadata
            export SUTURA_DEV_REQUIRE_TIER=1
            exec cargo test --profile ci -p sutura-catalog-openmetadata --features http --test provisioned -- --ignored --nocapture "$@"
          '');
        };

        # The Cube venue (#1340): starts the compose `cube` profile and runs the live cells - the
        # metadata API read through `HttpMetaReader` against the recorded answer, a token the tier
        # did not sign refused, `examples/cube` answered through a composed `sutura mcp`,
        # `examples/metrics-layer` served as two callers through its `DataHub` fake, Keycloak and Cube, and
        # `sutura-app`'s golden and differential cells for the `cube` data system, plus the
        # executor's planned SQL and HTTP transport cells - failing rather
        # than skipping, under `SUTURA_DEV_REQUIRE_TIER=1`.
        # The `ci-cube-tier` CI job runs it; `just cube-acceptance` is its by-hand twin, and nothing
        # checks that the two agree. An app for `apps.openmetadata-acceptance`'s reason. No teardown:
        # the CI runner is ephemeral.
        apps.cube-acceptance = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-cube-acceptance" ''
            set -euo pipefail
            export PATH="${toolchain}/bin:${pkgs.git}/bin:$PATH"

            ${cargoLinkEnv}
            ${cargoWarmStart}
            cargo run -q -p xtask -- dev-up --with cube
            export SUTURA_DEV_REQUIRE_TIER=1
            cargo test --profile ci -p sutura-exec-cube --all-features --lib --test http -- --nocapture
            cargo test --profile ci -p sutura-catalog-cube --features http --test provisioned -- --ignored --nocapture
            cargo test --profile ci -p sutura-cli --features cube --test mcp -- cube:: --ignored --nocapture
            cargo test --profile ci -p sutura-cli --features cube,datahub --test served -- metrics_layer:: --ignored --nocapture
            export SUTURA_CUBE_TIER=1
            exec cargo test --profile ci -p sutura-app --all-features --test golden --test differential -- cube:: --nocapture
          '');
        };

        # `nix run .#causality -- --since <ref>` - the red-before-green gate.
        #
        # An app and not a check for three reasons: it needs git history (a build sandbox has
        # no `.git`), it creates a worktree (a sandbox source is read-only), and it compiles
        # the tree twice to compare behaviours.
        #
        # It wraps the gate with the PINNED cargo and git on PATH. The xtask binary alone
        # cannot do the job - it runs `cargo test` to compare the two behaviours, so handing
        # it whatever cargo the runner ships would compare using a different compiler than
        # the one everything else is pinned to.
        #
        # `cargoWarmStart` is what stops it compiling the closure a third time. It shells out to
        # `cargo nextest` TWICE, and a bare cargo reads neither /nix/store nor the artifacts
        # `checks.nextest` built minutes earlier in the same CI job - 9m48s of the last run's
        # 12m16s was exactly that. See `nix/cargo-env.nix`, including the directory name it has
        # to agree with `xtask/src/causality.rs` about.
        #
        # Both tiers come up through `nix/with-tier.sh`, the file `just causality` sources, so the
        # head and base runs reach one tier under one requirement in every venue. `cargo` runs in a
        # subshell and NOT `exec`'d, so the EXIT trap `sutura_tier_up` armed stops what it started.
        apps.causality = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-causality" ''
            # The gate shells out to nextest, its falsifier test runs the pinned jscpd, and the claim
            # arm starts the kill worktree's own Postgres tier.
            export PATH="${toolchain}/bin:${pkgs.cargo-nextest}/bin:${pkgs.git}/bin:${jscpd}/bin:${postgresTier.tier}/bin:${clickhouseTier.tier}/bin:$PATH"
            # The driver `checks.nextest` names: a tier with none fails every Postgres claim cell in
            # its setup, before the cell's own assertion - measured on #1286's first CI run.
            export SUTURA_POSTGRES_ADBC_DRIVER="${postgresAdbcHostDriver}"
            export SUTURA_CLICKHOUSE_ADBC_DRIVER="${clickhouseAdbcHostDriver}"

            ${cargoLinkEnv}
            # The warm start carries the baked-`OUT_DIR` sweep itself, for the whole of #346:
            # this app used to inline the script and three of the five consumers relied on it
            # having done so first. `nix/cargo-env.nix` owns it now, one owner for all five.
            ${cargoWarmStart}
            . ${./nix/with-tier.sh}
            sutura_tier_up || exit 1
            (
              exec cargo run -q --profile ci -p xtask -- test-causality "$@"
            )
          '');
        };

        # `nix run .#claim-mutation-kills` - `just check-claim-mutation-kills` for CI: does every
        # committed `devco/claim-mutations/` patch still kill its cell? `apps.causality`'s
        # environment, for its reason, over the kill half's own `xtask` task, and the task's own tier
        # bring-up: `nix/with-tier.sh` is the file `just` sources, so the Postgres and ClickHouse
        # tiers, the requirement and the credentials come from one place. Run on demand by
        # `.github/workflows/claim-mutation-kills.yml`. Keep its environment aligned with that app.
        #
        # `cargo` runs in a subshell and NOT `exec`'d: an `exec` would replace this shell and skip the
        # EXIT trap `sutura_tier_up` armed, leaving a tier it started running.
        apps.claim-mutation-kills = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-claim-mutation-kills" ''
            export PATH="${toolchain}/bin:${pkgs.cargo-nextest}/bin:${pkgs.git}/bin:${jscpd}/bin:${postgresTier.tier}/bin:${clickhouseTier.tier}/bin:$PATH"
            export SUTURA_POSTGRES_ADBC_DRIVER="${postgresAdbcHostDriver}"
            export SUTURA_CLICKHOUSE_ADBC_DRIVER="${clickhouseAdbcHostDriver}"

            ${cargoLinkEnv}
            ${cargoWarmStart}
            . ${./nix/with-tier.sh}
            sutura_tier_up || exit 1
            (
              exec cargo run -q --profile ci -p xtask -- check-claim-mutation-kills "$@"
            )
          '');
        };

        # `nix run .#tpch-refusal-rate-sf<N> -- --out DIR` - how often a TPC-H-shaped corpus is
        # refused when its star is split over DuckDB and PostgreSQL, at the shipped defaults and at
        # one large point. `nix/tpch-refusal-rate.py` carries the design; dispatched by hand from
        # `.github/workflows/tpch-refusal-rate.yml`, and gates nothing. One app per scale, so a scale
        # that is not run is not generated (`tpchRefusalRate`).
        apps.tpch-refusal-rate-sf1 = tpchRefusalRate 1;
        apps.tpch-refusal-rate-sf10 = tpchRefusalRate 10;

        # `nix run .#tpch-across-nodes -- --out DIR` - SF10 of `tpchAcrossNodes`, which says what it is
        # and why it is an app. Dispatched, and run on the paths it reads, by
        # `.github/workflows/tpch-across-nodes.yml`; it gates nothing.
        apps.tpch-across-nodes = tpchAcrossNodes 10;

        # Advisory seven-VM fixture, outside normal checks. Explicit shard phases do not route
        # one split leg across different endpoints; the venue records that limit with its results.
        apps.clickhouse-cluster = {
          type = "app";
          program = builtins.toString (
            if system == "x86_64-linux" then
              let
                test = import ./nix/clickhouse-cluster.nix {
                  inherit pkgs;
                  clickhouseVersion = clickhouseTier.version;
                  sutura = shipped.nativeFor {
                    binary = builtins.head shipped.binaries;
                    profile = "ci";
                    features = [ "clickhouse" "tls" "distributed" ];
                  };
                  clickhouse = clickhouseTier.package;
                  clickhouseDriver = clickhouseAdbcHostDriver;
                  example = ./examples/single-player;
                };
              in
              pkgs.writeShellScript "sutura-clickhouse-cluster" ''
                set -euo pipefail
                if [ "$#" -ne 2 ] || [ "$1" != --out ]; then
                  echo 'usage: nix run .#clickhouse-cluster -- --out DIR' >&2
                  exit 2
                fi
                mkdir -p "$2"
                cp -LR ${test}/. "$2"/
              ''
            else
              pkgs.writeShellScript "sutura-clickhouse-cluster-not-on-${system}" ''
                echo 'only x86_64-linux runs the VM test' >&2
                exit 1
              ''
          );
        };

        apps.default-features = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-default-features" ''
            export PATH="${toolchain}/bin:$PATH"

            ${cargoLinkEnv}
            ${cargoWarmStart}
            exec cargo run -q --profile ci -p xtask -- check-default-features "$@"
          '');
        };

        # `nix run .#default-feature-tests` - the shipped feature set's tests actually RUN.
        #
        # An app for `apps.causality`'s reason (it shells out to cargo, which needs a registry and
        # a writable target directory), with the pinned cargo and nextest for `apps.deny`'s. It
        # takes NO profile argument: the gate derives cargo's profile from the stamp
        # `cargoWarmStart` leaves behind, so there is no flag to put on the wrong side of a `--`.
        # `xtask/src/default_feature_tests.rs` carries the whole argument.
        apps.default-feature-tests = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-default-feature-tests" ''
            export PATH="${toolchain}/bin:${pkgs.cargo-nextest}/bin:$PATH"

            ${cargoLinkEnv}
            ${cargoWarmStart}
            exec cargo run -q --profile ci -p xtask -- check-default-feature-tests "$@"
          '');
        };

        # `nix run .#crap` - the CRAP gate, outside the sandbox.
        #
        # `checks.crap` above is what CI runs and is the authority. This app exists for the
        # host that has nix and no dev shell: `nix/run-gate.sh` falls back to it, so a commit
        # hook on such a machine reaches the SAME pin rather than skipping.
        #
        # It supplies the pinned cargo as well as the two tools, for the reason `apps.deny`
        # gives at length: `nix run` puts only the named program on PATH, and a tool that
        # shells out to cargo would otherwise use whatever cargo the host happens to ship -
        # a second, unpinned toolchain, which is the drift this file exists to remove.
        apps.crap = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-crap" ''
            export PATH="${toolchain}/bin:${crap.cargoCrap}/bin:${crap.llvmCov}/bin:${pkgs.cargo-nextest}/bin:$PATH"

            ${cargoLinkEnv}
            exec cargo run -q --profile ci -p xtask -- crap "$@"
          '');
        };

        # Tools CI runs, from the LOCKED nixpkgs, and the three linters below made the rule: CI
        # reached them as `nix run nixpkgs#<tool>` and as `nix run .#pixi -- run zizmor`, so an
        # unreviewed mutable input, or a second pin nothing synchronised, decided what jobs holding
        # a write token reported. One authority per tool whose version decides its verdict - none
        # is in pixi.toml, and `cargo xtask check-pins` fails a tool named in both.
        apps.zizmor = {
          type = "app";
          program = "${pkgs.zizmor}/bin/zizmor";
        };
        apps.actionlint = {
          type = "app";
          program = "${actionlint}/bin/actionlint";
        };
        apps.shellcheck = {
          type = "app";
          program = "${pkgs.shellcheck}/bin/shellcheck";
        };

        # The text formatters, under the same one-authority rule as the three linters above:
        # what a formatter reports IS its version, so a second pin would be a second verdict.
        # Neither is in pixi.toml, and `cargo xtask check-pins` fails a tool named in both.
        # `nix/format-text.sh` is the only caller, so that its file list and these pins are one
        # decision rather than two.
        apps.dprint = {
          type = "app";
          program = "${dprint}/bin/dprint";
        };
        apps.ruff = {
          type = "app";
          program = "${pkgs.ruff}/bin/ruff";
        };

        apps.betterleaks = {
          type = "app";
          program = "${pkgs.betterleaks}/bin/betterleaks";
        };

        # The copy/paste detector (issue #474); not in pixi.toml (`cargo xtask check-pins`).
        apps.jscpd = {
          type = "app";
          program = "${jscpd}/bin/jscpd";
        };

        # The two supply-chain tools the release path runs, from the LOCKED nixpkgs for the
        # reason the block above states at length: `nix run nixpkgs#cosign` resolves through the
        # flake registry to whatever nixpkgs-unstable points at when the job runs, and one of the
        # jobs running them is the only job in this repository that holds a write token.
        #
        # NEITHER is in pixi.toml - `cargo xtask check-pins` fails a tool named in both - and for
        # both of them the version decides what they PRODUCE rather than only what they report.
        # That is a stronger reason to pin than the linters have: a signature bundle and an SBOM
        # are read by somebody else's verifier, months later, and a format change is silent on the
        # producing side.
        #
        # Apps rather than checks, and it is the `apps.deny` argument twice over. `cosign` reaches
        # Fulcio for a certificate and Rekor for a transparency entry, so in a nix build sandbox it
        # could only fail. `syft` needs no network to read a local image tarball - but the tarball
        # it reads is produced by a workflow step rather than by a derivation, so there is nothing
        # in a sandbox to point it at.
        apps.cosign = {
          type = "app";
          program = "${pkgs.cosign}/bin/cosign";
        };
        apps.syft = {
          type = "app";
          program = "${pkgs.syft}/bin/syft";
        };

        # The REFERENCE reader for the dependency list `cargo auditable` embeds - see
        # `nix/auditable.nix`. The pull-request link check runs it beside `syft` on every shipped
        # target, and it is a second tool rather than a redundant one: this one answers "is the
        # section there", `syft` answers "can the release path's reader parse it". A run where
        # the first passes and the second fails is the interesting one, and without both there
        # is no way to tell it from a build that stopped embedding.
        apps.rust-audit-info = {
          type = "app";
          program = "${pkgs.rust-audit-info}/bin/rust-audit-info";
        };

        # `reuse` on its own, so `just licences` and a host with nix but no dev shell reach the
        # SAME pin `checks.reuse` uses - which is why the program comes off `licensing.tool` rather
        # than off `pkgs` a second time: one expression, so the app and the check cannot resolve to
        # two different versions. Not in pixi.toml - `cargo xtask check-pins` fails a tool named in
        # both - and its version decides what it reports, which is this repo's stated reason for
        # nix being the only pin for such a tool.
        apps.reuse = {
          type = "app";
          program = "${licensing.tool}/bin/reuse";
        };

        # `just` itself, for the one workflow that needs the TASK LIST rather than a task.
        #
        # `docs.yml` runs `.github/scripts/check-task-citations.sh`, which checks every
        # `just <task>` a page cites against the names `just --summary` reports. The point of
        # that check is that it costs seconds instead of the 15m45s a Rust dependency closure
        # costs, so it cannot reach the list through `xtask` - and the list must come from
        # `just` rather than from a copy, because a second list of task names is the drift this
        # repository already has gates about.
        #
        # An app, from the locked nixpkgs, for the reason the block above states: the registry
        # form resolves to whatever nixpkgs-unstable points at when the job runs. Not in
        # pixi.toml either - `cargo xtask check-pins` fails a tool named in both - and no
        # verdict depends on its version here: it prints its own recipe names, so a bump can
        # change the FORMAT but cannot change what the authority is.
        apps.just = {
          type = "app";
          program = "${pkgs.just}/bin/just";
        };
        # The pinned cargo, for the one workflow that has to touch Cargo.lock. `nix develop`
        # was used here and could never have worked: this flake exposes no devShells.
        # writeShellApplication, not `toString (writeShellScript ...)`: the latter yields a
        # store path that nothing in the closure realises, so `nix run` fails with "No such
        # file or directory" naming the wrapper itself. An app whose program lives inside a
        # package gets that package built.
        apps.cargo = {
          type = "app";
          program = "${cargoWrapper}/bin/sutura-cargo";
        };
        # `nix run .#xtask` - every subcommand this repository already calls this way from
        # `ci.yml` and `release.yml` (`check-attribution`,
        # `attribution`, `crap-delta`), and now `hygiene` from `version-bump.yml`. An EXPLICIT
        # app rather than the one `nix run` synthesises implicitly from `packages.xtask`'s own
        # `meta.mainProgram`, because several of those subcommands shell out to `cargo metadata`
        # (`main.rs`'s `run_cargo_metadata`, `env::var("CARGO")` falling back to bare `cargo` on
        # `PATH`) and the implicit app puts nothing but the built binary itself there - a runner
        # with no system Rust toolchain would fail with `cargo: command not found`, a tooling
        # gap reported as a gate finding. Same fix as `apps.deny` above, for the same reason its
        # own header states: a second, unpinned toolchain reachable only by accident is the
        # drift this flake exists to remove. `self.packages.${system}.xtask` rather than a
        # second build: this app WRAPS the same derivation `packages.xtask` already is.
        apps.xtask = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-xtask" ''
            export PATH="${toolchain}/bin:${jscpd}/bin:$PATH"
            exec ${self.packages.${system}.xtask}/bin/xtask "$@"
          '');
        };
        # Classification reads git and the checkout, so it need not realise the general wrapper's
        # copy detector. The same xtask binary and its shared cargo artifacts still build on a miss.
        apps.classify = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-classify" ''
            exec ${self.packages.${system}.xtask}/bin/xtask classify "$@"
          '');
        };
        apps.ci-suites = {
          type = "app";
          program = builtins.toString (pkgs.writeShellScript "sutura-ci-suites" ''
            export PATH="${toolchain}/bin:$PATH"
            exec ${self.packages.${system}.xtask}/bin/xtask ci-suites "$@"
          '');
        };
        # `just api`. The writer for what `checks.api-docs` proves generates.
        apps.api-docs = {
          type = "app";
          program = "${apiDocsWriter}/bin/sutura-api-docs";
        };
        apps.git-cliff = {
          type = "app";
          program = "${pkgs.git-cliff}/bin/git-cliff";
        };

        # #149 branch 5: `nix run .#kind-smoke` - a real `kind` cluster, this chart installed,
        # two ready replicas and exact answers through each, then teardown. `nix/kind-smoke.nix`
        # carries what it proves and what it does not.
        apps.kind-smoke = {
          type = "app";
          program = "${kindSmokeRunner}/bin/sutura-kind-smoke";
        };

        # `helm`, for `release.yml`'s chart-publishing steps (#149 branch 4) - off `chart.helm`
        # rather than `pkgs` a second time, so the tool that packages and pushes the chart is
        # the SAME pinned binary `checks.helm-chart` (`nix/helm-chart.nix`) lints and renders it
        # with, on the rule every other pinned publishing tool here already follows.
        apps.helm = {
          type = "app";
          program = "${chart.helm}/bin/helm";
        };
        # `oras`, for pushing the Artifact Hub repository-metadata layer beside the chart -
        # #149 branch 4. Pinned for `apps.cosign`'s reason: its version decides the media types
        # and manifest shape it PRODUCES, not only what it reports.
        apps.oras = {
          type = "app";
          program = "${pkgs.oras}/bin/oras";
        };
        # No mkdocs or mike app, deliberately. The docs toolchain is Python, and it lives in
        # pixi's isolated `docs` environment - `pixi run --frozen -e docs docs`.
        #
        # It WAS here, as a `python3.withPackages`, and it did not work: mike shells out to
        # `mkdocs`, and the composed environment produced an mkdocs that ran but could not
        # import `pymdownx`, so `mike deploy` failed after naming the version. Two resolvers
        # for one interpreter is what that failure looks like. One resolver per language:
        # pixi owns Python, nix owns the rest.
        apps.pixi = {
          type = "app";
          program = "${pkgs.pixi}/bin/pixi";
        };

        # `just fuzz` and `just fuzz-smoke`. `nix/fuzz.nix` carries why it is an app rather than a
        # check; `fuzz/` carries what each target covers and what it does not.
        apps.fuzz = {
          type = "app";
          program = "${fuzzRunner}/bin/sutura-fuzz";
        };

        # `just fuzz-compile` and `ci.yml`'s `fuzz-compile` job: compile the fuzz targets, no
        # fuzzing, no cache writes. Named apart from `cargo xtask check-fuzz` (the unrelated
        # hygiene-sweep gate that verifies the manifest's wiring and compiles nothing).
        # `nix/fuzz-compile.nix` carries why this is a separate app from `apps.fuzz`.
        apps.fuzz-compile = {
          type = "app";
          program = "${fuzzCompileRunner}/bin/sutura-fuzz-compile";
        };

        # The Pulumi CLI, nix-pinned. CI adds `nix build .#pulumi`'s bin to PATH so the test-infra
        # stack under `test-infra/pulumi/google` runs the same CLI everywhere; the pypi `pulumi`
        # package is the Python SDK and is not a CLI, which is why the CLI is a nix package.
        apps.pulumi = {
          type = "app";
          program = "${pkgs.pulumi}/bin/pulumi";
        };

        formatter = pkgs.nixpkgs-fmt;
      });
}
