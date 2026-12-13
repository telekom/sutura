#![forbid(unsafe_code)]
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a malformed fixture or invocation aborts the standalone measurement"
)]
//! One process per sample, so an external heap profiler observes provider threads too.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};
use sutura_app::catalog_search::{SearchProvider, SearchRegistry};
use sutura_app::catalog_search_cursor::CursorCodec;
use sutura_app::catalog_search_identity::SearchOwnership;
use sutura_app::catalog_search_merge::MergeOrder;
use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use sutura_domain::catalog::{
    CatalogSearch, CatalogSearchFacetCounts, CatalogSearchFilter, CatalogSearchHit, CatalogSearchPage, CatalogSearchRequest,
    Column, Definitions, Description, Model,
};
use sutura_domain::knowledge::{Knowledge, KnowledgeCapabilities};
use sutura_domain::model::{ModelName, QualifiedTable, SourceName};
use sutura_domain::pinned::view::ScopedView;
use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};
use sutura_domain::warehouse::deadline::{Budget, Deadline};

const PROVIDERS: usize = 16;
const SELECTED: usize = 8;
const PAGE: usize = 100;
const SUMMARY_BYTES: usize = 240;
static INVENTORY: AtomicUsize = AtomicUsize::new(0);
static REFUSALS: AtomicUsize = AtomicUsize::new(0);
static SEARCHES: AtomicUsize = AtomicUsize::new(0);
static COUNTS: AtomicUsize = AtomicUsize::new(0);

struct FakeProvider {
    index: usize,
}

impl CatalogSearch for FakeProvider {
    type Error = std::io::Error;

    fn known_filter_values(&self, request: &CatalogSearchRequest, field: &'static str) -> Option<Vec<String>> {
        assert_eq!(field, "platform");
        assert_eq!(request.filters().platform(), Some("warehouse"));
        assert_eq!(request.visible_models().len(), PAGE);
        INVENTORY.fetch_add(1, Ordering::Relaxed);
        Some(vec![String::from("warehouse")])
    }

    fn refusal(&self, request: &CatalogSearchRequest) -> Option<sutura_domain::catalog::CatalogSearchRefusal> {
        assert_eq!(request.filters().platform(), Some("warehouse"));
        assert_eq!(request.visible_models().len(), PAGE);
        REFUSALS.fetch_add(1, Ordering::Relaxed);
        None
    }

    fn loaded_platform_count(&self, platform: &str, visible: &[ModelName]) -> Option<u32> {
        assert_eq!(platform, "warehouse");
        assert_eq!(visible.len(), PAGE);
        COUNTS.fetch_add(1, Ordering::Relaxed);
        Some(100)
    }

    fn search(&self, request: &CatalogSearchRequest, _: Deadline) -> Result<CatalogSearchPage, Self::Error> {
        if request.filters().platform() != Some("warehouse") || request.visible_models().len() != PAGE {
            return Err(std::io::Error::other("unexpected search scope"));
        }
        SEARCHES.fetch_add(1, Ordering::Relaxed);
        let hits = (0..usize::from(request.limit()))
            .map(|hit_index| {
                let name = ModelName::parse(format!("model_{:02}_{hit_index:03}", self.index)).map_err(std::io::Error::other)?;
                Ok::<_, std::io::Error>(CatalogSearchHit::new(name, "x".repeat(SUMMARY_BYTES)).with_facets(
                    None,
                    Some(String::from("warehouse")),
                    Some(String::from("sales")),
                    Vec::new(),
                ))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(CatalogSearchPage::new(
            hits,
            CatalogSearchFacetCounts::default(),
            None,
            true,
            0,
        ))
    }
}

type Fixture = (PinnedDefinitions, SearchRegistry, Vec<String>, CatalogSearchRequest);

fn fixture() -> Fixture {
    let source = SourceName::parse("metadata").expect("source");
    let mut ownership = SearchOwnership::default();
    let mut all_models = Vec::new();
    let mut providers = Vec::new();
    let mut selected = Vec::new();
    for catalog_index in 0..PROVIDERS {
        let catalog = format!("catalog_{catalog_index:02}");
        let models: Vec<_> = (0..PAGE)
            .map(|hit_index| {
                let name = format!("model_{catalog_index:02}_{hit_index:03}");
                Model::new(
                    ModelName::parse(&name).expect("model"),
                    source.clone(),
                    QualifiedTable::parse(&name).expect("table"),
                    Vec::<Column>::new(),
                    Description::default(),
                )
            })
            .collect();
        ownership.record(&catalog, &models).expect("ownership");
        providers.push(SearchProvider::new(
            catalog.clone(),
            Arc::new(FakeProvider { index: catalog_index }),
        ));
        if catalog_index < SELECTED {
            selected.push(catalog);
        }
        all_models.extend(models);
    }
    let definitions = Definitions::assemble(all_models, Vec::new(), Vec::new()).expect("definitions");
    let capabilities = MetadataCapabilities::of(
        DefinitionCapabilities::of([DefinitionKind::Structure]),
        KnowledgeCapabilities::none(),
    );
    let pinned = PinnedDefinitions::pin(
        DefinitionVersion::parse("v1").expect("version"),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source, Contribution::of(capabilities)),
    )
    .expect("snapshot");
    let registry = SearchRegistry::new(
        providers,
        ownership,
        pinned.digest().as_str().to_owned(),
        CursorCodec::generate().expect("cursor key"),
    );
    let request = CatalogSearchRequest::new(
        None,
        CatalogSearchFilter::new(None, Some(String::from("warehouse")), None, None),
        100,
        None,
        Vec::new(),
    )
    .expect("request");
    (pinned, registry, selected, request)
}

struct HashWriter {
    hash: Sha256,
    bytes: usize,
}

impl std::io::Write for HashWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.hash.update(buf);
        self.bytes += buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn main() {
    let mode = std::env::args()
        .nth(1)
        .expect("fixture, all, selected, verify-all or verify-selected");
    let (pinned, registry, selected, request) = fixture();
    if mode == "fixture" {
        std::hint::black_box((&pinned, &registry, &selected, &request));
        return;
    }
    let chosen = match mode.as_str() {
        "all" | "verify-all" => None,
        "selected" | "verify-selected" => Some(selected.as_slice()),
        _ => panic!("unknown mode"),
    };
    let deadline = Deadline::opened_at(Instant::now(), Budget::parse(Duration::from_secs(600)).expect("budget"));
    let mut page = registry
        .search(
            &ScopedView::everything(&pinned),
            &request,
            MergeOrder::Grouped,
            false,
            chosen,
            None,
            deadline,
        )
        .expect("search");
    let providers = if chosen.is_some() { SELECTED } else { PROVIDERS };
    assert_eq!(INVENTORY.load(Ordering::Relaxed), providers);
    assert_eq!(REFUSALS.load(Ordering::Relaxed), providers * 2);
    assert_eq!(SEARCHES.load(Ordering::Relaxed), providers);
    assert_eq!(COUNTS.load(Ordering::Relaxed), providers);
    page.omit_prose();
    // Stream the whole answer to a hash: each measured run proves its output without holding a
    // second JSON body in memory. The stream and final print are included in process-wide counts.
    let mut output = HashWriter {
        hash: Sha256::new(),
        bytes: 0,
    };
    serde_json::to_writer(&mut output, &page).expect("page serializes");
    let mut digest = String::new();
    for byte in output.hash.finalize() {
        write!(digest, "{byte:02x}").expect("write to string");
    }
    if mode.starts_with("verify-") {
        let body = serde_json::to_value(&page).expect("page serializes");
        let expected = if chosen.is_some() { SELECTED * PAGE } else { PROVIDERS * PAGE };
        assert_eq!(
            body.get("hits").and_then(serde_json::Value::as_array).expect("hits").len(),
            expected
        );
        assert_eq!(body.get("complete").and_then(serde_json::Value::as_bool), Some(true));
        assert!(
            body.get("hits")
                .and_then(serde_json::Value::as_array)
                .expect("hits")
                .iter()
                .all(|hit| hit
                    .get("hit")
                    .and_then(|hit| hit.get("summary"))
                    .and_then(serde_json::Value::as_str)
                    == Some(""))
        );
        assert!(
            body.get("per_catalog")
                .and_then(serde_json::Value::as_array)
                .expect("catalogs")
                .iter()
                .all(|entry| entry.get("loaded_platform_count").and_then(serde_json::Value::as_u64) == Some(100))
        );
        assert_eq!(
            body.get("failed")
                .and_then(serde_json::Value::as_array)
                .expect("failures")
                .len(),
            0
        );
        println!("hits={expected} bytes={} sha256={digest}", output.bytes);
    } else {
        println!("bytes={} sha256={digest}", output.bytes);
    }
}
