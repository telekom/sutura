#![forbid(unsafe_code)]
//! A [`SemanticCatalog`] over a directory of markdown documents with YAML frontmatter.
//!
//! One document per model, relationship and metric: the frontmatter is the definition and the prose
//! is the description that travels with an answer. It is the catalog for the case where there is no
//! upstream semantic layer to take a rendered statement from, which is the case a person is in the
//! first time they try this. `docs/adr/0001-first-party-semantic-models.md` is the decision.
//!
//! Three properties of the load are worth stating, because each is a mechanism rather than an
//! intention:
//!
//! **[`LocalCatalog::load`] takes no request context**, because the trait does not have one to give
//! it. A catalog that could see the caller could return a different definition per caller, and the
//! digest that travels with an answer would then describe something other than what produced it.
//!
//! **The walk is sorted**, so the same directory produces the same bundle. `read_dir` returns
//! entries in whatever order the filesystem chose, and a digest that moves between two runs over
//! unchanged files is a digest nobody can act on.
//!
//! **An empty directory is an error.** A mistyped root that happens to exist would otherwise load a
//! catalog with no metrics and refuse every question, and the refusal would name the metric rather
//! than the path.

pub mod document;
pub mod frontmatter;
mod search;

pub use search::search_loaded;

use std::path::{Path, PathBuf};

use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use sutura_domain::catalog::{
    Definitions, DefinitionsByteBound, Description, InconsistentDefinitions, InvalidDescription, Metric, Model, Relationship,
    TIME_BUCKET_LABEL, UnlinkedContribution,
};
use sutura_domain::definitions::NotDigestible;
use sutura_domain::knowledge::{
    Absence, Caveat, Example, GlossaryEntry, InconsistentKnowledge, InvalidNoteBody, Knowledge, KnowledgeCapabilities,
    KnowledgeInput, NoteBody,
};
use sutura_domain::model::{DimensionName, MetricName, SourceName};
use sutura_domain::pinned::{
    CatalogKind, Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions, SemanticCatalog,
};

use crate::document::cube::{CubeDoc, InvalidCubeDocument};
use crate::document::knowledge::{CaveatDoc, ExampleDoc, GlossaryDoc, NotDefinedDoc};
use crate::document::{
    DeclarationDoc, DocumentKind, InvalidMetricDocument, InvalidModelDocument, InvalidRelationshipDocument, KindProbe, MetricDoc,
    ModelDoc, RelationshipDoc,
};
use crate::frontmatter::{MalformedDocument, Split};

/// The extension a catalog document has to have.
const DOCUMENT_EXTENSION: &str = "md";

/// The two halves of a bundle's content, read and checked but not yet pinned.
///
/// An alias because the pair appears in two signatures and `clippy.toml` sets
/// `type-complexity-threshold` to 100 against the default 250 - so
/// `Result<(Definitions, Knowledge), LocalCatalogError>` is a lint asking to be named. It is also the
/// better name: this is what a catalog IS, and pinning is what happens to it next.
type Content = (Definitions, Knowledge);

/// [`Content`] and the declaration the tree states, the same lint's alias for the same reason.
type Declared = (Content, MetadataCapabilities);

/// Why a directory could not be read as a catalog.
///
/// Every variant carries the path, because a catalog is many files and "invalid type: integer" with
/// no file name is a message that sends the reader to read all of them.
///
/// **The variant is the contract, so a variant that names the wrong failure is a false contract even
/// with a truthful `#[source]` beneath it.** This enum had one that did: every failure of the
/// kind-probe deserialization became `UnknownKind`, whose message was "declares no `kind`". A
/// document saying `kind: dashboard`, one saying `kind: 3`, and one whose YAML did not parse at all
/// were three different problems reported as the same missing key - and a caller matching on the
/// variant, which is the only thing a caller can match on, was told something untrue in two cases out
/// of three. Keeping the parse error reachable through the chain did not fix that; it only meant the
/// truth was available to whoever thought to look past the variant.
///
/// It is two variants now, and the line between them is a mechanism rather than a guess at an error
/// message: [`Self::MalformedFrontmatter`] is raised when the block does not parse as YAML at all,
/// and [`Self::IdentifyKind`] when it parses and still does not identify the document. They are two
/// rather than four - missing, unrecognised, wrong type - because nothing in this workspace matches
/// on any of them, so a split finer than the remedy is a branch nobody takes: "your frontmatter is
/// not YAML" and "your frontmatter does not say what this is" send a reader to different places, and
/// "the `kind` key is missing" versus "its value is not one of three" send them to the same one. A
/// finer split is a cheap change if a caller ever needs the branch.
#[derive(Debug, thiserror::Error)]
pub enum LocalCatalogError {
    #[error("the catalog root {path} is not a directory")]
    NotADirectory { path: PathBuf },
    #[error("could not read {path}")]
    Io {
        path: PathBuf,
        #[source]
        cause: std::io::Error,
    },
    /// An open, stat or read of a document through its descriptor failed in a way the OS
    /// described but [`Self::Io`]'s wording does not: a swapped symlink refuses with `ELOOP`
    /// at open, and the OS reports the refusal rather than the read's generic "could not read".
    #[error("could not open {path}: {cause}")]
    Open {
        path: PathBuf,
        #[source]
        cause: rustix::io::Errno,
    },
    /// The document opened is not a regular file - a device node, for one, is refused by the
    /// regular-file check on the handle that was opened, not by the walk, which only saw the
    /// entry that was there before the swap.
    #[error("the document {path} is not a regular file - refused rather than read as one")]
    NotARegularFile { path: PathBuf },
    #[error("{path} is not a catalog document")]
    Malformed {
        path: PathBuf,
        #[source]
        cause: MalformedDocument,
    },
    #[error("could not read the frontmatter of {path} as a {kind}")]
    Frontmatter {
        path: PathBuf,
        kind: &'static str,
        #[source]
        cause: serde_norway::Error,
    },
    #[error("the frontmatter of {path} is not YAML")]
    MalformedFrontmatter {
        path: PathBuf,
        #[source]
        cause: serde_norway::Error,
    },
    #[error("the frontmatter of {path} does not say what kind of document it is")]
    IdentifyKind {
        path: PathBuf,
        #[source]
        cause: serde_norway::Error,
    },
    #[error("{path} is not a usable metric")]
    Metric {
        path: PathBuf,
        #[source]
        cause: InvalidMetricDocument,
    },
    /// A cube document did not expand: no measure, a measure declared twice, a `<cube>_<measure>`
    /// join over the identifier length cap, or a measure's metric refused the way a metric
    /// document's would be.
    #[error("{path} is not a usable cube")]
    Cube {
        path: PathBuf,
        #[source]
        cause: InvalidCubeDocument,
    },
    /// A model's own column or its `primary_key:` is not usable.
    #[error("{path} is not a usable model")]
    Model {
        path: PathBuf,
        #[source]
        cause: InvalidModelDocument,
    },
    #[error("{path} is not a usable relationship")]
    Relationship {
        path: PathBuf,
        #[source]
        cause: InvalidRelationshipDocument,
    },
    /// The prose of a definition document is not a usable description.
    ///
    /// **The variant that did not exist, and its absence was the hole.** A model's and a metric's
    /// prose used to reach [`sutura_domain::catalog`] as `String::from(split.body())` - no character
    /// check, no length check, nothing - while the prose of a note beside it went through
    /// [`NoteBody`]. So the one channel that carried reviewed prose into an agent's context without a
    /// parse was the definitional one, which is the prose an agent is most likely to act on. It is a
    /// separate variant from [`Self::NoteBody`] for the same reason that one is separate from
    /// [`Self::Frontmatter`]: the remedy is a different part of a different file.
    #[error("the prose of {path} is not a usable description")]
    Description {
        path: PathBuf,
        #[source]
        cause: InvalidDescription,
    },
    /// The prose of a knowledge document is not a usable note body: nothing at all, or more of it
    /// than a note may carry.
    ///
    /// Its own variant rather than folded into [`Self::Frontmatter`], because it is a failure of the
    /// BODY and the path is not enough to find it: a reader told "could not read the frontmatter"
    /// would go and look at the frontmatter, which is fine.
    #[error("the prose of {path} is not a usable note body")]
    NoteBody {
        path: PathBuf,
        #[source]
        cause: InvalidNoteBody,
    },
    /// A dimension named like the time bucket's label, with no `answer_label:` of its own. The
    /// domain finds it once every metric is assembled, so no path is known.
    #[error(
        "dimension {dimension} of metric {metric} is named {TIME_BUCKET_LABEL}, which is the label the time bucket is projected under; declare an `answer_label:` on the dimension to keep the name"
    )]
    DimensionShadowsTimeBucket { metric: MetricName, dimension: DimensionName },
    #[error("the catalog does not hold together")]
    Inconsistent {
        #[source]
        cause: InconsistentDefinitions,
    },
    /// The notes do not hold together with the definitions they are about.
    ///
    /// Separate from [`Self::Inconsistent`] because they are two checks over two halves of the
    /// bundle, and the remedies are different documents: one sends a reader to a metric, the other to
    /// a glossary entry that names a value the metric does not permit.
    ///
    /// The cause carries no path, and that is a real limit rather than an oversight. A note's
    /// inconsistency is a fact about the note AND the definitions together, so it is found after both
    /// have been read - and by then this adapter no longer knows which file each note came from. What
    /// the message does carry is the note's own name or term, which is unique across the catalog and
    /// is what a `grep` finds.
    #[error("the catalog's knowledge does not hold together")]
    UncheckableKnowledge {
        #[source]
        cause: InconsistentKnowledge,
    },
    #[error("the catalog at {path} holds no documents")]
    Empty { path: PathBuf },
    /// The walk found more documents than `sutura_bounded_read::MAX_CATALOG_DOCUMENTS` permits.
    ///
    /// A startup bound: `path` is the catalog root, `found` is how many document-shaped entries the
    /// walk had counted when it stopped - which may be less than the directory's true total, because
    /// the walk refuses as soon as it crosses `limit` rather than finishing the tree first.
    #[error("the catalog at {path} holds more than {limit} documents ({found} found before the walk stopped)")]
    TooManyDocuments { path: PathBuf, found: usize, limit: usize },
    /// The walk visited more directory entries than `sutura_bounded_read::MAX_CATALOG_ENTRIES`
    /// permits.
    ///
    /// Bounds the tree, not the documents: a wide directory of skipped non-document files, or a
    /// bind-mount cycle that would not terminate, is refused here rather than walked without end.
    #[error("the catalog at {path} holds more than {limit} entries ({found} visited before the walk stopped)")]
    TooManyEntries { path: PathBuf, found: usize, limit: usize },
    /// The documents read so far sum to more bytes than `sutura_bounded_read::MAX_CATALOG_BYTES`
    /// permits.
    ///
    /// `path` is the catalog root, matching `TooManyDocuments` and `Empty` above - the rendered
    /// text names "the catalog", so the path in it has to be the catalog's, not one file's.
    /// `document` is the one whose size pushed the running total over `limit` - checked on the
    /// handle that is then read, and INCLUDING it, before it is read into memory, not after. A
    /// document that outgrew that check while being read refuses here too. `found` is the
    /// running total the refusal saw.
    #[error("the catalog at {path} holds more than {limit} bytes of documents (the read stopped at {document}, {found} found)")]
    TooLarge {
        path: PathBuf,
        document: PathBuf,
        found: u64,
        limit: u64,
    },
    /// The domain could not hash the definitions.
    ///
    /// One variant rather than the two this used to have. Those two - the canonical form failing to
    /// serialize, and the resulting hex failing to parse as a digest - are now both inside the
    /// domain's own hashing, and neither is a fact about reading a directory. The chain still says
    /// which one happened.
    #[error("the definitions could not be hashed")]
    Digest {
        #[source]
        cause: NotDigestible,
    },
    /// A second `kind: declaration` document. A tree states one declaration; two would need a rule
    /// for which one wins, and a silent winner is the failure a declaration exists to prevent.
    #[error("{path} is a second `kind: declaration` document, and a catalog states one declaration")]
    SecondDeclaration { path: PathBuf },
    /// A `kind: declaration` document whose `definitions:` does not list `structure` as always
    /// carried. A tree with no models is an empty bundle, and one with notes alone would render
    /// them deployment-wide, which `docs/adr/0036-a-knowledge-only-source-speaks-through-a-metric.md`
    /// rules out: knowledge speaks through a metric.
    #[error(
        "{path} is a `kind: declaration` document that does not list `structure` under `definitions:`, and a catalog always carries models"
    )]
    DeclarationWithoutStructure { path: PathBuf },
}

// The canonical form and its hash used to live here, and a review showed why they could not: while
// `PinnedDefinitions::pin` took the hashing FUNCTION, safe public code could hand it one that
// ignored its argument and pair any digest with any set of definitions. The hash is now the domain's
// own, so this adapter reads documents and nothing else - and there is one canonical form rather
// than one per adapter, which is what a second catalog adapter would otherwise have had to
// reimplement or import from here.

/// A catalog read from a directory of documents.
///
/// Carries a declared NAME, the way a `sources:` entry or a `catalogs:` entry carries an alias: it
/// is the key the contribution manifest records this contributor under. `sutura serve` and, since
/// issue #970, `sutura mcp` hand it the configured `catalogs:.<key>`; `sutura query` still names
/// its single directory a constant. The adapter can no more guess it than a data adapter can guess
/// its source alias.
#[derive(Debug, Clone)]
pub struct LocalCatalog {
    name: SourceName,
    root: PathBuf,
    version: DefinitionVersion,
    definitions_bound: DefinitionsByteBound,
}

impl LocalCatalog {
    /// Points a catalog at a directory.
    ///
    /// The version is supplied rather than derived, because what identifies a snapshot of a
    /// directory is not something the directory knows: it is a commit id, a build number or a tag,
    /// and only the caller has it. Deriving it from the digest would make the two say the same thing
    /// twice and leave no way to tell two builds of identical content apart.
    pub const fn new(name: SourceName, root: PathBuf, version: DefinitionVersion) -> Self {
        Self {
            name,
            root,
            version,
            definitions_bound: DefinitionsByteBound::DEFAULT,
        }
    }

    /// Declares `catalogs[].max_definitions_bytes` - `github.com/telekom/sutura#2071` - rather than
    /// [`DefinitionsByteBound::DEFAULT`].
    #[must_use]
    pub const fn with_definitions_bound(mut self, definitions_bound: DefinitionsByteBound) -> Self {
        self.definitions_bound = definitions_bound;
        self
    }

    /// The declared name this contributor is recorded under in a bundle's contribution manifest.
    #[inline]
    pub const fn name(&self) -> &SourceName {
        &self.name
    }

    #[inline]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Every document under the root, in sorted order.
    ///
    /// Depth-first with the entries of each directory sorted, so the traversal is a function of the
    /// tree rather than of the filesystem. Files that are not documents are skipped rather than
    /// refused, so a `README.md`-adjacent `.gitkeep` or a stray image does not break a load; a
    /// document with the right extension and the wrong content still fails loudly.
    ///
    /// **A symlink is one of the things that is not a document, and that is what bounds the walk.**
    /// Catalog content is untrusted, and a link pointing at an ancestor is a cycle: the walk descends
    /// into it, finds the link again one level down, descends again, and stops only where the kernel
    /// refuses to resolve any more links in one path - 40 of them on Linux, measured rather than
    /// assumed. So the failure is not a hang; it is the same document collected once per level, which
    /// is 41 copies of one metric handed to `Definitions::assemble` and a digest that depends on the
    /// link structure rather than on the definitions. Nothing about that reads as "this catalog has a
    /// loop in it". A loop built out of real directories - a bind mount of an ancestor - has no such
    /// kernel limit and would not terminate; only a visited set catches that one, and nothing in this
    /// repository mounts anything into a catalog.
    ///
    /// The decision is made from the directory entry's own type rather than from the path, because
    /// `Path::is_dir` follows the link and answers about the target.
    fn documents(&self) -> Result<Vec<PathBuf>, LocalCatalogError> {
        sutura_bounded_read::walk(&self.root, &[DOCUMENT_EXTENSION], sutura_bounded_read::MAX_CATALOG_DOCUMENTS)
            .map_err(map_walk_error)
    }
    /// Reads every document and turns it into domain types.
    ///
    /// **Both halves in one walk, because a document says what it is.** A glossary note and a metric
    /// arrive through the same read, the same frontmatter split and the same `kind:` tag; only the
    /// dispatch differs. A second walk over a `knowledge/` subdirectory would make the directory
    /// layout part of the format, and the layout is the one thing about this adapter that another
    /// adapter - a metadata service with no directories at all - cannot reuse.
    fn collect(&self, require_structure: bool) -> Result<Collected, LocalCatalogError> {
        let mut collected = Collected {
            require_structure,
            ..Collected::default()
        };
        let mut total_bytes: u64 = 0;

        for path in self.documents()? {
            // ONE open per document, and everything about the file decided from the handle that is
            // actually read - the read, the regular-file check, the byte budget and the post-read
            // recheck all live in `sutura_bounded_read::read_document`, on the ONE handle that was
            // opened. The refusal half, the `O_NOFOLLOW` / `O_NONBLOCK` / `O_CLOEXEC` flags, is that
            // crate's open. See its `read.rs` for why a swapped symlink is refused at open, a swapped
            // FIFO by the handle's `fstat`, and why the budget is enforced on the read itself.
            //
            // "Opened once" is held by `cargo xtask check-catalog-opened-once`, a static gate that
            // refuses any path-based `std::fs` read in this crate's non-test source: a hand
            // mutation that appends a second, unguarded `std::fs::read_to_string(&path)` right
            // after this call is killed by that gate rather than by a swap-timing test. The limit:
            // a second `rustix::fs::open` of the path or a read through an alias
            // (`use std::fs as disk;`) escapes the text scan.
            let text = sutura_bounded_read::read_document(&self.root, &path, total_bytes).map_err(map_read_error)?;
            total_bytes = total_bytes.saturating_add(text.len() as u64);
            let split = frontmatter::split(&text).map_err(|cause| LocalCatalogError::Malformed {
                path: path.clone(),
                cause,
            })?;
            // Two passes, and the first one exists to tell two failures apart. Deserializing
            // `KindProbe` straight from the text collapses "this is not YAML" and "this YAML does not
            // identify itself" into one error, and the variant then has to claim one of them for
            // both. Parsing to a `Value` first answers the YAML question on its own terms, so each
            // failure gets the variant that is true of it.
            //
            // **The probe's own error cannot be trusted to make that distinction, and this was
            // measured rather than assumed.** `kind: [metric` followed by another key is an
            // unterminated flow sequence - not YAML at all - and the probe reports "invalid type:
            // sequence" for it, a message about a data shape in a document that has no shape. It can
            // do that because it stops caring once it has read one key, so it never reaches the point
            // where the document falls apart. Parsing to a `Value` has to read the whole block, which
            // is exactly why its verdict is the one worth having.
            //
            // The parsed value is not kept: `KindProbe` reads one key, and `from_value` takes a
            // `Value` by move, so threading it through would cost a clone of the whole block to save
            // a parse of it. What this pass produces is the verdict, not the data.
            if let Err(cause) = serde_norway::from_str::<serde_norway::Value>(split.frontmatter()) {
                return Err(LocalCatalogError::MalformedFrontmatter {
                    path: path.clone(),
                    cause,
                });
            }
            let probe: KindProbe =
                serde_norway::from_str(split.frontmatter()).map_err(|cause| LocalCatalogError::IdentifyKind {
                    path: path.clone(),
                    cause,
                })?;
            collected.absorb(&path, &split, probe.kind())?;
        }

        Ok(collected)
    }

    fn read_declared(&self) -> Result<Declared, LocalCatalogError> {
        self.collect(true)?.assemble(self.definitions_bound)
    }

    /// Reads this contributor without resolving references supplied by a native dictionary.
    /// A standalone load still requires its own structure; this value cannot be served directly.
    pub fn read_unlinked(&self) -> Result<UnlinkedContribution, LocalCatalogError> {
        let collected = self.collect(false)?;
        let declared = collected.declared.unwrap_or_else(<Self as SemanticCatalog>::capabilities);
        Ok(UnlinkedContribution::new(
            self.name.clone(),
            self.version.clone(),
            declared.clone(),
            collected.models,
            collected.relationships,
            collected.metrics,
            KnowledgeInput::new(
                declared.knowledge().clone(),
                collected.glossary,
                collected.caveats,
                collected.absences,
                collected.examples,
            ),
        ))
    }

    /// [`Self::read_declared`] without the declaration, for the cells that are about content.
    #[cfg(test)]
    fn read_all(&self) -> Result<Content, LocalCatalogError> {
        self.read_declared().map(|(content, _)| content)
    }

    fn parse<T>(path: &Path, frontmatter: &str, kind: DocumentKind) -> Result<T, LocalCatalogError>
    where
        T: serde::de::DeserializeOwned,
    {
        serde_norway::from_str(frontmatter).map_err(|cause| LocalCatalogError::Frontmatter {
            path: PathBuf::from(path),
            kind: kind.as_str(),
            cause,
        })
    }
}

/// Maps a [`sutura_bounded_read::WalkError`] into this adapter's own refusal variants, carrying the
/// same message each variant rendered before this crate existed.
fn map_walk_error(cause: sutura_bounded_read::WalkError) -> LocalCatalogError {
    match cause {
        sutura_bounded_read::WalkError::NotADirectory { path } => LocalCatalogError::NotADirectory { path },
        sutura_bounded_read::WalkError::Io { path, cause } => LocalCatalogError::Io { path, cause },
        sutura_bounded_read::WalkError::TooManyDocuments { path, found, limit } => {
            LocalCatalogError::TooManyDocuments { path, found, limit }
        }
        sutura_bounded_read::WalkError::Empty { path } => LocalCatalogError::Empty { path },
        sutura_bounded_read::WalkError::TooManyEntries { path, found, limit } => {
            LocalCatalogError::TooManyEntries { path, found, limit }
        }
    }
}

/// Maps a [`sutura_bounded_read::ReadError`] into this adapter's own refusal variants. `TooLarge`
/// names the document that crossed the bound with `document` and the catalog root with `root`, the
/// same roles the message text gives them.
fn map_read_error(cause: sutura_bounded_read::ReadError) -> LocalCatalogError {
    match cause {
        sutura_bounded_read::ReadError::Open { path, cause } => LocalCatalogError::Open { path, cause },
        sutura_bounded_read::ReadError::NotARegularFile { path } => LocalCatalogError::NotARegularFile { path },
        sutura_bounded_read::ReadError::TooLarge {
            root,
            document,
            found,
            limit,
        } => LocalCatalogError::TooLarge {
            path: root,
            document,
            found,
            limit,
        },
        sutura_bounded_read::ReadError::Io { path, cause } => LocalCatalogError::Io { path, cause },
    }
}

/// Everything read so far, in the two groups it will be checked in.
///
/// A value rather than seven locals in [`LocalCatalog::read_declared`], and the reason is a limit rather
/// than taste: seven `Vec`s threaded through a dispatch function is more arguments than
/// `clippy.toml`'s `too-many-arguments-threshold` permits, and the alternative - one function holding
/// the walk and both dispatches - is over `too_many_lines`. Both limits are pointing at the same
/// thing: reading a document and deciding what it is are two jobs.
///
/// Private, with private fields, so a struct literal cannot build a half-collected catalog outside
/// the one walk that fills it.
#[derive(Default)]
struct Collected {
    require_structure: bool,
    models: Vec<Model>,
    relationships: Vec<Relationship>,
    metrics: Vec<Metric>,
    glossary: Vec<GlossaryEntry>,
    caveats: Vec<Caveat>,
    absences: Vec<Absence>,
    examples: Vec<Example>,
    declared: Option<MetadataCapabilities>,
}

impl Collected {
    /// One document, into whichever half it belongs to.
    fn absorb(&mut self, path: &Path, split: &Split<'_>, kind: DocumentKind) -> Result<(), LocalCatalogError> {
        match kind {
            DocumentKind::Model | DocumentKind::Relationship | DocumentKind::Metric | DocumentKind::Cube => {
                self.absorb_definition(path, split, kind)
            }
            DocumentKind::Glossary | DocumentKind::Caveat | DocumentKind::NotDefined | DocumentKind::Example => {
                self.absorb_note(path, split, kind)
            }
            DocumentKind::Declaration => {
                if self.declared.is_some() {
                    return Err(LocalCatalogError::SecondDeclaration {
                        path: PathBuf::from(path),
                    });
                }
                let doc: DeclarationDoc = LocalCatalog::parse(path, split.frontmatter(), kind)?;
                let declared = doc.into_domain();
                let definitions = declared.definitions();
                if self.require_structure
                    && (!definitions.declares(DefinitionKind::Structure) || definitions.is_conditional(DefinitionKind::Structure))
                {
                    return Err(LocalCatalogError::DeclarationWithoutStructure {
                        path: PathBuf::from(path),
                    });
                }
                self.declared = Some(declared);
                Ok(())
            }
        }
    }

    /// A document that decides what executes.
    ///
    /// The body becomes a [`Description`] before anything else, which is what
    /// [`Self::absorb_note`] already did with a [`NoteBody`] - and the symmetry is the fix. Both
    /// halves of a catalog carry authored prose into the same rendered prompt, and only one of them
    /// used to be parsed.
    ///
    /// It is parsed for a relationship document too, whose prose this adapter then discards -
    /// [`Relationship`] has no description field. Deliberately: the rule a reviewed definition
    /// document is held to should not depend on which of its fields the current domain types happen
    /// to read, and the day a relationship grows a description the check is already where it belongs.
    fn absorb_definition(&mut self, path: &Path, split: &Split<'_>, kind: DocumentKind) -> Result<(), LocalCatalogError> {
        let description = Description::parse(split.body()).map_err(|cause| LocalCatalogError::Description {
            path: PathBuf::from(path),
            cause,
        })?;
        match kind {
            DocumentKind::Model => {
                let doc: ModelDoc = LocalCatalog::parse(path, split.frontmatter(), kind)?;
                self.models
                    .push(doc.into_domain(description).map_err(|cause| LocalCatalogError::Model {
                        path: PathBuf::from(path),
                        cause,
                    })?);
            }
            DocumentKind::Relationship => {
                let doc: RelationshipDoc = LocalCatalog::parse(path, split.frontmatter(), kind)?;
                self.relationships
                    .push(doc.into_domain().map_err(|cause| LocalCatalogError::Relationship {
                        path: PathBuf::from(path),
                        cause,
                    })?);
            }
            DocumentKind::Cube => {
                let doc: CubeDoc = LocalCatalog::parse(path, split.frontmatter(), kind)?;
                self.metrics
                    .extend(doc.into_domain(&description).map_err(|cause| LocalCatalogError::Cube {
                        path: PathBuf::from(path),
                        cause,
                    })?);
            }
            // Every other kind is a note, and `absorb` is what decides which of the two this is. A
            // wildcard rather than four unreachable arms, because the exhaustiveness that matters is
            // the one in `absorb`: a kind added there with no arm does not compile.
            _ => {
                let doc: MetricDoc = LocalCatalog::parse(path, split.frontmatter(), kind)?;
                self.metrics
                    .push(doc.into_domain(description).map_err(|cause| LocalCatalogError::Metric {
                        path: PathBuf::from(path),
                        cause,
                    })?);
            }
        }
        Ok(())
    }

    /// A document that decides what a reader understands.
    ///
    /// The body becomes a [`NoteBody`] before anything else, because that is where the size caps are
    /// and they are the same caps for all four kinds. A note over the cap is an error naming the
    /// file; nothing here shortens one.
    fn absorb_note(&mut self, path: &Path, split: &Split<'_>, kind: DocumentKind) -> Result<(), LocalCatalogError> {
        let body = NoteBody::parse(split.body()).map_err(|cause| LocalCatalogError::NoteBody {
            path: PathBuf::from(path),
            cause,
        })?;
        match kind {
            DocumentKind::Glossary => {
                let doc: GlossaryDoc = LocalCatalog::parse(path, split.frontmatter(), kind)?;
                self.glossary.push(doc.into_domain(body));
            }
            DocumentKind::Caveat => {
                let doc: CaveatDoc = LocalCatalog::parse(path, split.frontmatter(), kind)?;
                self.caveats.push(doc.into_domain(body));
            }
            DocumentKind::NotDefined => {
                let doc: NotDefinedDoc = LocalCatalog::parse(path, split.frontmatter(), kind)?;
                self.absences.push(doc.into_domain(body));
            }
            // As above: `absorb` has already decided this is a note, so the remaining kind is the
            // example.
            _ => {
                let doc: ExampleDoc = LocalCatalog::parse(path, split.frontmatter(), kind)?;
                self.examples.push(doc.into_domain(body));
            }
        }
        Ok(())
    }

    /// The definitions, the knowledge checked against them, and what the tree declares.
    ///
    /// **A tree with no `kind: declaration` document declares every knowledge capability there is,
    /// and that is a statement about the FORMAT rather than about the directory.** A markdown catalog
    /// in git is a reviewed first-party catalog: it can carry a glossary, a caveat, a reviewed list
    /// of what is deliberately undefined and a worked question, so a tree that holds none of one of
    /// them has an empty list rather than no such concept - and the prompt may still say the absence
    /// list is authoritative, because somebody keeps it. A tree whose author keeps no such list says
    /// so in a [`DeclarationDoc`], and the prompt then reads that kind as absent; `sutura import wren`
    /// writes one with no knowledge at all. `sutura_domain::knowledge` argues why the two must not
    /// look alike.
    ///
    /// [`KnowledgeCapabilities::all`] as the default rather than a list of the four, deliberately: it
    /// says "this provider supports whatever kinds exist", which keeps a fifth kind from needing an
    /// edit here.
    fn assemble(self, definitions_bound: DefinitionsByteBound) -> Result<Declared, LocalCatalogError> {
        let declared = self.declared.unwrap_or_else(<LocalCatalog as SemanticCatalog>::capabilities);
        let definitions = Definitions::assemble_bounded(self.models, self.relationships, self.metrics, definitions_bound)
            .map_err(|cause| match cause {
                InconsistentDefinitions::DimensionShadowsTimeBucket { metric, dimension } => {
                    LocalCatalogError::DimensionShadowsTimeBucket { metric, dimension }
                }
                cause => LocalCatalogError::Inconsistent { cause },
            })?;
        let knowledge = Knowledge::assemble(
            &definitions,
            KnowledgeInput::new(
                declared.knowledge().clone(),
                self.glossary,
                self.caveats,
                self.absences,
                self.examples,
            ),
        )
        .map_err(|cause| LocalCatalogError::UncheckableKnowledge { cause })?;
        Ok(((definitions, knowledge), declared))
    }
}

impl SemanticCatalog for LocalCatalog {
    type Error = LocalCatalogError;

    /// The reference: this format defines the model, so this adapter is held to producing the whole
    /// of it - which is what the golden adapters' agreement-with-the-oracle assertion is for.
    const KIND: CatalogKind = CatalogKind::Golden;

    /// **Everything, and that is a statement about the FORMAT rather than about one directory.**
    /// The markdown format is defined in this repository and grows with the domain, so this adapter
    /// supplies whatever kinds exist - a tenth definition kind or a fifth knowledge capability gets
    /// a document shape and needs no edit on this line. That is what makes this the reference
    /// adapter, and it is the same argument [`KnowledgeCapabilities::all`] carries in
    /// `Collected::assemble`'s doc comment, generalised to the other half of the bundle by
    /// `docs/adr/0016-what-datahub-can-carry.md`.
    ///
    /// **`ColumnTypes` and `ColumnDescriptions` are the one exception, and review is why: they are
    /// declared-and-may-provide here, not unconditional.** Every OTHER kind this format can express
    /// is expressed by SOME document in any catalog with a model, a relationship or a metric at
    /// all - a model document always names its table, a metric document always names its measure.
    /// A column's long form is optional per column, by design (`ColumnEntryDoc`'s own doc): an
    /// author writes it only for a column with something to say, and the format is exactly as
    /// complete without a single typed or described column anywhere as with one. Declaring these
    /// two unconditionally made composing ANY served markdown catalogue with no typed, described
    /// column a boot refusal - `Composition { cause: Unfaithful { .. Unprovided { kind:
    /// Definition(ColumnTypes) } } }` from `sutura_app::assemble`, which every composition root
    /// runs - which is a breaking change to every existing deployment for a kind this issue added.
    /// `and_may_provide` is 0011's declared-and-empty state: a bundle with none of either is still
    /// faithful, and one that HAS either is still checked against the declared half.
    ///
    /// An adapter mapping a fixed external schema gets the opposite treatment for everything -
    /// `MetadataCapabilities::of` with two explicit lists, so a new kind leaves its declaration
    /// alone rather than silently widening it.
    ///
    /// **The limit, next to the claim: this is the FORMAT's declaration, and a tree may state less.**
    /// A tree with no `kind: declaration` document records exactly this in its manifest, so a tree
    /// that lacks a kind this declares refuses to compose. A tree with one ([`DeclarationDoc`])
    /// records what it states instead, and is held to that: `sutura import wren` writes one, because
    /// its tree holds no cardinality and no knowledge (`github.com/telekom/sutura#1278`). What a
    /// tree states is not checked against this declaration, which is vacuous while this one
    /// declares every kind. `sutura-app`'s golden suite checks this declaration over the example
    /// catalog, which carries every kind including the two conditional ones - so a claim wider than
    /// what this adapter can actually read still fails there, and the two examples this issue's own
    /// corpus edits carry a typed, described column specifically so that check keeps proving
    /// something.
    fn capabilities() -> MetadataCapabilities {
        MetadataCapabilities::of(
            DefinitionCapabilities::all().and_may_provide([DefinitionKind::ColumnTypes, DefinitionKind::ColumnDescriptions]),
            KnowledgeCapabilities::all(),
        )
    }

    fn load(&self) -> Result<PinnedDefinitions, Self::Error> {
        let ((definitions, knowledge), declared) = self.read_declared()?;
        // `pin` hashes the content it is about to store, using the domain's own canonical form. This
        // adapter no longer supplies the hasher, and that is the point: while it did, safe public
        // code could pass a function that ignored its argument and pair any digest with any
        // definitions. There is nothing to pass now, so there is nothing to get wrong. The knowledge
        // goes under the same digest, because a glossary decides which metric a question is about,
        // and so does the contribution manifest, because a bundle's digest has to cover which source
        // composed it. A single-source deployment carries a one-entry manifest - `docs/adr/0011`'s
        // shape - and this adapter stamps its own declared name and the tree's declaration, which is
        // the one piece of composition knowledge a single source has.
        PinnedDefinitions::pin(
            self.version.clone(),
            definitions,
            knowledge,
            ContributionManifest::single(self.name.clone(), Contribution::of(declared)),
        )
        .map_err(|cause| LocalCatalogError::Digest { cause })
    }

    fn definitions_bound(&self) -> DefinitionsByteBound {
        self.definitions_bound
    }
}

#[cfg(test)]
mod tests;
