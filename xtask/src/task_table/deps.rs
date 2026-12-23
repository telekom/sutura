//! Tasks that judge what the build PULLS IN and what it ships: pins, platform, features,
//! unused dependencies, the binaries declared, and the major version of a shared wire type.
//!
//! The seam is the dependency graph rather than the source: these rows read manifests, lockfiles
//! and nix, and a change to them is a supply-chain change rather than a refactor.

use crate::registry::{Edit, Falsifier, Kind, Paired, Reads, Task};
use crate::{
    arrow_major, check_lock_coverage, default_feature_tests, default_features, feature_remedies, mimalloc_defines, nix_platform,
    pins, shipped, unused_deps, vendor_count, warm_start,
};

/// `decide`'s own rule: the consumer builds into a directory the warmer never fills. The inputs
/// are every file the arms read.
const CHECK_WARM_START_PAIRED: Paired = Paired {
    inputs: &[
        "flake.nix",
        "nix",
        "xtask/src/causality.rs",
        "xtask/src/default_features.rs",
        "xtask/src/default_feature_tests.rs",
    ],
    violation: &[Edit {
        path: "xtask/src/causality.rs",
        find: "join(\"causality-target\")",
        replace: "join(\"causality-target-paired\")",
    }],
};

pub(crate) const TASKS: &[Task] = &[
    Task {
        name: "check-lock-coverage",
        description: "every Cargo.lock the repo walk finds is in dependabot.yml's cargo directories",
        kind: Kind::Hygiene(Reads::Code),
        falsifier: Falsifier {
            seeds: &[
                (
                    ".github/dependabot.yml",
                    "version: 2\nupdates:\n  - package-ecosystem: cargo\n    directory: \"/\"\n",
                ),
                ("fuzz/Cargo.lock", "# locked\n"),
                ("Cargo.lock", "# locked\n"),
            ],
            in_scope: Some("fuzz/Cargo.lock"),
            paired: None,
        },
        run: check_lock_coverage::run,
    },
    Task {
        name: "check-pins",
        description: "no tool is pinned by both nix and pixi",
        kind: Kind::Hygiene(Reads::Code),
        falsifier: Falsifier {
            seeds: &[
                ("flake.nix", "apps.zizmor = { type = \"app\"; };\n"),
                ("pixi.toml", "[dependencies]\nzizmor = \"1.0\"\n"),
            ],
            in_scope: Some("pixi.toml"),
            paired: None,
        },
        run: pins::run,
    },
    Task {
        // Beside `check-pins` because the subject is the same tree of nix expressions, read as
        // text. It exists because a deprecated `stdenv.is<Platform>` STILL EVALUATES: nixpkgs
        // warns and carries on, so one site survived here while every other had moved and nothing
        // failed. `Reads::Code`: no `docs/*.md` diff can change a nix file.
        name: "check-nix-platform",
        description: "no nix file reads a platform predicate off the deprecated stdenv alias",
        kind: Kind::Hygiene(Reads::Code),
        falsifier: Falsifier {
            seeds: &[],
            in_scope: Some("nix/platform.nix"),
            paired: None,
        },
        run: nix_platform::run,
    },
    Task {
        // Beside `check-pins` because it is the same shape of gate: two files, read as text
        // rather than evaluated, one value that has to be the same in both.
        name: "check-warm-start",
        description: "the warm start's directory, stamp, profile and sweep agree with what reads them",
        kind: Kind::Hygiene(Reads::Code),
        falsifier: Falsifier::paired(&CHECK_WARM_START_PAIRED),
        run: warm_start::run,
    },
    Task {
        name: "unused-deps",
        description: "every declared dependency is actually used",
        kind: Kind::Hygiene(Reads::Code),
        falsifier: Falsifier {
            // A one-member workspace whose crate declares a dependency no source names, so the
            // scan judges one declaration and refuses on the unused-dependency rule rather than on
            // the empty-scan floor the sweep's own `Cargo.toml` (`members = []`) would reach.
            seeds: &[
                ("Cargo.toml", "[workspace]\nresolver = \"3\"\nmembers = [\"bogus\"]\n"),
                (
                    "bogus/Cargo.toml",
                    "[package]\nname = \"bogus\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nunused_crate = \"1.0\"\n",
                ),
                ("bogus/src/lib.rs", "pub fn nothing() {}\n"),
            ],
            in_scope: Some("bogus/src/lib.rs"),
            paired: None,
        },
        run: unused_deps::run,
    },
    Task {
        name: "check-arrow",
        description: "one Arrow major in Cargo.lock, or an explained exception",
        kind: Kind::Hygiene(Reads::Code),
        falsifier: Falsifier {
            seeds: &[
                (
                    "Cargo.lock",
                    "[[package]]\nname = \"arrow\"\nversion = \"59.0.0\"\n\n[[package]]\nname = \"arrow-schema\"\nversion = \"60.0.0\"\n",
                ),
                ("devco/arrow-majors-allow", "59 2026-09-27 engine major\n"),
            ],
            in_scope: Some("Cargo.lock"),
            paired: None,
        },
        run: arrow_major::run,
    },
    Task {
        // Beside `check-arrow` for the same reason: a comparison between a named row and the
        // named files repeating its number, the same shape as the allowlist-versus-lock check
        // one row up. `Reads::Code`, per that payload's own rule: `VENDOR.md`, `Cargo.toml` and
        // `REUSE.toml` are prose, but none of them sits under `docs/`, and a `docs/*.md` diff
        // cannot change any of the three - "prose OUTSIDE docs/ is on this side too".
        name: "check-vendor-count",
        description: "VENDOR.md's mimalloc row cardinal matches its own enumeration and Cargo.toml/REUSE.toml's repeated count",
        kind: Kind::Hygiene(Reads::Code),
        falsifier: Falsifier {
            // A genuine cardinal-versus-enumeration mismatch (2 said, 1 enumerated) - the
            // own-rule seed `registry::Falsifier`'s doc asks for. Seeding `VENDOR.md` ALONE
            // was reviewed and measured wrong: `falsifier_tree`'s own `Cargo.toml` carries no
            // mimalloc mention and writes no `REUSE.toml` at all, so BOTH repeaters land on the
            // absent-input floor (`SiteFinding::Absent`) rather than the substantive comparison
            // - measured, deleting the comparison outright left the sweep's own
            // `Verdict::Fail` assertion PASSING, exactly the masked-refusal shape
            // `github.com/telekom/sutura#371` exists to catch. Seeding a matching-but-wrong
            // cardinal into both repeaters removes the mask: each reads a real value (two), so
            // the row's own mismatch is the only thing left standing between this tree and a
            // clean bill.
            seeds: &[
                (
                    "VENDOR.md",
                    "| `vendor/mimalloc_rust/**` | up | MIT | abc | 2026-01-01 | Two local changes. (1) one thing. |\n",
                ),
                ("Cargo.toml", "[workspace]\nmembers = []\n# two local changes\n"),
                ("REUSE.toml", "# two local changes\n"),
            ],
            in_scope: Some("VENDOR.md"),
            paired: None,
        },
        run: vendor_count::run,
    },
    Task {
        // Beside `check-vendor-count`: one declaration, read as text, and the files that had to
        // spell it a second time. `Reads::Code` - `.cargo/config.toml`, a `.nix` file and a build
        // script; none sits under `docs/`. The seed weakens ONE value and carries readers that read and
        // apply the list, so the own-rule finding is the only one standing between this tree and a clean bill.
        name: "check-mimalloc-defines",
        description: "the allocator's security defines are one forced list in .cargo/config.toml that the build script and nix read, and none is written a second time",
        kind: Kind::Hygiene(Reads::Code),
        falsifier: Falsifier {
            seeds: &[
                (
                    ".cargo/config.toml",
                    "[env]\nMIMALLOC_DEFINES = { value = \"MI_SECURE=3 MI_PADDING_CHECK_BYTES=1\", force = true }\n",
                ),
                (
                    "nix/mimalloc.nix",
                    "list = (builtins.fromTOML (builtins.readFile ../.cargo/config.toml)).env.MIMALLOC_DEFINES.value;\n",
                ),
                (
                    "vendor/mimalloc_rust/libmimalloc-sys/build.rs",
                    "let defines = posture::resolve(env::var(\"MIMALLOC_DEFINES\").ok().as_deref(), secure);\nfor define in &defines { build.define(define.name(), define.value()); }\n",
                ),
            ],
            in_scope: Some(".cargo/config.toml"),
            paired: None,
        },
        run: mimalloc_defines::run,
    },
    Task {
        // Beside `check-shared-client` because it is the same shape again: one declaration, read
        // as text, and every place that had to spell it a second time. Here the declaration is
        // `nix/shipped.nix`'s `binaries` list and the copies are `BINARIES` in two workflows and
        // an input default in two composite actions - which cannot be derived from it, because a
        // matrix takes literals and a job cannot evaluate a flake before installing nix.
        //
        // `Reads::Prose` because its second rule reads `docs/**` - the documented `cargo build
        // --features` a `probeFeatures` entry has to cover. Declared here rather than left at
        // `Code`, which is the failure `docs/hygiene-sweep.md` records for `check-crap`: a gate whose
        // inputs grew into `docs/` while its classification did not.
        name: "check-shipped-binaries",
        description: "every release-path binary literal equals nix/shipped.nix, every documented feature build is probed, and unrequired shipped adapters are refused as a fifth rule",
        kind: Kind::Hygiene(Reads::Prose),
        falsifier: Falsifier {
            // The feature build is documented and probed; only the release literal drifts. The
            // seeded nix also carries a `required` list, and a real manifest is seeded beside it,
            // so the unrequired rule reads its own input rather than refusing on the missing-file
            // floor that would mask it from a drift mutation.
            seeds: &[
                (
                    "nix/shipped.nix",
                    "binaries = [\n  { bin = \"sutura\"; package = \"sutura-cli\"; probeFeatures = [ \"bigquery\" ]; }\n];\nrequired = { sutura = [ \"axum\" ]; };\n",
                ),
                ("crates/sutura-cli/Cargo.toml", "[features]\n"),
                (
                    ".github/workflows/release.yml",
                    "name: release\nenv:\n  BINARIES: sutura-serve\njobs:\n  link:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          test -n \"$BINARIES\" || exit 1\n          nix build \".#feature-probes-${TARGET}\"\n          if [ ! -s \"$manifest\" ]; then exit 1; fi\n          for bin in $BINARIES; do echo \"$bin\"; done\n",
                ),
                (".github/actions/build-artefacts/action.yml", "name: build-artefacts\n"),
                ("docs/index.md", "# Index\n"),
                (
                    "docs/probe.md",
                    "```bash\ncargo build --release -p sutura-cli --features bigquery\n```\n",
                ),
            ],
            in_scope: Some(".github/workflows/release.yml"),
            paired: None,
        },
        run: shipped::run,
    },
    Task {
        // Beside `check-shipped-binaries` because it reads the same declaration, and STANDALONE
        // rather than hygiene for `check-attribution`'s reason: it invokes cargo, so it
        // needs a resolvable registry and a target directory the nix sandbox has not got, so `just
        // gates` is its caller. The lane it covers is the one every other compiling gate is blind
        // to; CI reaches it as `nix run .#default-features` in the `shipped-features` job, and it
        // takes no argument there - the profile is derived, not passed. The module's header says why.
        name: "check-default-features",
        description: "every shipped package compiles and lints at cargo's default features",
        kind: Kind::Standalone,
        falsifier: Falsifier::declared_in_programme(),
        run: default_features::run,
    },
    Task {
        // The other half of the line above, and it is a separate task because the two cost
        // different amounts: that one stops at metadata, this one links and RUNS. Standalone for
        // the same reason, and it reads the same declaration. What it closes is a whole category
        // of test that was compiled by that gate and executed by no venue at all - the module's
        // header carries the count and the measurement.
        name: "check-default-feature-tests",
        description: "every shipped package runs its tests at cargo's default features",
        kind: Kind::Standalone,
        falsifier: Falsifier::declared_in_programme(),
        run: default_feature_tests::run,
    },
    Task {
        // Beside `check-refusal-coverage` because it is the other half of the same subject: that
        // one asks whether a refusal is named, this one whether the REMEDY it prints can be
        // acted on. `github.com/telekom/sutura#246` made a gate's own remedy resolve; this is the
        // same rule where the claim is about the manifest rather than about the justfile.
        name: "check-feature-remedies",
        description: "a refusal that says to rebuild names a feature the crate declares",
        kind: Kind::Hygiene(Reads::Code),
        falsifier: Falsifier {
            seeds: &[
                (
                    "crates/thing/src/lib.rs",
                    "fn refuse() -> &'static str { \"Build thing with --features bogus\" }\n",
                ),
                ("crates/thing/Cargo.toml", "[features]\ntls = []\n"),
            ],
            in_scope: Some("crates/thing/src/lib.rs"),
            paired: None,
        },
        run: feature_remedies::run,
    },
];
