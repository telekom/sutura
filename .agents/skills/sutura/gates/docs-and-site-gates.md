# The site build and the docs gates

What `check-api-docs`, `check-docs` and the site build each read, and what a green one does not say. Routed from `SKILL.md`.

- **`just validate` renders the site now, and the reason a pixi step is allowed in it is not the
  obvious one.** No nix check builds a page and none can - the docs toolchain is Python, pixi is the
  one resolver for it, and a nix sandbox has no network to materialise a pixi environment. So the
  site build is a `validate` step rather than a check, invoking the ISOLATED docs env. **It CAN
  still fail for an environment reason**, which is the lesson two bullets down: measured with
  `.pixi/` absent, an empty package cache and no network, `failed to fetch ncurses-…conda …
  Connection refused`, exit 1. What makes that acceptable is not that the objection is spent but
  that **`nix run .#deny` in the same recipe already fails offline** - reproduced with every proxy
  pointed at a closed port: *"failed to fetch advisory database `https://github.com/RustSec/advisory-db`
  … Failed to connect to `github.com:443`"*, exit 1. **So the step adds no network requirement
  `validate` did not already have**, and that is the whole argument. Two consequences worth having:
  an offline developer whose env is already materialised CAN run it (measured, exit 0, 2.03s), and
  the recipe splits *materialise* from *render* so a cold environment prints one SKIPPED line, lets
  the nix checks report, and fails at the end - a page that cannot render still aborts at once.
  **Cost as a range, because one machine's number was 2x off on the next:** ~2s wall once the env
  exists (4.0s and 2.0s measured, mkdocs ~2.7s of it), tens of seconds to materialise it (23s and
  51s, both with a warm package cache; a cold cache downloads the env and needs a network).
- **A page can be CORRECTLY GENERATED and still not render, and that is what generating it cannot
  see.** The byte-compare `check-api-docs` used to run, over pages that were then committed, passed
  a generator emitting an unrenderable link *consistently* - `just api` produced no diff on #352 while
  `mkdocs build --strict` aborted. The link scan inside `check-api-docs` reads the destinations now. What the strict build says and rustdoc does not: rustdoc RESOLVED
  the link and was clean under both spellings, so `rustdoc::broken_intra_doc_links` would not have
  caught it either. **The discriminator is `urlsplit` inside mkdocs.** A URL scheme is
  `[a-zA-Z][a-zA-Z0-9+.-]*`, so `](crate::plan::QueryPlan)` parses as a URL with the scheme `crate`
  and is published as a dead href, while `](sutura_domain::plan::LegPlan)` is not a legal scheme
  **because of the underscore**, falls through to relative-path handling and aborts. Confirmed by
  changing one character: `suturadomain::…` builds in 1.68s. So the two are one defect and the
  tolerated spelling is a rename away from the fatal one - every crate here is `sutura-…`, i.e.
  `sutura_…` as a path. The generator drops such a destination and keeps the text now, and
  that scan is the rule over the output; the 78 dead hrefs #321 counted are gone with it.
- **Ask the RENDERER's question, not a well-formedness question that resembles it.** The first
  version of that scan decided by validating every segment of a destination as a Rust
  identifier, which is not what mkdocs asks - and review measured **five shapes that published a
  dead href at exit 0 with the gate green**: `](crate::plan::run())`, plus an `#anchor`, a `?query`,
  a `/path` and a non-ASCII segment. The verdict even counted them (`18 link destination(s), no Rust
  path among them`, `18 = 13 + 5`), which is the *"at least one row"* shape one bullet up wearing a
  different hat: **a count is not a witness that the thing counted was judged correctly.** Both
  halves key on `urlsplit` now - a scheme mkdocs does not recognise is a finding whatever follows
  it, against an ALLOWLIST of real schemes (`http`, `https`) that fails closed, and the generator
  calls `urlsplit` itself rather than reimplementing it. One list in two languages, so the gate
  compares them and fails if they disagree.
  **What neither holds:** a scheme-LESS destination is the site build's class, not the gate's -
  the gate claims only the `::` spelling there, so a single-segment `](Foo)` is caught by `--strict`
  aborting and by nothing else. A destination whose scheme is real is not judged further (an
  `https://` that 404s is nobody's rule). And rustdoc's own unresolved links - 15 of them, #321's
  first class - are #360, still open.
- **A DESTINATION total could not be this gate's floor, and finding out why is the transferable
  part.** 11 of the 13 destinations under `docs/api/` were on the one hand-written page then; the 16
  generated pages contributed 2 between them, and the point of the rewrite is to drive that to zero.
  So `continue`-ing after the marker count left **16 of 17 pages unscanned with the verdict green**
  and the total moving by 2 - `.take(1)` again. A per-page destination floor is impossible (a clean
  generated page has none), so the floor is the pages themselves: `scanned == pages.len()`, and the
  verdict prints both numbers. **When a count is the witness, check what dominates it.**
- **`--strict` escalates WARNINGs and not INFO, and that is the boundary to know.** An unrecognized
  relative link is a warning, so `--strict` fails on it. A link into a page `exclude_docs` keeps out
  of the build is **INFO**: measured as *"contains a link to 'implementation-plan.md' which is
  excluded from the built site"*, **exit 0** - a dead link on a published page behind a green docs
  job. `check-docs` holds that one now, with a fail-closed count of the links it read, so the rule
  here is the general one: a new mkdocs behaviour is unproven until you have read the log AND the
  exit status, because half of what it notices it notices at a level `--strict` ignores.
- **The file a gate reads is not always the file that ships, and that defeated the rule the gate
  was added for.** `docs/contributing.md` and `docs/changelog.md` are `pymdownx.snippets` stubs -
  their published body is `CONTRIBUTING.md` / `CHANGELOG.md` at the repo root - so `check-docs`
  read a sixteen-line include directive and counted it as a page. Measured: a link into an
  excluded page written in `CONTRIBUTING.md` left the gate green with the link total unmoved. It
  follows `--8<--` now and resolves a relative target inside an included file against the
  INCLUDING page, the way mkdocs does. **The transferable question: for every file a gate reads,
  ask whether that file is what a reader gets.**
- **Three more ways that one gate read less than its verdict said, found in one review, and each
  is a shape already in this file.** (1) A fence tracker toggling a boolean on any three-backtick
  line inverted on the first NESTED fence and read no link below it - the `check-workflows` rule
  a second time, so `xtask/src/markdown.rs` records the delimiter and its length and makes an
  unclosed block an error rather than an answer. (2) `exclude_docs` was compared as a
  docs-relative path while mkdocs matches it with `pathspec` gitignore semantics, where a pattern
  containing no `/` matches at ANY depth: the pages mkdocs dropped and the pages the gate believed
  were dropped were different sets, and both of that gate's new rules were bypassed on the
  difference. **A gate re-implementing part of a tool has to be measured against the tool, not
  against its documentation.** (3) The only floor was a repo-wide link total, and `.take(1)` on
  the page loop satisfied it with 51 of 52 pages unscanned - *at least one row* again, so the
  floor is per page now. An unreadable page was also dropped in silence eight lines above a
  `FAIL CLOSED` comment, which is the reminder that **a comment is not the direction; the code at
  the decision is.**
- **A lexer's declared divergence has to name BOTH ends of the thing it diverges on.**
  `markdown::opens` declared that an opening fence's indentation is unrestricted, for
  mkdocs-material's admonitions; `closes` diverges identically and said nothing, so a reviewer read
  it as a bug. It is not - a fence opened four columns in is closed four columns in - but the
  omission cost a review round. And the reason was overstated in the other direction: measured
  2026-09-05, `grep -rnE '^\s{4,}```' docs` matches NOTHING, so both divergences are for a shape
  mkdocs renders and this tree does not yet write. **The related loss is real and is not the one the
  limit list named:** a build instruction written as a four-column INDENTED code block is neither
  fenced nor inline, and the fenced reader dropped it silently. Changing the lexer is the wrong fix
  here, because an admonition body IS four columns in and treating it as code would blank every
  admonition `check-docs` reads links out of - so what closes it is a refusal keyed on the full
  instruction shape, read off the PROSE half, where an inline mention is already blanked as a code
  span. It fires on nothing in the tree, which is what a refusal over a shape nobody writes should
  do.
