#![forbid(unsafe_code)]
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a malformed fixture or invocation aborts the standalone measurement"
)]
//! One process per sample, so an external heap profiler observes provider threads too.

use std::fmt::Write as _;
use std::sync::Arc;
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

struct FakeProvider {
    index: usize,
}

impl CatalogSearch for FakeProvider {
    type Error = std::io::Error;

    fn search(&self, request: &CatalogSearchRequest, _: Deadline) -> Result<CatalogSearchPage, Self::Error> {
        let hits = (0..usize::from(request.limit()))
            .map(|hit_index| {
                let name = ModelName::parse(format!("model_{:02}_{hit_index:03}", self.index)).map_err(std::io::Error::other)?;
                Ok::<_, std::io::Error>(CatalogSearchHit::new(name, "x".repeat(SUMMARY_BYTES)))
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
    let request = CatalogSearchRequest::new(None, CatalogSearchFilter::default(), 100, None, Vec::new()).expect("request");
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
    let page = registry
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
