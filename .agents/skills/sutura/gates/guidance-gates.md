# `check-guidance`

What the prose gate reads, what it cannot catch, and the checks derived from the tree. Routed from `SKILL.md`.

- **Prose in `AGENTS.md` and under `.agents/skills/` is gated, which surprises people editing it.**
  `check-guidance` scans both, and `xtask`'s own unit tests assert literal phrases out of `AGENTS.md`
  as the evidence anchoring a rule - so rewording its opening sentence turns a gate's test red rather
  than failing the gate itself. Run `just hygiene` **and** `cargo nextest run -p xtask` after editing
  either.
- **`check-guidance` reads prose and cannot catch a paraphrase.** It holds forbidden phrases, a
  version pin that must agree wherever it is written, claims known false in each recorded wording,
  the gated counts, and a page's own SHAPE - an amendment sequence that must run consecutively and a
  table header that must have a blank line above it, neither of which `mkdocs --strict` can see -
  `cargo xtask --help` and the tables themselves are the authority for how
  many, and a number here would be a second thing to keep true. It fails a cited `just` task that
  does not exist and a fixed list of forbidden phrases (`FORBIDDEN` in `xtask/src/guidance.rs`), each
  matched as a per-line substring. Two entries concern `--all-features`, one exact spelling of a
  clippy line and one of a nextest line, so `cargo nextest run -p xtask` and
  `cargo clippy --workspace -- -D warnings` pass; no rule requires `--all-features` on every cited
  `cargo` line. It reads `md`, `nix`, `yml`, `yaml`, `toml` and `sh` files plus `///` and `//!`
  comments under `crates/` and `dev/`; for the forbidden phrases the justfile, `xtask` and `//`
  comments are outside it, while the task-citation half also reads `just` and `cargo xtask`
  citations in every published `.rs` file, production regions only. Its own stated blind spot: a
  comment marker is not stripped, so a claim wrapping inside a `#` block is not found.
- **A citation that RESOLVES says nothing about the cited file's contents, and that is how four
  comments named `ci.yml` as holding things it never held** - a caller of the image smoke test, the
  command building the `shellcheck` list, the reason a floor of 100 is a floor. None of them was
  falsified by a change; they were false when written. `claims/remedies.rs` deliberately does not
  path-check a bare filename with no slash, because which of eight workflows a sentence meant would
  be a guess - and a path check would have passed anyway, since `ci.yml` exists. So the answer is
  the one #289 took for its printed remedies, applied to prose: **derive the file that holds the
  mechanism and compare it against what the sentence names.** `HOSTED` fails four ways, each
  measured by mutation - the wrong file named, the mechanism moved out of the tree, TWO files
  holding it (two copies to keep in step, and a sentence naming a list orients nobody), and nothing
  attributing it at all, which is the gate-over-silence direction its two siblings each got wrong
  first. **It is a REGISTERED attribution, and that is the limit:** a false pointer nobody has
  registered is invisible, exactly as an unregistered wording is invisible to `CONTRADICTED`. The
  general rule was costed in #289 and refused - a backticked file plus a backticked identifier in
  one sentence caught two of six, and missed the reachable one structurally, because a caller keeps
  the job NAME after the body moves. **The prose discipline that does generalise: name the anchor a
  reader can grep, not the file you believe holds it.**
- **A phrase rule cannot hold a sentence that was TRUE when it was written**, and that is the whole
  argument for the constant check. A published page said an adapter's `IMPERSONATION` was
  `NoPlaceForASubject` while the constant declared `PerSubjectCredential`; the sentence went false
  when a constant three commits away in another file changed, so no recorded wording could have
  forbidden it, and the API reference then republished the doc comment faithfully -
  **regeneration is not verification.** What holds it now RESOLVES rather than matches: for a
  sentence naming a constant by intra-doc link and a sibling variant of that constant's enum, the
  declaration is read out of the tree and the sentence has to name the variant it holds. **The
  instance was fixed by deleting the value from the prose, not by correcting it** - where a reader
  can be sent to the declaration, one copy beats two in step - so what keeps the check from passing
  over silence is a FLOOR: at least one doc comment in the tree must be read as stating a value
  correctly, or the verdict is about nothing. Measured when it landed: 6 resolvable pairs in the
  workspace, one of them stating a value, and one contradiction - the reported instance and no
  false positive. **What it does not reach:** a value the compiler resolves and a text scan does not
  (an alias, a `const fn`, a re-export), a description that gets the value wrong without naming a
  sibling variant, and a claim written across two sentences - the window is one sentence, because a
  window of the doc BLOCK reports `sutura-exec-bigquery`'s own module header, which states the value
  correctly and discusses the other variant fourteen lines down.
  **Doc comments are read directly now.** A doc comment used to reach the wording, task, recipe and
  path rules through its committed `docs/api/` page. No page is committed, so `guidance::DOC_COMMENTS`
  (`crates/*/src` and `dev/src`) feeds the `///` and `//!` lines of those files through
  `absences::prose` into `stale`, `CONTRADICTED`, `WITHDRAWN`, the task and recipe citations and the
  path citations. **`counts` and `hosts` do not read them**: a number or a host named in a doc comment
  is outside both. No wording, task, recipe or path rule treats a `//` line, a block comment or a
  string literal as a place a claim is made.
- **A `just` task cited in a printed Rust string is checked; a raw command line there is not.**
  The scope split is deliberate and was measured before it was taken. What judges a SENTENCE stays
  on prose files, because a rule table written in Rust holds the phrases it forbids and a scan over
  `.rs` would report the gate's own reasoning. What RESOLVES a citation - is this a recipe, is this
  a task - is answered against derived authorities and costs nothing on `.rs`, so `check-guidance`
  reads every published `.rs` file, production regions only, for a backtick span beginning `just `
  or `cargo xtask `. **Measured when it landed: 31 such citations in the workspace, and the check
  found one of them already broken on its first run** - `sutura-dev` printed `just dev-endpoint`
  while the recipe parser kept the `@` off a quiet header in the name, so the only authority for
  "is that a recipe" said no. That is the argument for it. What it does NOT hold: an interpolated
  task NAME, a citation with no backticks, a path, and the half that caught
  `github.com/telekom/sutura#243` in the first place - *an invocation span has to begin `just `*.
  That half stays a unit test in the module whose siblings establish the form, because this tree
  prints `nix run .#…` and shell fragments in backticks legitimately and the general rule would
  fire on correct advice. A citation rule widened past prose without a precision story becomes
  noise, and noise is how a gate gets disabled.
- **A derived number is only a control while a page still states it, and the count shape got that
  wrong.** Derive the value from the tree, then compare it against pages under a `mentioned_in`
  glob, and the check holds nothing when no page states the value. The count was in that state
  after the router rewrite carried the invariants table out of `AGENTS.md` and its `mentioned_in`
  list stayed behind. **A glob matching nothing was already a failure**; what is new is that a
  value no page states is a failure too, so the comparison cannot run over an empty set. Another
  silent-green mode is granularity: an entry counting FILES over a literal that can repeat inside
  one is right only by coincidence, which is why each entry declares files or occurrences rather
  than inheriting a default. A third is scope: an entry whose `mentioned_in` names one path rather
  than the shared doc/config glob only reads that file, so the exact registered wording restated
  anywhere else escapes it - measured as `check-guidance: ok` against a planted duplicate before
  the glob was widened. A fourth is the `stop_before` boundary a fixture-heavy file needs: it cuts
  text, not tokens, so a second occurrence of the same marker earlier in the file - inside a doc
  comment explaining the mechanism, say - truncates there instead. That one fails LOUD rather than
  silent, which is the design's own case for it: cutting to zero trips the zero-count floor and
  cutting mid-file trips the mismatch, so the wrong boundary is a red run, not a quiet one.
- **THE VERSION SHAPE WAS THAT SAME CHECK AND IS GONE, because it REQUIRED the copy it was
  guarding.** One pin, the compiler, compared against every page naming `rust-toolchain.toml`
  beside a version - so its vacuity arm demanded that some page state one, and for a while SIX
  pages named `rust-toolchain.toml` while not one carried a version, the success line saying
  `1 pin(s)` over a comparison with nothing in it. `versions` refuses a version written beside the name
  of anything this repo pins, wherever a comment or a page writes it, and a rule that refuses the
  copy cannot also require it. So the table went rather than widening, and the vacuity arm became a
  floor on the harvest: the check fails when it reads fewer names out of the manifests, or fewer
  comment lines out of the tree, than a working reader must - a name set that comes back empty
  refuses nothing and reads as a clean tree.
- **What that check does NOT reach, which is the half worth knowing before trusting a green run.**
  It keys on a pinned NAME next to the version, because over this tree a version-shaped token is
  usually not a version - an address, an RFC section, a timing, an API route - and refusing by
  shape reddens correct prose. So a version separated from its name by a clause escapes, and so
  does one with no name beside it at all. A bare `v<n>` is not read as a version either, and that
  is a MEASURED retreat rather than an oversight: a planted `the duckdb v1 route` was the one
  false positive the falsifier probes found, and dropping the shape cost a single refusal in the
  whole tree. What is exempt is exempt because something else already compares the copy, or
  because the version IS the content: `docs/crap.md`, where `check-crap` fails when the page stops
  naming the version `nix/crap.nix` pins and has its own test, and `docs/adr/**` plus `VENDOR.md`
  and the changelog, where a dated record and an upstream provenance are what the page is for.
  **A figure followed by a UNIT is not a version either** - `s`, `%`, `GB`, `core-hours` and the
  rest - because a measurement beside the name of the thing it was measured on is exactly the
  content this check protects, and no file holds a measurement. Measured, that retreat spares TWO
  lines in the whole tree, and both are inside `UNITS`' own doc comment - so it costs no refusal
  over any prose a person wrote. **A PRINTED FLOAT is not one either, and that retreat was a
  measured false positive of the check as it merged:** a round-trip artefact has no unit for the
  rule above to spare it by, and the token reader strips a possessive, so the name of the engine
  is adjacent in ordinary prose - *rather than duckdb's 0.30000000000000004* was refused as a
  version of a thing that has never had one. It is keyed on a field WIDER than an `f64` carries
  significant digits, because such a decimal was printed rather than chosen; the widest field any
  version in this workspace's lock carries is five digits. **A SHORT decimal beside a pinned name
  is still refused and that is deliberate** - a rendered `0.3` and a version `0.3` are the same
  bytes, no text rule separates them, and the remedy is a word between the two or a unit after the
  figure. Both halves are pinned by a test, so widening either one is a red rather than a hole.
  **And the harvest reaches NAMES, not every spelling of a pinned thing:** it reads
  dependency keys, flake inputs, `apps.<name>`, pixi dependency tables, compose image names and
  the `nix/` module basenames, so **a tool named only as a nix CHECK is outside all six** -
  `checks.nextest` is not `apps.nextest`, and nine transcriptions of nextest's version survived
  the branch's first sweep until they were removed by hand. **So the gate is a ratchet, not a
  proof that no copy is left**, and a green run means no copy the harvest can SEE.
  **One uncompared claim has FOUR carriers, and only the first is refusable by a text scan:**
  the version itself, the qualifier *the pinned X*, the TENSE - `reads` asserts a standing
  property where the measurement was one observation - and *at the resolved version*. Each
  says *this is true of what is pinned now* and nothing compares any of them, so removing
  only the digits moves the claim rather than settling it. Keep a currency claim in any of
  the four shapes only where a measurement was taken against what is pinned NOW; otherwise
  state what was observed, and date it.
  **The trailing tag on a SHA-pinned action is out of scope by OWNER DECISION - dependabot
  maintains its own tags - and nobody here reproduced what dependabot writes.** It is implemented
  structurally, by a `#` breaking adjacency rather than by a list of those lines, so the exclusion
  is broader than the ruling: a version whose neighbouring token is ENTIRELY punctuation is
  spared, dependabot's or not. Punctuation ATTACHED to a name spares nothing, because the token
  reader strips it off the name too - a COMMA between a pinned name and a version leaves it
  refused, and only a neighbour that reduces to nothing (a table pipe, a `#`) breaks adjacency.
- **The gate that fails a false claim carried one, and the reason generalises.** Its scope is prose
  files, so it never read its own source: the *remedy* a claim prints - the sentence handed to a
  reader as the correction - said a transport surface was absent for as long as it took a person to
  notice, invisible to every gate in the repository including itself. Three properties of a remedy
  are mechanical now: it may not repeat a wording any live claim forbids, every repo path it cites
  must resolve, and every task it cites must exist. **The sentence itself still is not** - a remedy
  is prose and nothing derives it, so a wording nobody has registered is held by review. The
  transferable part: when a mechanism's own data is prose, ask what reads THAT, and expect the
  answer to be nothing.
