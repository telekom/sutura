//! `catalogs[].max_definitions_bytes` through the whole open path - `github.com/telekom/sutura#2071`,
//! `#2073`'s review blocking 2.
//!
//! **Why this is not inside `catalog.rs`'s own `mod tests`.** That module builds a
//! [`sutura_catalog_local::LocalCatalog`] by hand and calls `load_each` on it directly, so no
//! `max_definitions_bytes` an operator declared ever enters that cell - it could not have caught
//! the composer bug (`#2073` review blocking 1): `sutura_app::assemble::{assemble, assemble_linked}`
//! used to check the merged bundle against the bound-less `Definitions::assemble`
//! (`DefinitionsByteBound::default()`, 1 MiB) no matter what any contributor declared, and a test
//! that never constructs a declared bound cannot see it ignored. This file goes through
//! `sutura_config::Settings::load` and `super::{open_catalog, load}` - the actual composition-root
//! path a deployment runs - so a regression that reintroduces the bug (by, say, dropping the
//! `bound` parameter again) fails here.
//!
//! Both cells load the `examples/single-player` catalog from a scratch copy, so neither has to
//! hand-author a tree that satisfies every declared `DefinitionKind` from scratch.

use std::path::{Path, PathBuf};

use sutura_config::{Environment, Settings, Sources};

/// Every synthetic padding model `scratch_catalog` adds carries one description this long - large
/// enough that a few hundred of them clear the aggregate cap, comfortably under
/// `sutura_domain::catalog::MAX_DESCRIPTION_BYTES` (4 KiB) so growing the AGGREGATE never trips the
/// PER-DESCRIPTION cap `sutura_catalog_local`'s `authored.rs` enforces on each one individually -
/// `#2073`'s review blocking 1: a single 2 MiB description is refused there before a bundle is ever
/// composed, which cannot exercise the composer bug this file is about.
const PADDING_MODEL_DESCRIPTION_BYTES: usize = 3000;

/// A scratch copy of the example catalog, with `padding_models` extra synthetic models appended -
/// each its own file, one column, one `PADDING_MODEL_DESCRIPTION_BYTES`-long description - so a
/// caller can push the bundle's AGGREGATE authored bytes over an arbitrary count via many small,
/// individually legal declarations rather than one oversized one.
///
/// Copying rather than hand-authoring: `UnfaithfulDeclaration::Unprovided` refuses a markdown
/// tree that declares a `DefinitionKind` (every one of them, since `LocalCatalog::capabilities`
/// claims everything) and supplies none of it, and the example catalog is already a tree that
/// supplies every kind this adapter can produce - the same fixture `tests/example.rs` loads.
fn scratch_catalog(name: &str, padding_models: usize) -> PathBuf {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = repo_root.join("examples/single-player/catalog");
    let root = std::env::temp_dir().join(format!("sutura-cli-definitions-bound-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    copy_dir(&source, &root);
    if padding_models > 0 {
        let models_dir = root.join("models");
        let description = "x".repeat(PADDING_MODEL_DESCRIPTION_BYTES);
        for i in 0..padding_models {
            let doc = format!(
                "---\nkind: model\nname: padding_{i:04}\nsource: local\ntable: padding_tbl_{i:04}\ncolumns:\n  \
                 - name: id\n    type: BIGINT\n    nullable: false\n---\n{description}\n"
            );
            std::fs::write(models_dir.join(format!("padding_{i:04}.md")), doc).expect("a synthetic padding model is writable");
        }
    }
    root
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a scratch directory is creatable");
    for entry in std::fs::read_dir(from).expect("the source directory is readable") {
        let entry = entry.expect("a directory entry is readable");
        let dest = to.join(entry.file_name());
        if entry.file_type().expect("a file type is readable").is_dir() {
            copy_dir(&entry.path(), &dest);
        } else {
            std::fs::copy(entry.path(), &dest).expect("a file is copyable");
        }
    }
}

/// Settings declaring exactly one markdown catalog at `dir`, with the given
/// `max_definitions_bytes` (omitted when `None`, which resolves to the 1 MiB default).
fn settings_for(dir: &Path, max_definitions_bytes: Option<usize>) -> Settings {
    let bound = max_definitions_bytes.map_or_else(String::new, |bytes| format!("\n    max_definitions_bytes: {bytes}"));
    let overlay = format!(
        "catalogs:\n  - name: \"model\"\n    kind: \"markdown\"\n    dir: \"{}\"\n    data_dir: \"{}\"\n    \
         version: \"test-1\"{bound}\n",
        dir.display(),
        dir.display(),
    );
    let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
    Settings::load(&sources).expect("a declared markdown catalog with a well-formed bound loads")
}

/// A catalog whose authored content is pushed past the 1 MiB default composes once its own
/// `max_definitions_bytes` is raised - the composer bug `#2073`'s review caught: before the fix,
/// `sutura_app::assemble::{assemble, assemble_linked}` re-checked the merged bundle against the
/// bound-less `Definitions::assemble`, which is `DefinitionsByteBound::default()` (1 MiB)
/// regardless of what this catalog declared.
///
/// Grown via 400 small padding models (`400 * PADDING_MODEL_DESCRIPTION_BYTES` ≈ 1.14 MiB, each
/// description a fraction of the 4 KiB per-description cap) rather than one oversized one, so the
/// catalog adapter itself admits every individual declaration and only the COMPOSER's aggregate
/// check is exercised. Red at `db20a558a` (`#2073`'s pre-fix tree): the adapter's own `load_each`
/// pass admits the content - nothing here is individually over any per-item cap - and the composer
/// re-checks against the default bound regardless of what the catalog declared, so the raised-bound
/// half of this test refuses there too. Green now: `assemble`/`assemble_linked` take the caller's
/// `bound` rather than defaulting it.
#[test]
fn a_catalog_over_the_default_bound_loads_once_its_own_bound_is_raised() {
    let root = scratch_catalog("raised", 400);

    let default_settings = settings_for(&root, None);
    let default_catalogs = default_settings.catalogs();
    let opened = super::open_catalog(default_catalogs, None).expect("opening does not read file content");
    let refused = super::load(&opened).expect_err("over 1 MiB of authored content is refused at the default bound");
    assert!(
        refused.contains("authored bytes"),
        "expected the definitions-too-large refusal, got: {refused}"
    );

    let raised_settings = settings_for(&root, Some(4 * 1024 * 1024));
    let raised_catalogs = raised_settings.catalogs();
    let opened = super::open_catalog(raised_catalogs, None).expect("opening does not read file content");
    let pinned = super::load(&opened).expect("a raised max_definitions_bytes admits the same content");
    assert!(
        !pinned.definitions().models().is_empty(),
        "the bundle still carries its models"
    );

    drop(std::fs::remove_dir_all(&root));
}

/// A markdown catalog well under the 1 MiB default is still refused once its OWN declared bound is
/// set below what it authors - the per-catalog bound is read and enforced, not just defaulted.
#[test]
fn a_markdown_catalog_with_a_low_declared_bound_is_refused() {
    let root = scratch_catalog("low", 0);
    let settings = settings_for(&root, Some(1000));
    let catalogs = settings.catalogs();
    let opened = super::open_catalog(catalogs, None).expect("opening does not read file content");
    let refused = super::load(&opened).expect_err("the example catalog's authored content exceeds 1000 bytes");
    assert!(
        refused.contains("authored bytes") && refused.contains("limit is 1000"),
        "expected a definitions-too-large refusal naming the declared bound, got: {refused}"
    );
    drop(std::fs::remove_dir_all(&root));
}

// --- Mixed-kind catalog composition - `github.com/telekom/sutura#2127` --------------------------
//
// In-process, no live `DataHub` or RDBMS system, per
// `docs/adr/20261201063930-mixed-catalog-precedence.md`: a fake `DataHub` HTTP server
// (`sutura_catalog_datahub::test_support`) stands in for the metadata-adapter leg, markdown
// fixtures are hand-authored, and the RDBMS leg exercises only the `native_selection`-absence
// refusal `open_mixed_catalogs` raises before any connection is attempted.
//
// Every case goes through `super::{open_catalog, load}` (`sutura_config::Settings::load` first),
// the same composition-root path `crate::serve`/`crate::mcp` run - on base, before this PR, every
// one of these settings (more than one declared `catalog.kind`) is refused at `open_catalog`'s
// "every entry must share one kind" check, so each case here is red on base and green now.
//
// Helpers are feature-gated to exactly the tests that call them, so a default-feature build (where
// neither `datahub` nor `rdbms` is enabled) does not see them as unused.

/// A fresh scratch directory under the OS temp dir, unique per test and per call so two catalogs
/// in the same test never collide on disk.
#[cfg(any(feature = "datahub", feature = "rdbms"))]
fn scratch_dir(label: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("sutura-cli-mixed-{label}-{}-{n}", std::process::id()));
    drop(std::fs::remove_dir_all(&root));
    std::fs::create_dir_all(&root).expect("a scratch directory is creatable");
    root
}

#[cfg(any(feature = "datahub", feature = "rdbms"))]
fn write(dir: &Path, name: &str, content: &str) {
    std::fs::write(dir.join(name), content).expect("a fixture document is writable");
}

/// A markdown tree that declares and supplies exactly one metric (and its prose), over a model
/// this tree does not itself define - `read_unlinked` (`require_structure: false`) does not
/// require `structure`, so a metric-only contribution composes against a model another kind in
/// the mix supplies.
#[cfg(feature = "datahub")]
fn metric_only_markdown(label: &str, metric_name: &str, over_model: &str) -> PathBuf {
    let dir = scratch_dir(label);
    write(
        &dir,
        "declaration.md",
        "---\nkind: declaration\ndefinitions: [metrics, descriptions, grains]\nknowledge: []\n---\n",
    );
    write(
        &dir,
        "metric.md",
        &format!(
            "---\nkind: metric\nname: {metric_name}\nmodel: {over_model}\nmeasure:\n  simple: {{ aggregate: sum, column: amount_cents }}\ntime_column: order_date\ngrains: [month]\naudience: open\n---\nA markdown-authored metric over another kind's model.\n"
        ),
    );
    dir
}

/// A markdown tree declaring and supplying exactly one model, named `model_name`, with the given
/// one-line description - distinguishable content so a collision test can tell which side won.
#[cfg(any(feature = "datahub", feature = "rdbms"))]
fn model_only_markdown(label: &str, model_name: &str, description: &str) -> PathBuf {
    let dir = scratch_dir(label);
    write(
        &dir,
        "declaration.md",
        "---\nkind: declaration\ndefinitions: [structure, descriptions]\nknowledge: []\n---\n",
    );
    write(
        &dir,
        "model.md",
        &format!(
            "---\nkind: model\nname: {model_name}\nsource: local\ntable: {model_name}_tbl\ncolumns: [amount_cents, order_date, customer_id, status]\n---\n{description}\n"
        ),
    );
    dir
}

/// An OKF Table Schema descriptor directory with one table, named by the file stem - the format
/// `sutura_catalog_okf::tests` fixtures use.
#[cfg(feature = "datahub")]
fn okf_dir(label: &str, table: &str, description: &str) -> PathBuf {
    let dir = scratch_dir(label);
    write(
        &dir,
        &format!("{table}.yaml"),
        &format!("description: {description}\nfields:\n  - name: id\n    type: integer\n"),
    );
    dir
}

#[cfg(any(feature = "datahub", feature = "rdbms"))]
fn mixed_settings(overlay: &str) -> Settings {
    Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay.to_owned()))
        .expect("the overlay is well-formed sutura settings")
}

#[cfg(any(feature = "datahub", feature = "rdbms"))]
fn catalog_entry(name: &str, kind: &str, dir: &Path, extra: &str) -> String {
    format!(
        "  - name: \"{name}\"\n    kind: \"{kind}\"\n    dir: \"{}\"\n    data_dir: \"{}\"\n    version: \"test-1\"{extra}\n",
        dir.display(),
        dir.display(),
    )
}

#[cfg(feature = "datahub")]
mod fake_datahub {
    use std::path::PathBuf;

    use sutura_catalog_datahub::test_support::{FakeServer, happy_path_answers};

    /// A running fake `DataHub` server plus the `catalogs.<name>.{endpoint,token_file}` overlay
    /// keys it needs - `read_token` (`crate::catalog::read_token`) reads a real file from disk, so
    /// the token cannot be inlined.
    pub(super) struct Fixture {
        pub(super) server: FakeServer,
        pub(super) token_file: PathBuf,
    }

    impl Fixture {
        pub(super) fn start(label: &str) -> Self {
            let server = FakeServer::start(happy_path_answers());
            let token_file = super::scratch_dir(&format!("{label}-token")).join("token");
            std::fs::write(&token_file, "fake-datahub-token").expect("a token file is writable");
            Self { server, token_file }
        }

        pub(super) fn overlay_entry(&self, name: &str) -> String {
            // `dir`/`data_dir` are required for every non-`rdbms` kind (`CatalogSettings::parse_optional`)
            // even though a `datahub` catalog never reads them - any non-empty path satisfies the check.
            let unused_dir = super::scratch_dir(&format!("{name}-unused-dir"));
            format!(
                "  - name: \"{name}\"\n    kind: \"datahub\"\n    dir: \"{}\"\n    data_dir: \"{}\"\n    \
                 endpoint: \"{}\"\n    token_file: \"{}\"\n    metric_property: \"deployment_metric_document\"\n    \
                 version: \"test-1\"\n",
                unused_dir.display(),
                unused_dir.display(),
                self.server.endpoint(),
                self.token_file.display(),
            )
        }
    }
}

/// A markdown-authored metric composes over a model contributed by a fake `DataHub` catalog in the
/// same mixed deployment - the motivating case for `#2127`: neither kind alone could certify this
/// question, since the model is `DataHub`'s and the metric is hand-written.
#[cfg(feature = "datahub")]
#[test]
fn a_markdown_metric_composes_over_a_fake_datahub_model() {
    let fake = fake_datahub::Fixture::start("compose");
    let markdown_dir = metric_only_markdown("compose", "markdown_revenue", "bigquery__orders");

    let overlay = format!(
        "catalogs:\n{}{}",
        fake.overlay_entry("dh"),
        catalog_entry("md", "markdown", &markdown_dir, ""),
    );
    let settings = mixed_settings(&overlay);
    let opened = super::open_catalog(settings.catalogs(), None).expect("a mixed deployment of datahub + markdown opens");
    let pinned = super::load(&opened).expect("a metric-only markdown contribution composes over a datahub model");

    let model = sutura_domain::model::ModelName::parse("bigquery__orders").expect("a valid model name");
    let metric = sutura_domain::model::MetricName::parse("markdown_revenue").expect("a valid metric name");
    assert!(
        pinned.definitions().models().contains_key(&model),
        "expected the datahub-sourced model in the composed bundle"
    );
    assert!(
        pinned.definitions().metrics().contains_key(&metric),
        "expected the markdown-sourced metric in the composed bundle"
    );
}

/// A model declared by both a fake `DataHub` catalog and a markdown catalog collides; the higher
/// `precedence` wins, silently - run both directions by swapping which side has the higher weight.
#[cfg(feature = "datahub")]
#[test]
fn a_model_collision_is_resolved_by_precedence_either_direction() {
    // Direction 1: default weights. Datahub's default precedence (40) outranks markdown's (0),
    // so datahub's description wins without any explicit `precedence:` key.
    {
        let fake = fake_datahub::Fixture::start("collide-default");
        let markdown_dir = model_only_markdown("collide-default", "bigquery__orders", "The markdown description.");
        let overlay = format!(
            "catalogs:\n{}{}",
            fake.overlay_entry("dh"),
            catalog_entry("md", "markdown", &markdown_dir, ""),
        );
        let settings = mixed_settings(&overlay);
        let opened = super::open_catalog(settings.catalogs(), None).expect("the mixed deployment opens");
        let pinned = super::load(&opened).expect("default weights resolve the collision");
        let model = sutura_domain::model::ModelName::parse("bigquery__orders").expect("a valid model name");
        let won = pinned
            .definitions()
            .models()
            .get(&model)
            .expect("the model survives the collision");
        assert!(
            !won.description().contains("markdown description"),
            "expected datahub's higher default precedence to win, got: {}",
            won.description()
        );
    }

    // Direction 2: markdown's `precedence` is overridden above datahub's, flipping the winner.
    {
        let fake = fake_datahub::Fixture::start("collide-overridden");
        let markdown_dir = model_only_markdown("collide-overridden", "bigquery__orders", "The markdown description.");
        let overlay = format!(
            "catalogs:\n{}{}",
            fake.overlay_entry("dh"),
            catalog_entry("md", "markdown", &markdown_dir, "\n    precedence: 50"),
        );
        let settings = mixed_settings(&overlay);
        let opened = super::open_catalog(settings.catalogs(), None).expect("the mixed deployment opens");
        let pinned = super::load(&opened).expect("the overridden weight resolves the collision");
        let model = sutura_domain::model::ModelName::parse("bigquery__orders").expect("a valid model name");
        let won = pinned
            .definitions()
            .models()
            .get(&model)
            .expect("the model survives the collision");
        assert!(
            won.description().contains("markdown description"),
            "expected markdown's overridden higher precedence to win, got: {}",
            won.description()
        );
    }
}

/// Two catalogs declaring the same model at equal `precedence` is a typed startup refusal naming
/// both catalogs and the colliding model, rather than a silent, arbitrary pick.
#[cfg(feature = "datahub")]
#[test]
fn an_equal_weight_model_collision_is_refused_at_startup() {
    let fake = fake_datahub::Fixture::start("tie");
    let markdown_dir = model_only_markdown("tie", "bigquery__orders", "The markdown description.");
    let overlay = format!(
        "catalogs:\n{}{}",
        fake.overlay_entry("dh"),
        catalog_entry("md", "markdown", &markdown_dir, "\n    precedence: 40"),
    );
    let settings = mixed_settings(&overlay);
    let opened = super::open_catalog(settings.catalogs(), None).expect("the mixed deployment opens");
    let refused = super::load(&opened).expect_err("an equal-weight collision is refused rather than guessed");
    assert!(
        refused.contains("dh") && refused.contains("md"),
        "expected both catalog names, got: {refused}"
    );
    assert!(
        refused.contains("bigquery__orders"),
        "expected the colliding model named, got: {refused}"
    );
}

/// Markdown, a fake `DataHub` catalog and OKF together in one mix, each contributing a
/// non-colliding entity - the general "more than two kinds" shape, not just a pairwise one.
/// RDBMS is not a fourth leg here: it cannot be faked through the production open path without a
/// live database (its reader dials a real connection), so this case is the three kinds that a
/// fake HTTP server and two file-reading adapters can exercise offline.
#[cfg(feature = "datahub")]
#[test]
fn three_kinds_together_compose_their_non_colliding_entities() {
    let fake = fake_datahub::Fixture::start("three");
    let markdown_dir = metric_only_markdown("three", "markdown_revenue", "bigquery__orders");
    let okf_dir = okf_dir("three", "products", "The product catalog, from OKF.");

    let overlay = format!(
        "catalogs:\n{}{}{}",
        fake.overlay_entry("dh"),
        catalog_entry("md", "markdown", &markdown_dir, ""),
        catalog_entry("okf", "okf", &okf_dir, ""),
    );
    let settings = mixed_settings(&overlay);
    let opened = super::open_catalog(settings.catalogs(), None).expect("a three-kind deployment opens");
    let pinned = super::load(&opened).expect("three non-colliding kinds compose together");

    let dh_model = sutura_domain::model::ModelName::parse("bigquery__orders").expect("a valid model name");
    let md_metric = sutura_domain::model::MetricName::parse("markdown_revenue").expect("a valid metric name");
    let okf_model = sutura_domain::model::ModelName::parse("products").expect("a valid model name");
    assert!(
        pinned.definitions().models().contains_key(&dh_model),
        "expected the datahub model"
    );
    assert!(
        pinned.definitions().metrics().contains_key(&md_metric),
        "expected the markdown metric"
    );
    assert!(
        pinned.definitions().models().contains_key(&okf_model),
        "expected the OKF model"
    );
}

/// An RDBMS entry in a mixed deployment without a declared `native_selection` is refused before
/// any connection is attempted - `open_mixed_catalogs` keeps the restriction the former
/// `RdbmsWithMarkdown` path held, per the ADR. No live database is dialed: the refusal fires
/// while opening, ahead of `open_one_rdbms_catalog`.
#[cfg(feature = "rdbms")]
#[test]
fn an_rdbms_entry_without_native_selection_is_refused_in_a_mix() {
    let markdown_dir = model_only_markdown("rdbms-refusal", "orders", "A markdown model.");
    let overlay = format!(
        "security:\n  identity: single-user\n  single_user_because: a test\nsources:\n  warehouse:\n    kind: files\n    \
         data_dir: /srv/data\n    posture: shared-service-user\ncatalogs:\n{}  - name: \"dict\"\n    kind: \"rdbms\"\n    \
         version: \"test-1\"\n    source_alias: warehouse\n    environment: test\n    connection:\n      host: 127.0.0.1\n      \
         port: 5432\n      database: dictionary\n      user: reader\n      password_file: /run/secrets/dictionary\n      \
         transport_mode: plaintext\n",
        catalog_entry("md", "markdown", &markdown_dir, ""),
    );
    let settings = mixed_settings(&overlay);
    let refused = super::open_catalog(settings.catalogs(), None)
        .expect_err("an rdbms entry without native_selection is refused in a mixed deployment");
    assert!(
        refused.contains("native dictionary selection"),
        "expected the native-selection-absence refusal, got: {refused}"
    );
}
