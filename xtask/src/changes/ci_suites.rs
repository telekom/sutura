//! Select QA suites from the manifest and the workspace's conservative dependency graph.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::{affected, changed_paths, classify};
use crate::{Verdict, repo};

const MANIFEST: &str = "devco/ci-suites.json";

#[derive(Clone, Copy, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum Venue {
    Standard,
    Kvm,
    BigQuery,
    Caller,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Suite {
    id: String,
    venue: Venue,
    timeout: u16,
    #[serde(default, skip_serializing)]
    before_merge: bool,
    #[serde(default, skip_serializing)]
    always: bool,
    #[serde(default, skip_serializing)]
    advisory_pr_check: Option<String>,
    #[serde(default, skip_serializing)]
    areas: Vec<String>,
    #[serde(skip_serializing)]
    categories: Vec<String>,
    #[serde(skip_serializing)]
    paths: Vec<String>,
    #[serde(skip_serializing)]
    crates: Vec<String>,
    #[serde(default, skip_serializing)]
    checks: Vec<String>,
}

impl Suite {
    fn passed(&self, green: &BTreeSet<String>) -> bool {
        if self.advisory_pr_check.as_ref().is_some_and(|check| green.contains(check)) {
            return true;
        }
        match self.venue {
            Venue::Standard | Venue::Kvm => green.contains(&format!("qa / suite ({})", self.id)),
            Venue::BigQuery => green.contains(&self.id),
            Venue::Caller => !self.checks.is_empty() && self.checks.iter().all(|check| green.contains(check)),
        }
    }
}

#[derive(Deserialize)]
struct Metadata {
    workspace_root: PathBuf,
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    manifest_path: PathBuf,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    path: Option<PathBuf>,
}

/// All optional, build and dev path edges participate. A missing root widens the selection.
fn affected_crates(metadata: &Metadata, paths: &[String]) -> Option<BTreeSet<String>> {
    let packages: BTreeMap<&str, &Package> = metadata.packages.iter().map(|p| (p.name.as_str(), p)).collect();
    if packages.is_empty() || packages.len() != metadata.packages.len() {
        return None;
    }
    let mut affected = BTreeSet::new();
    for path in paths {
        let mut matched = false;
        for (name, package) in &packages {
            let dir = package.manifest_path.parent()?.strip_prefix(&metadata.workspace_root).ok()?;
            if Path::new(path).starts_with(dir) {
                matched = true;
                affected.insert(String::from(*name));
            }
        }
        if path.starts_with("crates/") && !matched {
            return None;
        }
    }
    loop {
        let consumers: Vec<String> = metadata
            .packages
            .iter()
            .filter(|p| {
                !affected.contains(&p.name)
                    && p.dependencies
                        .iter()
                        .any(|dependency| dependency.path.is_some() && affected.contains(&dependency.name))
            })
            .map(|p| p.name.clone())
            .collect();
        if consumers.is_empty() {
            return Some(affected);
        }
        affected.extend(consumers);
    }
}

// None means shared code changed or the affected set could not be established.
fn affected_suites<'a>(suites: &'a [Suite], paths: &[String], base: &str, metadata: &Metadata) -> Option<Vec<&'a Suite>> {
    let known: BTreeSet<&str> = metadata.packages.iter().map(|p| p.name.as_str()).collect();
    let complete = suites
        .iter()
        .flat_map(|suite| suite.crates.iter())
        .all(|name| known.contains(name.as_str()));
    if !complete {
        return None;
    }
    let names_path = |suite: &Suite| {
        suite
            .paths
            .iter()
            .any(|pattern| paths.iter().any(|path| repo::matches(pattern, path)))
    };
    // A page only a Rust test reads decides no area, category or crate for a QA suite; a suite that
    // reads one names it in `paths`. An empty diff is not "only pages": it fails open below.
    let rest: Vec<String> = paths
        .iter()
        .filter(|path| !super::read_by_rust_tests_only(path))
        .cloned()
        .collect();
    if rest.is_empty() && !paths.is_empty() {
        return Some(suites.iter().filter(|suite| names_path(suite)).collect());
    }
    let areas = classify(&rest);
    let categories = affected::derive(&rest, Some(base));
    if areas.needs("nix") || areas.run_all || categories.core {
        return None;
    }
    let crates = affected_crates(metadata, &rest)?;
    Some(
        suites
            .iter()
            .filter(|suite| {
                suite.areas.iter().any(|area| areas.needs(area))
                    || suite.categories.iter().any(|category| categories.needs(category))
                    || names_path(suite)
                    || suite.crates.iter().any(|name| crates.contains(name))
            })
            .collect(),
    )
}

fn load_manifest(root: &Path) -> Result<Vec<Suite>, String> {
    let source = std::fs::read_to_string(root.join(MANIFEST)).map_err(|e| format!("cannot read {MANIFEST}: {e}"))?;
    let suites: Vec<Suite> = serde_json::from_str(&source).map_err(|e| format!("invalid {MANIFEST}: {e}"))?;
    let mut ids = BTreeSet::new();
    for suite in &suites {
        if !ids.insert(suite.id.as_str())
            || suite.id.is_empty()
            || !suite
                .id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
            || !(1..=120).contains(&suite.timeout)
            || (suite.venue == Venue::Caller) == suite.checks.is_empty()
            || (!suite.always
                && suite.areas.is_empty()
                && suite.categories.is_empty()
                && suite.paths.is_empty()
                && suite.crates.is_empty())
        {
            return Err(format!("invalid QA suite in {MANIFEST}: {}", suite.id));
        }
    }
    if ids.is_empty() {
        return Err(format!("{MANIFEST} names no QA suites"));
    }
    Ok(suites)
}

/// The linked-driver exercise stays in the matrix for either adapter.
pub(crate) fn linked_driver_is_enrolled(root: &Path) -> bool {
    load_manifest(root).is_ok_and(|suites| {
        suites.iter().any(|suite| {
            suite.id == "bigquery-driver"
                && suite.venue == Venue::Standard
                && !suite.before_merge
                && suite.advisory_pr_check.is_none()
                && ["data_source_bigquery", "data_source_postgres"]
                    .iter()
                    .all(|name| suite.categories.iter().any(|category| category == *name))
        })
    })
}

/// IDs that the reusable QA workflow can select for a live matrix exemption.
pub(crate) fn ids(root: &Path) -> Result<Vec<String>, String> {
    Ok(load_manifest(root)?.into_iter().map(|suite| suite.id).collect())
}

#[derive(Clone, Copy)]
enum Run<'a> {
    All,
    Main,
    MainQueue { tested: &'a str },
    Pr(Option<&'a str>),
    Queue { base: &'a str, tested: &'a str },
}

fn sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn tree(commit: &str) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .args(["rev-parse", "--verify", &format!("{commit}^{{tree}}")])
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

fn graph() -> Option<Metadata> {
    serde_json::from_value(crate::cargo_metadata(&["--no-deps", "--all-features"]).ok()?).ok()
}

fn changes_since_tested<'a>(suites: &'a [Suite], tested: &str, metadata: &Metadata) -> Option<Vec<&'a Suite>> {
    if tree(tested)? == tree("HEAD")? {
        return Some(Vec::new());
    }
    affected_suites(suites, &changed_paths(tested)?, tested, metadata)
}

#[derive(Default)]
struct SuiteSelection<'a> {
    selected: Vec<&'a Suite>,
    reused: Vec<&'a Suite>,
}

impl<'a> SuiteSelection<'a> {
    fn iter(&self) -> std::slice::Iter<'_, &'a Suite> {
        self.selected.iter()
    }
}

fn planned_suites<'a>(
    suites: &'a [Suite],
    topic: &[&Suite],
    changed_since_pr: Option<&[&Suite]>,
    green: &BTreeSet<String>,
) -> SuiteSelection<'a> {
    let mut selected = Vec::new();
    let mut reused = Vec::new();
    for suite in suites {
        let changed_on_main = changed_since_pr.is_some_and(|delta| delta.iter().any(|other| other.id == suite.id));
        let required = changed_on_main || suite.always || topic.iter().any(|other| other.id == suite.id);
        let inherited = required && changed_since_pr.is_some() && !changed_on_main && suite.passed(green);
        if inherited {
            println!("ci-suites: reusing PR verdict for {}", suite.id);
            reused.push(suite);
        } else if required {
            selected.push(suite);
        }
    }
    SuiteSelection { selected, reused }
}

fn select_changed<'a>(suites: &'a [Suite], base: &str, tested: Option<&str>) -> Option<SuiteSelection<'a>> {
    let metadata = graph()?;
    let paths = changed_paths(base)?;
    let topic = match affected_suites(suites, &paths, base, &metadata) {
        Some(topic) => topic,
        None if tested
            .is_some_and(|commit| tree(commit).is_some_and(|tested_tree| tree("HEAD").as_ref() == Some(&tested_tree))) =>
        {
            suites.iter().collect()
        }
        None => return None,
    };
    let since_pr = match tested {
        Some(commit) => Some(changes_since_tested(suites, commit, &metadata)?),
        None => None,
    };
    Some(planned_suites(suites, &topic, since_pr.as_deref(), &green_jobs()))
}

fn green_jobs() -> BTreeSet<String> {
    std::env::var("GREEN_JOBS")
        .ok()
        .and_then(|value| serde_json::from_str::<BTreeSet<String>>(&value).ok())
        .unwrap_or_default()
}

/// Emit the matrix and selected IDs used by the standalone, credentialed and called jobs.
pub(crate) fn run(args: &[String]) -> Verdict {
    let mode = match args {
        [all] if all == "--all" => Run::All,
        [main] if main == "--main" => Run::Main,
        [main_queue, tested] if main_queue == "--main-queue" && sha(tested) => Run::MainQueue { tested },
        [pr] if pr == "--pr" => Run::Pr(None),
        [pr, base] if pr == "--pr" && sha(base) => Run::Pr(Some(base)),
        [queue, base, tested] if queue == "--queue" && sha(base) && sha(tested) => Run::Queue { base, tested },
        _ => {
            eprintln!("ci-suites: expected --all, --main, --main-queue <tested>, --pr [<base>], or --queue <base> <tested>");
            return Verdict::Usage;
        }
    };
    match emit(mode) {
        Ok(()) => Verdict::Pass,
        Err(cause) => {
            eprintln!("ci-suites: {cause}");
            Verdict::Fail
        }
    }
}

fn select_mode<'a>(suites: &'a [Suite], mode: Run<'_>) -> SuiteSelection<'a> {
    let selected = match mode {
        Run::All => suites.iter().collect(),
        Run::Main => suites.iter().filter(|suite| !suite.before_merge).collect(),
        Run::MainQueue { tested } => {
            let exact = tree(tested).is_some_and(|tested| tree("HEAD").as_ref() == Some(&tested));
            let (green, receipts) = if exact {
                (
                    green_jobs(),
                    main_queue_receipts(std::env::var("MAIN_QUEUE_SUITE_RECEIPTS").ok().as_deref(), tested, suites),
                )
            } else {
                (BTreeSet::new(), BTreeSet::new())
            };
            suites
                .iter()
                .filter(|suite| !suite.before_merge)
                .filter(|suite| {
                    if suite.passed(&green) || receipts.contains(&suite.id) {
                        println!("ci-suites: reusing merge-queue verdict for {}", suite.id);
                        return false;
                    }
                    true
                })
                .collect()
        }
        Run::Pr(base) => base
            .and_then(|base| select_changed(suites, base, None))
            .map_or_else(|| suites.iter().collect::<Vec<_>>(), |plan| plan.selected)
            .into_iter()
            .filter(|suite| suite.advisory_pr_check.is_none())
            .collect(),
        Run::Queue { base, tested } => {
            if let Some(plan) = select_changed(suites, base, Some(tested)) {
                return plan;
            }
            eprintln!("ci-suites: shared or unknown changes, selecting every suite");
            suites.iter().collect()
        }
    };
    SuiteSelection {
        selected,
        reused: Vec::new(),
    }
}

fn main_queue_receipts(raw: Option<&str>, tested: &str, suites: &[Suite]) -> BTreeSet<String> {
    let Some(value) = raw.and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok()) else {
        return BTreeSet::new();
    };
    if value.get("sha").and_then(serde_json::Value::as_str) != Some(tested)
        || value
            .get("run_id")
            .and_then(serde_json::Value::as_u64)
            .is_none_or(|id| id == 0)
        || value
            .get("attempt")
            .and_then(serde_json::Value::as_u64)
            .is_none_or(|attempt| attempt == 0)
    {
        return BTreeSet::new();
    }
    let known: BTreeSet<&str> = suites.iter().map(|suite| suite.id.as_str()).collect();
    value
        .get("suite_ids")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .filter(|id| known.contains(id))
        .map(String::from)
        .collect()
}

fn emit(mode: Run<'_>) -> Result<(), String> {
    let suites = load_manifest(Path::new("."))?;
    let selection = select_mode(&suites, mode);
    let ordinary: Vec<&Suite> = selection
        .iter()
        .copied()
        .filter(|suite| matches!(suite.venue, Venue::Standard | Venue::Kvm))
        .collect();
    let ids: Vec<&str> = selection.iter().map(|suite| suite.id.as_str()).collect();
    let reused_ids: Vec<&str> = selection.reused.iter().map(|suite| suite.id.as_str()).collect();
    let plan =
        serde_json::json!({ "selected": ids, "reused": reused_ids, "matrix": { "include": ordinary }, "count": ordinary.len() });
    println!("ci-suites: selected {ids:?}");
    if let Ok(output) = std::env::var("GITHUB_OUTPUT") {
        let mut target = std::fs::OpenOptions::new()
            .append(true)
            .open(output)
            .map_err(|e| e.to_string())?;
        writeln!(target, "suite-plan={plan}").map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passed_suites(root: &Path, green: &[&str]) -> Vec<String> {
        let green = green.iter().map(|name| String::from(*name)).collect();
        load_manifest(root)
            .expect("suite manifest")
            .into_iter()
            .filter(|suite| suite.passed(&green))
            .map(|suite| suite.id)
            .collect()
    }

    /// The acceptance verdict does not stand in for either of the native shards.
    #[test]
    fn oracle_receipts_distinguish_acceptance_native_and_legacy() {
        let root = crate::repo::root().expect("repository root");
        let acceptance = "qa / suite (oracle-tier)";
        let native = "qa / suite (oracle-native)";
        let legacy = "qa / suite (oracle-legacy)";
        for (green, expected) in [
            (vec![acceptance], vec!["oracle-tier"]),
            (vec![acceptance, native], vec!["oracle-tier", "oracle-native"]),
            (vec![native, legacy], vec!["oracle-native", "oracle-legacy"]),
            (
                vec![acceptance, native, legacy],
                vec!["oracle-tier", "oracle-native", "oracle-legacy"],
            ),
            (vec!["qa / suite (oracle-native-extra)"], vec![]),
        ] {
            assert_eq!(passed_suites(&root, &green), expected);
        }
    }

    #[test]
    fn a_changed_leaf_selects_its_transitive_consumers_and_unknown_crates_widen() {
        let metadata: Metadata = serde_json::from_value(serde_json::json!({
            "workspace_root": "/fixture",
            "packages": [
                {"name": "leaf", "manifest_path": "/fixture/crates/leaf/Cargo.toml", "dependencies": []},
                {"name": "mid", "manifest_path": "/fixture/crates/mid/Cargo.toml",
                 "dependencies": [{"name": "leaf", "path": "/fixture/crates/leaf"}]},
                {"name": "top", "manifest_path": "/fixture/crates/top/Cargo.toml",
                 "dependencies": [{"name": "mid", "path": "/fixture/crates/mid"}]},
                {"name": "peer", "manifest_path": "/fixture/crates/peer/Cargo.toml",
                 "dependencies": [{"name": "leaf", "path": null}]}
            ]
        }))
        .expect("metadata fixture");
        let changed = affected_crates(&metadata, &[String::from("crates/leaf/src/lib.rs")]).expect("known crate path");
        assert_eq!(changed, BTreeSet::from_iter(["leaf", "mid", "top"].map(String::from)));
        assert!(affected_crates(&metadata, &[String::from("crates/deleted/src/lib.rs")]).is_none());
    }

    #[test]
    fn a_suite_changed_on_main_runs_even_when_the_topic_did_not_touch_it() {
        let root = crate::repo::root().expect("repository root");
        let suites = load_manifest(&root).expect("suite manifest");
        let bigquery = suites
            .iter()
            .find(|one| one.id == "bigquery-conformance")
            .expect("BigQuery suite");
        let oracle = suites.iter().find(|one| one.id == "oracle-native").expect("Oracle suite");
        let green = BTreeSet::from([
            String::from("bigquery-conformance"),
            String::from("qa / suite (oracle-native)"),
        ]);
        let selected = planned_suites(&suites, &[bigquery], Some(&[oracle]), &green);
        assert!(
            selected.iter().any(|one| one.id == "oracle-native"),
            "main changed the Oracle venue"
        );
        assert!(
            !selected.iter().any(|one| one.id == "bigquery-conformance"),
            "the same BigQuery venue was already green"
        );

        let without_evidence = planned_suites(&suites, &[bigquery], Some(&[oracle]), &BTreeSet::new());
        assert!(without_evidence.iter().any(|one| one.id == "oracle-native"));
        assert!(without_evidence.iter().any(|one| one.id == "bigquery-conformance"));
    }

    #[test]
    fn smoke_suites_are_advisory_on_an_ordinary_pr_and_selected_in_full_mode() {
        let root = crate::repo::root().expect("repository root");
        let suites = load_manifest(&root).expect("suite manifest");
        for (mode, absent) in [
            (Run::Pr(None), &["kind-smoke", "demo-container"][..]),
            (
                Run::Main,
                &["cross-link", "e2e-datahub-adbc", "kind-smoke", "demo-container"][..],
            ),
            (Run::All, &[][..]),
        ] {
            let selected = select_mode(&suites, mode);
            for suite in &suites {
                assert_eq!(
                    selected.iter().any(|one| one.id == suite.id),
                    !absent.contains(&suite.id.as_str()),
                    "{}",
                    suite.id
                );
            }
        }
    }

    #[test]
    fn a_smoke_skip_requires_an_exact_successful_pr_check() {
        let root = crate::repo::root().expect("repository root");
        for (green, expected) in [
            (&["ci-aggregate", "qa / integration-verdict"][..], &[][..]),
            (&["kind-smoke"][..], &["kind-smoke"][..]),
            (&["demo-container / smoke-test"][..], &["demo-container"][..]),
            (
                &["qa / suite (kind-smoke)", "qa / demo / smoke-test"][..],
                &["kind-smoke", "demo-container"][..],
            ),
            (&["kind-smoke-replay", "demo-container / smoke-test (old)"][..], &[][..]),
        ] {
            assert_eq!(passed_suites(&root, green), expected);
        }
    }

    // The tests below use the REAL dependency graph (`graph()`, a `cargo metadata` subprocess) and
    // the REAL suite manifest, because the fix under test is precisely about matching
    // `affected_suites` against the actual `Cargo.toml` dependency edges and `devco/ci-suites.json`
    // categories - a synthetic fixture would only prove the test author's model of the graph, not
    // this repository's. `affected::derive` (inside `affected_suites`) also does a real,
    // cwd-relative registry read, so this follows the established `set_current_dir` pattern from
    // `falsifier.rs` and friends: process-global, so it must run under nextest (one process per
    // test), never under plain `cargo test`.
    fn with_repo_cwd<T>(f: impl FnOnce() -> T) -> T {
        assert!(
            std::env::var_os("NEXTEST").is_some(),
            "this test moves the process's current directory; run it under `just test` \
             (cargo-nextest, one process per test), never a bare `cargo test`."
        );
        let root = crate::repo::root().expect("repository root");
        let original = std::env::current_dir().expect("a current directory");
        std::env::set_current_dir(&root).expect("point the process at the repository root");
        let result = f();
        std::env::set_current_dir(&original).expect("restore the current directory");
        result
    }

    // A datahub crate change plus its standard Claim-Cell/causality companion files
    // (`devco/causality-no-base-exemptions`, `devco/ignored-tests`) - exactly PR #2148's diff
    // shape. Before the `causality_inputs` area (`xtask/src/areas.rs`) existed, either companion
    // path matched no area, fell open to `run_all`, and `run_all` subsuming every area
    // (`Classification::needs`) made `affected_suites` return `None` - a datahub-only diff then
    // ran the full matrix, every Oracle suite included - this is red on base and green with the
    // fix.
    #[test]
    fn a_datahub_diff_with_its_causality_companions_does_not_select_oracle() {
        with_repo_cwd(|| {
            let root = crate::repo::root().expect("repository root");
            let suites = load_manifest(&root).expect("suite manifest");
            let metadata = graph().expect("cargo metadata should succeed in-tree");
            let base = "0".repeat(40);
            let paths = vec![
                String::from("crates/sutura-catalog-datahub/src/lib.rs"),
                String::from("devco/causality-no-base-exemptions"),
                String::from("devco/ignored-tests"),
            ];
            let selected =
                affected_suites(&suites, &paths, &base, &metadata).expect("a datahub-only change is a computable plan");
            let ids: BTreeSet<&str> = selected.iter().map(|suite| suite.id.as_str()).collect();
            assert!(ids.contains("datahub-tier"), "{ids:?}");
            for oracle_suite in ["oracle-tier", "oracle-native", "oracle-legacy", "multi-node-oracle"] {
                assert!(!ids.contains(oracle_suite), "{oracle_suite} selected by {ids:?}");
            }
        });
    }

    // The four pages `areas::AREAS`'s `rust` row lists for a Rust test that opens them. None is an
    // input of a QA suite, so a diff that touches only them ran all of them
    // (`rust` -> `build` selected `cross-link`, "matches no category" selected the rest).
    const TEST_READ_PAGES: [&str; 4] = [
        "docs/serving.md",
        "docs/serving-behind-a-gateway.md",
        "docs/getting-started.md",
        "docs/examples/single-player.md",
    ];

    #[test]
    fn a_page_only_a_rust_test_reads_selects_no_qa_suite() {
        with_repo_cwd(|| {
            let root = crate::repo::root().expect("repository root");
            let suites = load_manifest(&root).expect("suite manifest");
            let metadata = graph().expect("cargo metadata should succeed in-tree");
            let base = "0".repeat(40);
            for page in TEST_READ_PAGES {
                assert!(super::super::read_by_rust_tests_only(page), "{page}");
                for paths in [vec![String::from(page)], vec![String::from(page), String::from("README.md")]] {
                    let selected = affected_suites(&suites, &paths, &base, &metadata)
                        .unwrap_or_else(|| panic!("{paths:?} is a computable plan"));
                    let ids: Vec<&str> = selected.iter().map(|suite| suite.id.as_str()).collect();
                    assert!(ids.is_empty(), "{paths:?} selected {ids:?}");
                }
            }
        });
    }

    // A page beside code narrows nothing and widens nothing: the code alone decides the suites.
    #[test]
    fn a_test_read_page_beside_a_datahub_change_selects_what_the_change_selects() {
        with_repo_cwd(|| {
            let root = crate::repo::root().expect("repository root");
            let suites = load_manifest(&root).expect("suite manifest");
            let metadata = graph().expect("cargo metadata should succeed in-tree");
            let base = "0".repeat(40);
            let ids_of = |paths: &[&str]| {
                let paths: Vec<String> = paths.iter().map(|path| String::from(*path)).collect();
                affected_suites(&suites, &paths, &base, &metadata)
                    .expect("a datahub-only change is a computable plan")
                    .iter()
                    .map(|suite| suite.id.clone())
                    .collect::<BTreeSet<_>>()
            };
            let code = "crates/sutura-catalog-datahub/src/lib.rs";
            assert_eq!(ids_of(&[code, "docs/serving.md"]), ids_of(&[code]));
        });
    }

    // A page at a path boundary on a line, whatever precedes it (`../docs/x.md`, `${self}/docs/x.md`,
    // `"$root/docs/x.md"`), by its path or by its bare name (`${docs}/x.md`). A longer name, such as
    // `docs/x.mdx` or `observing.md`, is not it.
    fn names_page(line: &str, page: &str) -> bool {
        let name_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        let bare = page.rsplit('/').next().unwrap_or(page);
        [page, bare].into_iter().any(|needle| {
            line.match_indices(needle).any(|(at, _)| {
                let before = line.get(..at).and_then(|head| head.chars().next_back());
                let after = line
                    .get(at.saturating_add(needle.len())..)
                    .and_then(|tail| tail.chars().next());
                !before.is_some_and(name_char) && !after.is_some_and(name_char)
            })
        })
    }

    #[test]
    fn a_page_is_named_wherever_a_path_to_it_is_spelled() {
        let page = "docs/serving.md";
        for line in [
            "page = ../docs/serving.md;",
            "cat ${self}/docs/serving.md",
            "cat \"$root/docs/serving.md\"",
            "see docs/serving.md.",
            "cat ${docs}/serving.md",
            "pages=(docs/serving.md docs/other.md)",
        ] {
            assert!(names_page(line, page), "{line}");
        }
        for line in [
            "cat docs/serving.mdx",
            "cat observing.md",
            "cat docs/serving-behind-a-gateway.md",
            "docs/serving",
        ] {
            assert!(!names_page(line, page), "{line}");
        }
    }

    // The pages in `named` that no suite claims: a suite that reads a page names it in `paths`, and that
    // is the fix for a page found here. The manifest is never scanned: its `paths` are the claims. A
    // page is accepted when ANY suite claims it, not only the suite whose entry point names it: the
    // manifest has no command field to tie an entry point to its suite.
    fn unclaimed(named: &[(String, String)], suites: &[Suite]) -> Vec<String> {
        named
            .iter()
            .filter(|(page, _)| {
                !suites
                    .iter()
                    .any(|suite| suite.paths.iter().any(|pattern| repo::matches(pattern, page)))
            })
            .map(|(page, at)| format!("{page} in {at}"))
            .collect()
    }

    #[test]
    fn a_page_a_suite_names_in_its_paths_is_accepted_and_any_other_is_not() {
        let named = [(
            String::from("docs/serving.md"),
            String::from("nix/x.nix: cat docs/serving.md"),
        )];
        let suite = |paths: &str| -> Vec<Suite> {
            serde_json::from_str(&format!(
                r#"[{{"id":"x","venue":"standard","timeout":5,"categories":[],"paths":[{paths}],"crates":[]}}]"#
            ))
            .expect("a suite fixture")
        };
        assert_eq!(unclaimed(&named, &suite("")).len(), 1, "no suite claims it");
        assert_eq!(
            unclaimed(&named, &suite(r#""docs/other.md""#)).len(),
            1,
            "another page is not it"
        );
        for paths in [r#""docs/serving.md""#, r#""docs/**""#] {
            let refused = unclaimed(&named, &suite(paths));
            assert_eq!(refused.len(), 0, "{paths}: {refused:?}");
        }
    }

    // What holds the narrowing: a page a QA entry point names is that suite's input and belongs in its
    // `paths`, so a file that runs a suite and names a page only Rust tests read is a suite the diff above
    // would skip. Scanned: every file under `nix/` and `.github/`, plus `flake.nix` and `justfile`,
    // comment-only lines excepted. NOT scanned: the manifest, and `crates/`.
    //
    // LIMITS, said plainly. It reads text, and never reads `crates/`: a LITERAL path in a Rust test
    // escapes it as much as a computed one (`crates/sutura-cli/tests/served.rs` opens `docs/serving.md`
    // and `documented.rs` names several pages, inside binaries a suite runs under a name filter). It also
    // cannot see a path assembled at run time (`"$dir/$name"`) or a spelling split across tokens. A suite
    // that runs a test binary UNFILTERED, or whose name filter reaches such a test, escapes it. That is
    // held only by each suite's own named cells (`nix/ci-suite.sh`, the `*-cells.sh` scripts), read by
    // hand when this was written, not by this test.
    #[test]
    fn every_qa_entry_point_leaves_a_test_read_page_alone() {
        // A message that names a page and reads nothing.
        const ALLOWED: [(&str, &str); 1] = [(
            ".github/workflows/cross-link.yml",
            "which is NOT docs/getting-started.md's --release link",
        )];
        let root = crate::repo::root().expect("repository root");
        let suites = load_manifest(&root).expect("suite manifest");
        let pages = super::super::test_read_pages();
        assert!(pages.len() >= 4, "the rust row lists no test-read pages: {pages:?}");
        let mut seen = 0_usize;
        let mut named = Vec::new();
        let mut scan = |rel: &str, text: &str| {
            seen += 1;
            for line in text.lines().filter(|line| !line.trim_start().starts_with('#')) {
                for page in &pages {
                    if names_page(line, page) && !ALLOWED.iter().any(|(file, said)| *file == rel && line.contains(said)) {
                        named.push((String::from(*page), format!("{rel}: {}", line.trim())));
                    }
                }
            }
        };
        let extensions = ["nix", "sh", "py", "just", "json", "yaml", "yml", "toml", "sql"];
        for dir in ["nix", ".github"] {
            let inspected = crate::repo::collect_files(&root, &root.join(dir), &extensions).inspect(
                &[],
                |_| true,
                |rel, bytes| {
                    scan(rel, &String::from_utf8_lossy(bytes));
                },
            );
            if let Err(refusal) = inspected {
                panic!("{}", refusal.describe());
            }
        }
        for file in ["flake.nix", "justfile"] {
            let text = std::fs::read_to_string(root.join(file)).unwrap_or_else(|cause| panic!("read {file}: {cause}"));
            scan(file, &text);
        }
        assert!(seen > 100, "the scan reached {seen} file(s) - it is broken");
        let unclaimed = unclaimed(&named, &suites);
        assert!(
            unclaimed.is_empty(),
            "a QA entry point names a page selection ignores - add it to that suite's `paths`: {unclaimed:#?}"
        );
    }

    // An empty diff is not "only pages": no changed path is evidence of nothing, and it runs everything.
    #[test]
    fn an_empty_diff_selects_every_suite() {
        with_repo_cwd(|| {
            let root = crate::repo::root().expect("repository root");
            let suites = load_manifest(&root).expect("suite manifest");
            let metadata = graph().expect("cargo metadata should succeed in-tree");
            assert!(affected_suites(&suites, &[], &"0".repeat(40), &metadata).is_none());
        });
    }

    // `ci.yml`'s `causality:` job gates on `needs.classify.outputs.rust == 'true'`, and
    // `devco/causality-no-base-exemptions` is the exact file `Exemptions::read` (that job)
    // validates. An exemptions-only or claim-mutation-only diff must still mark `rust` needed, or
    // a malformed or stale exemption line merges with nothing having checked it. This was the
    // bug in the `DOCS_ONLY` carve-out this test's sibling area replaces: `DOCS_ONLY` sets no
    // area at all, so `rust` stayed `false`.
    #[test]
    fn an_exemptions_only_diff_still_selects_causality() {
        for path in [
            "devco/causality-no-base-exemptions",
            "devco/ignored-tests",
            "devco/claim-mutations/some_test.patch",
        ] {
            let areas = classify(&[String::from(path)]);
            assert!(areas.needs("rust"), "{path} did not keep the causality job selected");
            assert!(!areas.run_all, "{path} should narrow the QA matrix, not force run_all");
        }
    }
}
