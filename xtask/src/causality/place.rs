//! Where a test file's tests land, as the key a run's output can be matched against.
//!
//! A BARE FUNCTION NAME IS NOT A KEY IN THIS TREE, and believing it was is the defect this half
//! last carried. Measured on the pinned nextest over a synthetic workspace: `test(/(?:^|::)sums/)`
//! matched six tests in three packages, including a MODULE called `sums` in a package the diff
//! never touched. So a test is keyed by three things, all of which its FILE settles: the binary or
//! package it compiles into, the module path the file contributes, and the function name.
//! `package(=..) & test(/../)` is the filter that follows, and `super::scoped::AddedTest` is where
//! that key is applied - to the filterset it builds, and to a failure the run reported.
//!
//! WHAT THE KEY STILL DOES NOT SEPARATE, measured rather than guessed, and in both directions
//! because only one of them is a false green. CONSISTENCY: every test `just test` lists satisfies
//! the key derived from its own declaring file, so the derivation never produces a filter that
//! matches nothing - that is the false-RED direction and it is clean. SEPARATION is the other one
//! and is partial: **of 41 duplicated test names, 16 are told apart and 25 are not**
//! (2026-09-05, over `just test`'s own listing of 1922). Every one of the 25 is a `macro_rules!`
//! body expanded into several modules of ONE file - `crates/sutura-app/tests/golden/`, where
//! `mod $name {` is generated once per dialect - so no prefix read from a path or a declaration
//! can separate them; only running nextest and asking could, which is the same filter. That is
//! also why the pattern allows any nesting below the file (`(?:.*::)?`), and why a name shared
//! between a module and its own DESCENDANT in one package is not discriminated: a test added in
//! `src/model.rs` also accepts `model::qualified::tests::<same name>`.
//!
//! What that residual can and cannot do: a collided failure only manufactures a false green if it
//! is red on base AND green on head, which means the diff changed ITS behaviour - so the change is
//! causal and the misattribution is to the wrong test name. The vacuous added test riding along is
//! the defect, and it is now confined to one file's macro-generated modules rather than the whole
//! workspace.
//!
//! THIS MODULE READS PATHS AND DECLARATIONS, never attributes. It is the seam `scoped.rs` was
//! split on when that file reached the unexemptable 1000-line cap, and it is a real one: nothing
//! here asks whether a line is a test, and nothing in `scoped` derives a path.

use std::collections::BTreeSet;

use crate::causality::attributes::{attached, item_below};
use crate::causality::diff::ChangedFile;
use crate::causality::names::{CargoName, Ident};
use crate::causality::regions::{AddedLine, PostImage, item_head, module_name};
use crate::changes::package_name;
use crate::serde_parse::scan::code_lines;

/// One test the diff added, as a key that identifies it in a run's output.
#[derive(Debug, Clone)]
pub(crate) struct AddedTest {
    /// The repository-relative path of the file that declares this test - carried so a claim
    /// cell's own assertion can be required to live in its OWN file, never a sibling's.
    file: String,
    binary: Binary,
    within: Module,
    name: Ident,
    gate: Option<String>,
    /// Named through `super::edited` - an added line inside a test base already has - so a green
    /// base run over it is a pin of base behaviour, never a move.
    edited: bool,
}

impl PartialEq for AddedTest {
    fn eq(&self, other: &Self) -> bool {
        self.file == other.file && self.binary == other.binary && self.within == other.within && self.name == other.name
    }
}

impl Eq for AddedTest {}

impl AddedTest {
    /// The test `name` declares, in the file at `path`, as its tests land at `at`.
    pub(super) fn at(path: &str, at: &Place, name: Ident) -> Self {
        Self {
            file: String::from(path),
            binary: at.binary.clone(),
            within: at.within.clone(),
            name,
            gate: None,
            edited: false,
        }
    }

    pub(super) const fn edited(mut self) -> Self {
        self.edited = true;
        self
    }

    pub(crate) const fn is_edited(&self) -> bool {
        self.edited
    }

    pub(super) fn with_gate(mut self, gate: Option<String>) -> Self {
        self.gate = gate;
        self
    }

    pub(crate) fn gate(&self) -> Option<&str> {
        self.gate.as_deref()
    }

    /// The function name, for a line a PERSON reads.
    ///
    /// Not a key - this module's header carries the measurement that says so - and nothing built
    /// from this reaches nextest. `super::coverage` prints it so a reader can find a test the
    /// proof left out; the filter and the failure comparison both go through the whole key.
    pub(crate) fn name(&self) -> &str {
        self.name.as_str()
    }

    /// The workspace package that owns this test's nextest selector.
    pub(super) fn package(&self) -> &str {
        match &self.binary {
            Binary::Package(package) | Binary::Target(package, _) => package.as_str(),
        }
    }

    /// The repository-relative path of the file that declares this test.
    pub(crate) fn file(&self) -> &str {
        &self.file
    }

    /// The filter expression term that runs exactly this test.
    ///
    /// Parenthesised rather than relying on `&` binding tighter than `+`, because the whole
    /// expression is built by joining terms and a precedence surprise here is a silently wider
    /// run rather than an error.
    pub(super) fn term(&self) -> String {
        format!(
            "({} & test(/^{}(?:.*::)?{}(?:::|$)/))",
            self.binary.predicate(),
            self.within.prefix(),
            self.name.as_str()
        )
    }

    /// Is the failure nextest reported as `binary_id`/`path` this test?
    ///
    /// The SAME key the filter uses, applied by us rather than by nextest - so it catches a
    /// filter that stopped filtering (a version whose expression syntax moved, a predicate this
    /// tree spells differently) and not a key that is wrong. Two enforcers of one key, which is
    /// what defence in depth is here; it is not two independent keys, and claiming otherwise is
    /// how this comparison came to accept a name-collided failure.
    ///
    /// `binary_id` is absent for the `cargo test` wording, which prints no binary id - so the
    /// coarse half of the key cannot be checked there and is not. That path is only reached when
    /// the runner is not nextest at all.
    pub(crate) fn claims(&self, binary_id: Option<&str>, path: &str) -> bool {
        if binary_id.is_some_and(|id| !self.binary.holds(id)) {
            return false;
        }
        self.within
            .strip(path)
            .is_some_and(|rest| rest.split("::").any(|segment| segment == self.name.as_str()))
    }
}

/// What a file's added lines declare about a test module.
pub(super) enum Declares {
    /// `mod <name> {` - the body is in this same file, so its lines are in this diff by
    /// construction and there is no second file to look for.
    Inline,
    /// `mod <name>;` - the module's source is another file. One entry per declaration, each the
    /// candidates cargo would compile, in the order [`declared_module_files`] produces them.
    OutOfLine(Vec<Vec<String>>),
}

/// The test module a file that named no test declares, if this can read one.
///
/// The declaration is read from the ADDED lines, and for a bare `#[cfg(test)]` from the item under
/// it in the post-image - the same split `super::attributes::adds` makes, and for the same reason:
/// the attribute and its item are two lines and only the attribute has to be new.
///
/// An INLINE module wins over an out-of-line one when a hunk adds both, because an inline body
/// arrives with the file and is the shape that needs no second file to exist. Out-of-line
/// declarations are ALL kept: a caller that saw only the last one answered for a file whose
/// first declaration enabled a module nobody had looked at.
///
/// `None` when nothing in the added lines declares a module at all. `super::scoped` reads that as
/// a refusal: something made the file a test file and this cannot account for it.
pub(super) fn accounted_for(file: &ChangedFile, lines: &[&str]) -> Option<Declares> {
    let mut out_of_line: Vec<Vec<String>> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    for added in &file.added {
        let trimmed = added.text.trim();
        // `number` is 1-based, so it is the 0-based index of the line after this one.
        let (at, item) = if trimmed
            .strip_prefix("#[cfg(test)]")
            .is_some_and(|rest| rest.trim().is_empty())
        {
            if cut_below_its_twin(file, lines, added) {
                continue;
            }
            item_below(lines, added.number)?
        } else {
            (added.number.saturating_sub(1), trimmed)
        };
        if !item_head(item).starts_with("mod ") {
            continue;
        }
        if item.contains('{') {
            return Some(Declares::Inline);
        }
        // A declaration is reached twice when its own attribute is added too: once from the
        // attribute and once from the `mod` line. It is one declaration, keyed by its line.
        if let Some(name) = module_name(item)
            && !seen.contains(&at)
        {
            seen.push(at);
            out_of_line.push(declared_module_files(&file.path, name, relocated(lines, at).as_deref()));
        }
    }
    (!out_of_line.is_empty()).then_some(Declares::OutOfLine(out_of_line))
}

/// Is this added `#[cfg(test)]` where the diff CUT its block rather than a new attribute?
///
/// An added block that ends in a line equal to the one above it can be cut one line higher, and
/// the post-image cannot say which cut `git diff` chose: inserting `mod a;` above an existing
/// `#[cfg(test)] mod b;` is shown as `+mod a;` `+#[cfg(test)]` under the old attribute just as
/// well as `+#[cfg(test)]` `+mod a;` above it. In the first spelling the added attribute sits over
/// `mod b;`, which base already gated, and reading it as a new gate reported `b`'s untouched file
/// as a module this diff enabled - a refusal of a correct change, and the last-wins resolution
/// then hid the declaration that was really added.
///
/// Exact rather than a guess: the line above the block is context, so base has it directly over
/// the item below the block, and that item was gated there. An attribute NOT preceded by itself
/// reads a new gate as before.
fn cut_below_its_twin(file: &ChangedFile, lines: &[&str], added: &AddedLine) -> bool {
    let is_added = |number: usize| file.added.iter().any(|one| one.number == number);
    if is_added(added.number.saturating_add(1)) {
        return false;
    }
    let mut first = added.number;
    while first > 1 && is_added(first.saturating_sub(1)) {
        first = first.saturating_sub(1);
    }
    first
        .checked_sub(2)
        .and_then(|above| lines.get(above))
        .is_some_and(|line| line.trim() == added.text.trim())
}

/// The `#[path = ".."]` value on the declaration at 0-based `at`, if it carries one.
///
/// Read out of the attribute block `attributes::attached` resolves, so a wrapped attribute in the
/// block does not hide it. `crates/sutura-app/tests/golden.rs` writes this, and ignoring it would
/// resolve the declaration to a file that is not there - which is a refusal, so the wrong answer
/// here reddens a correct change.
pub(super) fn relocated(lines: &[&str], at: usize) -> Option<String> {
    attached(lines, at).into_iter().find_map(|(_, opening)| {
        opening
            .strip_prefix("#[path")?
            .trim_start()
            .strip_prefix('=')?
            .trim()
            .strip_prefix('"')?
            .split('"')
            .next()
            .map(String::from)
    })
}

/// Which test binary a test compiles into - the coarsest half of the key.
///
/// Measured binary-id shapes on the pinned nextest: a package's lib unit tests are `<package>`, an
/// integration target is `<package>::<target>`, and a bin's unit tests are `<package>::bin/<name>`.
/// A file under `tests/` at the top level IS a target, so its id is exact. A file under `src/`
/// could be compiled into the lib's binary or a bin's and its path does not say which, so the
/// qualifier there is the package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Binary {
    /// Any binary of this package.
    Package(CargoName),
    /// Exactly one integration target: `tests/<target>.rs`.
    Target(CargoName, CargoName),
}

impl Binary {
    /// The nextest predicate that selects it.
    pub(super) fn predicate(&self) -> String {
        match *self {
            Self::Package(ref package) => format!("package(={})", package.as_str()),
            Self::Target(ref package, ref target) => {
                format!("binary_id(={}::{})", package.as_str(), target.as_str())
            }
        }
    }

    /// Could a failure nextest attributes to `id` have come from here?
    pub(super) fn holds(&self, id: &str) -> bool {
        match *self {
            Self::Package(ref package) => id
                .strip_prefix(package.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with("::")),
            Self::Target(ref package, ref target) => {
                id.strip_prefix(package.as_str()).and_then(|rest| rest.strip_prefix("::")) == Some(target.as_str())
            }
        }
    }
}

/// The module path a test file contributes, from its crate or target root.
///
/// `model::qualified` for `crates/sutura-domain/src/model/qualified/tests.rs`. Empty for a crate
/// root, for a target root, and for any file whose place in the module tree its path does not
/// settle - `tests/golden/catalogs.rs` is reached by a `#[path]` attribute from another file, so
/// the path is not the answer there and this claims nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Module(String);

impl Module {
    /// The module path of a file at `inner`, relative to the `src/` it sits under.
    ///
    /// `None` when any segment is not an identifier, which is the conservative direction: no
    /// prefix rather than a wrong one.
    fn of(inner: &str) -> Option<Self> {
        let stem = inner.strip_suffix(".rs")?;
        // `a/b/mod.rs` IS module `a::b`, declared one level up.
        let stem = stem.strip_suffix("/mod").unwrap_or(stem);
        stem.split('/')
            .all(|segment| Ident::parse(segment).is_some())
            .then(|| Self(stem.replace('/', "::")))
    }

    /// The module one segment names.
    fn named(segment: &Ident) -> Self {
        Self(String::from(segment.as_str()))
    }

    /// Add a module declaration's name to the path reached so far.
    fn nested(&self, child: &Ident) -> Self {
        if self.0.is_empty() {
            Self::named(child)
        } else {
            Self(format!("{}::{}", self.0, child.as_str()))
        }
    }

    /// The prefix a test path under this module begins with: `model::qualified::`, or empty.
    pub(super) fn prefix(&self) -> String {
        if self.0.is_empty() {
            String::new()
        } else {
            format!("{}::", self.0)
        }
    }

    /// `path` with this module's prefix removed, or `None` when it does not begin with it.
    ///
    /// Through [`Module::prefix`] so the separator rule is stated once: an empty prefix strips
    /// nothing, which is what `strip_prefix("")` already answers.
    pub(super) fn strip<'a>(&self, path: &'a str) -> Option<&'a str> {
        path.strip_prefix(self.prefix().as_str())
    }
}

/// Where a test file's tests land: which binary, and under what module path.
pub(super) struct Place {
    pub(super) binary: Binary,
    pub(super) within: Module,
}

/// Resolve `path` to the binary and module path its tests carry.
///
/// `None` when no ancestor `Cargo.toml` declares a package, which means cargo compiles nothing
/// from this file and it has no tests to run. The package is read rather than derived from the
/// directory name, because the two differ in this workspace: `dev/` is package `sutura-dev`.
pub(super) fn place(path: &str, read: &PostImage<'_>) -> Option<Place> {
    let (package, dir) = owning_package(path, read)?;
    let rest = path.get(dir.len()..)?.trim_start_matches('/');
    if let Some(inner) = rest.strip_prefix("tests/") {
        // A top-level `tests/<stem>.rs` IS a target, so its binary id is exact.
        if let Some(target) = inner
            .strip_suffix(".rs")
            .filter(|stem| !stem.contains('/'))
            .and_then(CargoName::parse)
        {
            return Some(Place {
                binary: Binary::Target(package, target),
                within: Module::default(),
            });
        }
        // Anything deeper is a submodule of one, and which one under what name is a DECLARATION
        // rather than a path. Falling back to the package alone is what this tree needed reading:
        // 25 of its 41 duplicated test names were conflated by that fallback, nearly all of them
        // in `crates/sutura-app/tests/golden/`.
        return Some(included_by(&package, dir, inner, read).unwrap_or_else(|| Place {
            binary: Binary::Package(package),
            within: Module::default(),
        }));
    }
    // A crate root and a `src/bin/<name>.rs` are both roots: their module path is empty, and
    // deriving one from the path would produce `bin::<name>`, which no test carries.
    let within = rest
        .strip_prefix("src/")
        .filter(|inner| !matches!(*inner, "lib.rs" | "main.rs") && !inner.starts_with("bin/"))
        .and_then(|inner| relocated_src(dir, inner, read).or_else(|| Module::of(inner)))
        .unwrap_or_default();
    Some(Place {
        binary: Binary::Package(package),
        within,
    })
}

/// A `src/` file's module path when some OTHER file in the same crate claims it with `#[path]`,
/// the direction [`Module::of`] cannot see because it reads only this file's OWN location.
///
/// `xtask/src/changes.rs` keeps `xtask/src/affected.rs` as its sibling, and that file declares
/// `affected/lockfile.rs` through another `#[path]`. A path-derived key for the latter omits
/// `changes::`. Walk each readable out-of-line declaration from the crate root, carrying its
/// declared name, and return a key only if the route crossed a `#[path]` edge. Ordinary modules
/// keep [`Module::of`]'s path-derived answer. Inline modules are outside this walk; a file included
/// under multiple module names gets the first readable route, which cannot name both. This walk
/// does not evaluate `cfg`, so a route absent from the test binary can still yield
/// a key; the causality runner reports a filter matching no test as INCONCLUSIVE.
fn relocated_src(dir: &str, inner: &str, read: &PostImage<'_>) -> Option<Module> {
    let target = in_dir(dir, &format!("src/{inner}"));
    let root = ["src/main.rs", "src/lib.rs"]
        .into_iter()
        .map(|path| in_dir(dir, path))
        .find(|path| read(path).is_some())?;
    declared_route(root, &target, read, true)
}

/// Follow readable module declarations from a root to a file, carrying the declared names.
/// `path_only` leaves ordinary `src/` modules to their path-derived key.
fn declared_route(root: String, target: &str, read: &PostImage<'_>, path_only: bool) -> Option<Module> {
    let mut pending = vec![(root, Module::default(), false)];
    let mut visited = BTreeSet::new();
    while let Some((path, within, crossed_path)) = pending.pop() {
        if !visited.insert(path.clone()) {
            continue;
        }
        let Some(text) = read(&path) else {
            continue;
        };
        let code = code_lines(&text);
        let lines: Vec<&str> = code.iter().map(String::as_str).collect();
        for (at, line) in lines.iter().enumerate() {
            let Some(name) = module_name(line).and_then(Ident::parse) else {
                continue;
            };
            let relocation = relocated(&lines, at);
            let crossed_path = crossed_path || relocation.is_some();
            for candidate in declared_module_files(&path, name.as_str(), relocation.as_deref()) {
                if read(&candidate).is_none() {
                    continue;
                }
                let module = within.nested(&name);
                if candidate == target && (!path_only || crossed_path) {
                    return Some(module);
                }
                pending.push((candidate, module, crossed_path));
            }
        }
    }
    None
}

/// The target that includes a file deeper under `tests/`, and the module name it arrives as.
///
/// cargo compiles only the TOP level of `tests/` as targets, so `tests/golden/dialects.rs` is a
/// submodule of one - and which one, under what name, is settled by the declaration reaching it
/// rather than by its path. `tests/golden.rs` carries `#[path = "golden/dialects.rs"] mod
/// dialects;`, so the binary is `<package>::golden` and the module is `dialects`. Reading the
/// DECLARATION rather than guessing from the path is the pattern `regions::declared_under_cfg_test`
/// already uses, and for the same reason: `golden.rs`'s own comment records that a bare
/// `mod dialects;` there would resolve to `tests/dialects.rs` instead, so the name and the path
/// are genuinely independent and a guess would be a filter matching nothing.
///
/// Only the target named by the FIRST segment is consulted. A file that some OTHER target also
/// pulls in by `#[path]` is therefore keyed to this one - which NARROWS the filter rather than
/// widening it, so the failure direction is a loud `RedOutsideTheDiff` and never a false green.
/// `sutura-app`'s `tests/support/support.rs`, which `golden.rs` pulls in by `#[path]`, has no
/// integration root above it and so falls back to the package.
fn included_by(package: &CargoName, dir: &str, inner: &str, read: &PostImage<'_>) -> Option<Place> {
    let (first, _) = inner.split_once('/')?;
    let target = CargoName::parse(first)?;
    let root = [format!("tests/{first}.rs"), format!("tests/{first}/main.rs")]
        .into_iter()
        .map(|path| in_dir(dir, &path))
        .find(|path| read(path).is_some())?;
    let file = in_dir(dir, &format!("tests/{inner}"));
    let within = if file == root {
        Module::default()
    } else {
        declared_route(root, &file, read, false)?
    };
    Some(Place {
        binary: Binary::Target(package.clone(), target),
        within,
    })
}

/// Where the out-of-line module `name`, declared in the file at `path`, keeps its own source.
///
/// Both spellings, because either is legal and only one exists at a time. `lib.rs`, `main.rs` and
/// `<stem>/mod.rs` declare their children BESIDE themselves; any other `<stem>.rs` declares them
/// under `<stem>/`. A `#[path = ".."]` on the declaration overrides all of that, resolved against
/// the declaring file's own directory - `tests/golden.rs` uses it, so not following it would look
/// for a file that is not there.
///
/// The inverse of `regions::declared_under_cfg_test`, which walks child to parent. Written here
/// because it is the same path arithmetic `in_dir` and `owning_package` do, and because
/// `super::scoped` needed to answer a question the sentence it PRINTED had been asserting: is the
/// declared module's own file in this diff at all?
///
/// A `#[path = "../x.rs"]` is ordinary Rust - a test binary that compiles a module kept beside the
/// crate's sources. The attribute is resolved against the declaring file's directory, so the raw
/// join carries `..` segments ("tests/../src/x.rs") that name the same file as "src/x.rs" does.
/// The candidates are compared against the diff's own file list by STRING, so the segments are
/// collapsed lexically first: a path with `..` in it never equals any diff path, and a correct
/// include of an in-diff file would refuse forever.
///
/// LATENT, recorded so it is not rediscovered: a `mod child;` nested INSIDE an inline `mod a {}`
/// of `lib.rs` resolves here to `child.rs` rather than to Rust's `a/child.rs`. Unreachable through
/// the current call graph - [`accounted_for`] answers [`Declares::Inline`] on the parent `mod a {`
/// first, so the nested declaration never reaches this function. It is wrong the moment something
/// else calls it.
pub(super) fn declared_module_files(path: &str, name: &str, relocated: Option<&str>) -> Vec<String> {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    if let Some(rel) = relocated {
        return vec![collapse(&in_dir(dir, rel))];
    }
    let base = match file {
        "lib.rs" | "main.rs" | "mod.rs" => String::from(dir),
        stem => in_dir(dir, stem.strip_suffix(".rs").unwrap_or(stem)),
    };
    vec![
        collapse(&in_dir(&base, &format!("{name}.rs"))),
        collapse(&in_dir(&base, &format!("{name}/mod.rs"))),
    ]
}

/// Lexically collapse `.` and `..` segments of a joined path - `a/b/../c` becomes `a/c`.
fn collapse(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "." => {}
            ".." => match out.pop() {
                Some(_) | None => {}
            },
            other => out.push(other),
        }
    }
    out.join("/")
}

/// Does a cargo target build `path`: a target root, or a file one declares with `mod`?
///
/// Strict where [`place`] falls back: a file under `tests/` that no root declares, or a `src/` file
/// no `mod` reaches, is `false` here and has a package-wide place there. The declarations are read
/// without evaluating `cfg`, so a module a `cfg` compiles out still counts as declared; a `mod`
/// inside a comment is not a declaration. Only the `src/` roots `lib.rs`, `main.rs`,
/// `bin/<name>.rs` and `bin/<name>/main.rs` are walked from: a file reached only through a
/// `src/bin/<name>/` module is `false`, which keeps its tests measured.
pub(super) fn is_built(path: &str, read: &PostImage<'_>) -> bool {
    let Some((package, dir)) = owning_package(path, read) else {
        return false;
    };
    let rest = path.get(dir.len()..).unwrap_or_default().trim_start_matches('/');
    if let Some(inner) = rest.strip_prefix("tests/") {
        return match inner.split_once('/') {
            None => is_rust(inner),
            Some(_) => included_by(&package, dir, inner, read).is_some(),
        };
    }
    let Some(inner) = rest.strip_prefix("src/") else {
        return false;
    };
    if let Some(bin) = inner.strip_prefix("bin/") {
        return match bin.split_once('/') {
            None => is_rust(bin),
            Some((_, rest)) => rest == "main.rs",
        };
    }
    ["src/lib.rs", "src/main.rs"]
        .into_iter()
        .map(|root| in_dir(dir, root))
        .any(|root| root == path || read(&root).is_some() && declared_route(root, path, read, false).is_some())
}

fn is_rust(name: &str) -> bool {
    std::path::Path::new(name).extension().is_some_and(|ext| ext == "rs")
}

/// `rel` under `dir`, where an empty `dir` is the repo root.
fn in_dir(dir: &str, rel: &str) -> String {
    if dir.is_empty() {
        String::from(rel)
    } else {
        format!("{dir}/{rel}")
    }
}

/// The package owning `path`, and that package's directory - empty for one at the repo root.
///
/// The nearest ancestor directory whose `Cargo.toml` declares a `[package]` name, walking up.
/// `changes::package_name` reads the manifest, because the TOML shape is the part that could rot
/// and one reader for it is enough; the WALK differs - this one goes through the post-image reader
/// so the resolution is testable without a checkout.
fn owning_package<'p>(path: &'p str, read: &PostImage<'_>) -> Option<(CargoName, &'p str)> {
    let mut dir = path;
    loop {
        dir = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
        if let Some(text) = read(&in_dir(dir, "Cargo.toml"))
            && let Some(name) = package_name(&text)
            && let Some(package) = CargoName::parse(&name)
        {
            return Some((package, dir));
        }
        if dir.is_empty() {
            return None;
        }
    }
}

/// The cargo package that compiles `path`, if one does.
///
/// The same walk [`place`] already does, exposed on its own for [`super::reverted`]: whether a
/// reverted file can reach a test in scope is first a question about which package compiles each
/// of them, and deriving that a second way would be a second thing to keep in step with this
/// workspace's directory-name-is-not-the-package-name shape (`dev/` is `sutura-dev`).
pub(super) fn package(path: &str, read: &PostImage<'_>) -> Option<CargoName> {
    owning_package(path, read).map(|(name, _)| name)
}

#[cfg(test)]
mod tests {
    use super::{AddedTest, declared_module_files, place};
    use crate::causality::diff::ChangedFile;
    use crate::causality::fixtures::{changed, manifest, tree};
    use crate::causality::regions::PostImage;
    use crate::causality::scoped::Scan;

    /// The filterset for the tests `provable` added, through the scan that builds the keys.
    ///
    /// The expression is what a person reads in the gate's own output, so it is asserted whole
    /// rather than field by field: a change to the pattern that still parses is exactly the shape
    /// that widens a run silently.
    fn filterset(files: &[ChangedFile], provable: &[&str], read: &PostImage<'_>) -> String {
        let owned: Vec<String> = provable.iter().map(|path| String::from(*path)).collect();
        match Scan::of(files, &owned, read) {
            Scan::Runnable(scoped) => scoped.filterset(),
            other => panic!("expected runnable tests, got {other:?}"),
        }
    }

    #[test]
    fn a_crate_root_and_a_mod_rs_get_the_module_path_cargo_gives_them() {
        // `lib.rs` and `main.rs` ARE the root, so a prefix from their path would be wrong.
        // `a/b/mod.rs` IS module `a::b`, not `a::b::mod`.
        let read = tree(&[
            ("crates/x/Cargo.toml", &manifest("x")),
            ("crates/x/src/lib.rs", "\n"),
            ("crates/x/src/deep/mod.rs", "\n"),
            ("crates/x/src/deep/nested.rs", "\n"),
        ]);
        let prefix = |path: &str| place(path, &read).expect("a package").within.prefix();
        assert_eq!(prefix("crates/x/src/lib.rs"), "");
        assert_eq!(prefix("crates/x/src/deep/mod.rs"), "deep::");
        assert_eq!(prefix("crates/x/src/deep/nested.rs"), "deep::nested::");
    }

    #[test]
    fn a_declared_module_is_resolved_to_the_file_cargo_would_compile() {
        // The three layouts, because `super::scoped` compares the answer against the diff's own
        // file list: getting it wrong either refuses a correct change or passes a module of
        // pre-existing tests that just became compiled.
        assert_eq!(
            declared_module_files("crates/x/src/lib.rs", "tests", None),
            vec![
                String::from("crates/x/src/tests.rs"),
                String::from("crates/x/src/tests/mod.rs")
            ]
        );
        // A non-root file declares its children one directory DOWN, under its own stem.
        assert_eq!(
            declared_module_files("crates/x/src/model.rs", "tests", None),
            vec![
                String::from("crates/x/src/model/tests.rs"),
                String::from("crates/x/src/model/tests/mod.rs")
            ]
        );
        // `a/b/mod.rs` IS module `b`, so its children sit beside it rather than under `mod/`.
        assert_eq!(
            declared_module_files("crates/x/src/deep/mod.rs", "tests", None),
            vec![
                String::from("crates/x/src/deep/tests.rs"),
                String::from("crates/x/src/deep/tests/mod.rs")
            ]
        );
    }

    #[test]
    fn a_path_attribute_on_the_declaration_is_the_answer_rather_than_the_layout() {
        // `crates/sutura-app/tests/golden.rs` writes exactly this, so a resolver that ignored the
        // attribute would look for `tests/golden/catalogs/..` and find nothing - and "not in this
        // diff" is a refusal, so the wrong answer here reddens a correct change.
        assert_eq!(
            declared_module_files("crates/x/tests/golden.rs", "catalogs", Some("golden/catalogs.rs")),
            vec![String::from("crates/x/tests/golden/catalogs.rs")]
        );
    }
    #[test]
    fn a_path_attribute_through_a_parent_segment_names_the_file_the_diff_lists() {
        // `xtask/tests/*.rs` includes `xtask/src/scratch_tree.rs` with
        // `#[path = "../src/scratch_tree.rs"]`. The raw join is `tests/../src/...`, which names the
        // same file as `src/...` but never EQUALS it, and `super::scoped` compares candidates to
        // the diff's file list by string - so without the collapse below, a test binary that
        // compiles an in-diff module refuses with "its own file is not in this diff" forever.
        assert_eq!(
            declared_module_files("xtask/tests/api_docs.rs", "scratch_tree", Some("../src/scratch_tree.rs")),
            vec![String::from("xtask/src/scratch_tree.rs")]
        );
    }
    #[test]
    fn the_filterset_qualifies_a_name_by_the_package_and_the_module_it_sits_in() {
        // THE DEFECT. A bare `test(/(?:^|::)sums(?:::|$)/)` matched six tests in three packages
        // on the pinned nextest - including a MODULE called `sums` in another package - so a
        // name-collided failure was accepted as this test's red. The package and the file's module
        // path are both in the term, and both come from the file's own path.
        let files = vec![changed(
            "crates/sutura-domain/src/model/qualified/tests.rs",
            1,
            &["#[test]", "fn sums() {}"],
        )];
        let read = tree(&[
            ("crates/sutura-domain/src/model/qualified/tests.rs", "#[test]\nfn sums() {}\n"),
            ("crates/sutura-domain/Cargo.toml", &manifest("sutura-domain")),
        ]);
        assert_eq!(
            filterset(&files, &["crates/sutura-domain/src/model/qualified/tests.rs"], &read),
            "(package(=sutura-domain) & test(/^model::qualified::tests::(?:.*::)?sums(?:::|$)/))"
        );
    }

    #[test]
    fn an_integration_target_is_qualified_by_its_exact_binary_id() {
        // `tests/<stem>.rs` IS a cargo target, so nextest's id for it is exactly
        // `<package>::<stem>` - measured on 0.9.143. That separates it from a same-named unit
        // test in the same package's lib, which `package(=..)` alone would pull in.
        let files = vec![changed("crates/x/tests/served.rs", 1, &["#[test]", "fn sums() {}"])];
        let read = tree(&[
            ("crates/x/tests/served.rs", "#[test]\nfn sums() {}\n"),
            ("crates/x/Cargo.toml", &manifest("x")),
        ]);
        assert_eq!(
            filterset(&files, &["crates/x/tests/served.rs"], &read),
            "(binary_id(=x::served) & test(/^(?:.*::)?sums(?:::|$)/))"
        );
    }

    #[test]
    fn a_file_deeper_under_tests_is_keyed_by_the_declaration_that_reaches_it() {
        // cargo compiles only the top level of `tests/`, so `tests/golden/catalogs.rs` is a
        // submodule of the `golden` target - and the name it arrives under is a `#[path]`
        // declaration rather than its path. `golden.rs` records why they differ: a bare
        // `mod catalogs;` there would resolve to `tests/catalogs.rs` instead.
        //
        // Worth more than tidiness: the two tier-backed cells that produced #278's false green
        // are `sutura-app::differential`, and the golden suite is `sutura-app::golden`. Keyed by
        // the package alone, a `differential` failure could be read as a golden test's evidence.
        let target = concat!(
            "#[cfg(test)]\n",                     // 1
            "#[path = \"golden/catalogs.rs\"]\n", // 2
            "mod catalogs;\n",                    // 3
        );
        let files = vec![changed("crates/x/tests/golden/catalogs.rs", 1, &["#[test]", "fn sums() {}"])];
        let read = tree(&[
            ("crates/x/tests/golden/catalogs.rs", "#[test]\nfn sums() {}\n"),
            ("crates/x/tests/golden.rs", target),
            ("crates/x/Cargo.toml", &manifest("x")),
        ]);
        assert_eq!(
            filterset(&files, &["crates/x/tests/golden/catalogs.rs"], &read),
            "(binary_id(=x::golden) & test(/^catalogs::(?:.*::)?sums(?:::|$)/))"
        );
    }

    #[test]
    fn a_tests_file_reached_through_two_path_declarations_keeps_both_module_names() {
        let files = vec![changed(
            "crates/x/tests/differential/federated/bounds.rs",
            1,
            &["#[test]", "fn caps_results() {}"],
        )];
        let read = tree(&[
            ("crates/x/Cargo.toml", &manifest("x")),
            (
                "crates/x/tests/differential.rs",
                "#[path = \"differential/federated.rs\"]\nmod federation;\n",
            ),
            (
                "crates/x/tests/differential/federated.rs",
                "#[path = \"federated/bounds.rs\"]\nmod bounds;\n",
            ),
            (
                "crates/x/tests/differential/federated/bounds.rs",
                "#[test]\nfn caps_results() {}\n",
            ),
        ]);
        assert_eq!(
            filterset(&files, &["crates/x/tests/differential/federated/bounds.rs"], &read),
            "(binary_id(=x::differential) & test(/^federation::bounds::(?:.*::)?caps_results(?:::|$)/))"
        );
    }

    #[test]
    fn a_directory_integration_root_keeps_its_target_and_child_path() {
        let files = vec![changed("crates/x/tests/served/cells.rs", 1, &["#[test]", "fn responds() {}"])];
        let read = tree(&[
            ("crates/x/Cargo.toml", &manifest("x")),
            ("crates/x/tests/served/main.rs", "#[path = \"cells.rs\"]\nmod requests;\n"),
            ("crates/x/tests/served/cells.rs", "#[test]\nfn responds() {}\n"),
        ]);
        assert_eq!(
            filterset(&files, &["crates/x/tests/served/cells.rs"], &read),
            "(binary_id(=x::served) & test(/^requests::(?:.*::)?responds(?:::|$)/))"
        );
    }

    #[test]
    fn a_src_file_relocated_by_path_is_keyed_by_the_declaration_that_claims_it() {
        // `xtask/src/changes.rs` keeps `xtask/src/affected.rs` beside itself with `#[path]`
        // rather than moving it under `changes/`, so `affected.rs`'s own path says `affected::`
        // and the real module is `changes::affected::`. A filter built from the path-only guess
        // matched no compiled test at all - `#[test]` in `affected.rs` sits under `changes`, not
        // at the crate root - which is exactly the "no binary IDs matched this" a person can act
        // on the least: the tool named a test correctly and nextest had never heard of it.
        let files = vec![changed("crates/x/src/affected.rs", 1, &["#[test]", "fn sums() {}"])];
        let read = tree(&[
            ("crates/x/Cargo.toml", &manifest("x")),
            ("crates/x/src/main.rs", "mod changes;\n"),
            ("crates/x/src/changes.rs", "#[path = \"affected.rs\"]\nmod affected;\n"),
            ("crates/x/src/affected.rs", "#[test]\nfn sums() {}\n"),
        ]);
        assert_eq!(
            filterset(&files, &["crates/x/src/affected.rs"], &read),
            "(package(=x) & test(/^changes::affected::(?:.*::)?sums(?:::|$)/))"
        );
    }

    #[test]
    fn a_src_file_relocated_through_two_path_declarations_keeps_both_module_names() {
        let files = vec![changed("crates/x/src/affected/lockfile.rs", 1, &["#[test]", "fn sums() {}"])];
        let read = tree(&[
            ("crates/x/Cargo.toml", &manifest("x")),
            ("crates/x/src/main.rs", "mod changes;\n"),
            ("crates/x/src/changes.rs", "#[path = \"affected.rs\"]\nmod affected;\n"),
            (
                "crates/x/src/affected.rs",
                "#[path = \"affected/lockfile.rs\"]\nmod lockfile;\n",
            ),
            ("crates/x/src/affected/lockfile.rs", "#[test]\nfn sums() {}\n"),
        ]);
        assert_eq!(
            filterset(&files, &["crates/x/src/affected/lockfile.rs"], &read),
            "(package(=x) & test(/^changes::affected::lockfile::(?:.*::)?sums(?:::|$)/))"
        );
    }

    #[test]
    fn a_path_declared_inside_mod_rs_resolves_from_that_files_directory() {
        let files = vec![changed("crates/x/src/foo/inner/leaf.rs", 1, &["#[test]", "fn sums() {}"])];
        let read = tree(&[
            ("crates/x/Cargo.toml", &manifest("x")),
            ("crates/x/src/main.rs", "mod foo;\n"),
            ("crates/x/src/foo/mod.rs", "#[path = \"inner/leaf.rs\"]\nmod leaf;\n"),
            ("crates/x/src/foo/inner/leaf.rs", "#[test]\nfn sums() {}\n"),
        ]);
        assert_eq!(
            filterset(&files, &["crates/x/src/foo/inner/leaf.rs"], &read),
            "(package(=x) & test(/^foo::leaf::(?:.*::)?sums(?:::|$)/))"
        );
    }

    #[test]
    fn a_root_path_declaration_uses_its_module_name_instead_of_its_directory() {
        let files = vec![changed("crates/x/src/sub/foo.rs", 1, &["#[test]", "fn sums() {}"])];
        let read = tree(&[
            ("crates/x/Cargo.toml", &manifest("x")),
            ("crates/x/src/main.rs", "#[path = \"sub/foo.rs\"]\nmod foo;\n"),
            ("crates/x/src/sub/foo.rs", "#[test]\nfn sums() {}\n"),
        ]);
        assert_eq!(
            filterset(&files, &["crates/x/src/sub/foo.rs"], &read),
            "(package(=x) & test(/^foo::(?:.*::)?sums(?:::|$)/))"
        );
    }

    #[test]
    fn a_helper_with_no_integration_root_above_it_falls_back_to_the_package() {
        // `tests/support/mod.rs` has no integration root above it, so the declaration that would
        // name a binary is not there. The package alone is the honest answer; claiming one of the
        // targets that share it would be a filter matching nothing for the others.
        let files = vec![changed("crates/x/tests/support/mod.rs", 1, &["#[test]", "fn sums() {}"])];
        let read = tree(&[
            ("crates/x/tests/support/mod.rs", "#[test]\nfn sums() {}\n"),
            ("crates/x/Cargo.toml", &manifest("x")),
        ]);
        assert_eq!(
            filterset(&files, &["crates/x/tests/support/mod.rs"], &read),
            "(package(=x) & test(/^(?:.*::)?sums(?:::|$)/))"
        );
    }

    #[test]
    fn the_package_is_read_from_the_manifest_rather_than_the_directory_name() {
        // They differ here: `dev/` is package `sutura-dev`, so a filter built from the directory
        // name would name a package nextest does not know and match nothing.
        let files = vec![changed("dev/src/scope.rs", 1, &["#[test]", "fn sums() {}"])];
        let read = tree(&[
            ("dev/src/scope.rs", "#[test]\nfn sums() {}\n"),
            ("dev/Cargo.toml", &manifest("sutura-dev")),
        ]);
        assert_eq!(
            filterset(&files, &["dev/src/scope.rs"], &read),
            "(package(=sutura-dev) & test(/^scope::(?:.*::)?sums(?:::|$)/))"
        );
    }
    #[test]
    fn a_collided_name_in_another_package_is_not_this_test() {
        // The comparison side of the same key, and the false green it closes: with the name
        // alone, `pb other::sums` and `pb sums::inner` were both accepted for a scoped `sums`,
        // so a vacuous added test rode a pre-existing failure to `ok - red on base, green on
        // head`. Reproduced on the pinned nextest before the qualifier went in.
        let files = vec![changed("crates/pa/src/lib.rs", 1, &["#[test]", "fn sums() {}"])];
        let read = tree(&[
            ("crates/pa/src/lib.rs", "#[test]\nfn sums() {}\n"),
            ("crates/pa/Cargo.toml", &manifest("pa")),
        ]);
        let scan = Scan::of(&files, &[String::from("crates/pa/src/lib.rs")], &read);
        let Scan::Runnable(scoped) = scan else {
            panic!("expected one runnable test");
        };
        let one: &AddedTest = &scoped.tests()[0];
        assert!(one.claims(Some("pa"), "tests::sums"), "its own package");
        assert!(!one.claims(Some("pb"), "other::sums"), "another package's module");
        assert!(!one.claims(Some("pb"), "sums::inner"), "another package's module named sums");
        assert!(!one.claims(Some("pc::bin/pc"), "tests::sums"), "another package's bin");
    }

    #[test]
    fn a_sibling_module_in_the_same_package_is_not_this_test() {
        // `deserialization_goes_through_the_constructor` occurs in four of `sutura-domain`'s
        // modules, all in the lib's own binary - so the binary id cannot separate them and the
        // module path is what does. A test added in `src/calendar.rs` is not the one in
        // `src/model.rs`.
        let files = vec![changed(
            "crates/sutura-domain/src/calendar.rs",
            1,
            &["#[test]", "fn deserialization_goes_through_the_constructor() {}"],
        )];
        let read = tree(&[
            (
                "crates/sutura-domain/src/calendar.rs",
                "#[test]\nfn deserialization_goes_through_the_constructor() {}\n",
            ),
            ("crates/sutura-domain/Cargo.toml", &manifest("sutura-domain")),
        ]);
        let scan = Scan::of(&files, &[String::from("crates/sutura-domain/src/calendar.rs")], &read);
        let Scan::Runnable(scoped) = scan else {
            panic!("expected one runnable test");
        };
        let one: &AddedTest = &scoped.tests()[0];
        let name = "deserialization_goes_through_the_constructor";
        assert!(one.claims(Some("sutura-domain"), &format!("calendar::tests::{name}")));
        assert!(!one.claims(Some("sutura-domain"), &format!("model::tests::{name}")));
        assert!(!one.claims(Some("sutura-domain"), &format!("definitions::tests::{name}")));
        // An rstest case sits one segment BELOW the function and is still its failure.
        assert!(one.claims(Some("sutura-domain"), &format!("calendar::tests::{name}::case_2")));
        // And a name that merely CONTAINS this one is a different test.
        assert!(!one.claims(Some("sutura-domain"), &format!("calendar::tests::{name}_too")));
    }
}
