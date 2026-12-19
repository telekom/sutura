# Gates that read text, and paths that collide

`check-workflows`, lexing a language, counted claims and `check-worktree-state`. Routed from `SKILL.md`.

- **A gate that names ONE input reports over the set that input used to be, and a line cap is what
  splits it.** `check-workflows` refused a literal release build by reading
  `.github/workflows/ci.yml` by name; the unexemptable cap then moved a job into `cross-link.yml`,
  and the refusal covered one file of the six ordinary CI runs. The SAME blind spot ran through the
  other half of that gate: it classified the jobs of workflows whose own `on:` block gates a merge,
  and a called workflow's `on:` is `workflow_call`, so four legs were classified by nothing while
  the verdict read *every gating job classified*. **The fix is a walk, not a second name** -
  `xtask/src/workflows/reach.rs` follows the local `uses:` graph and fails closed on a call it
  cannot open. Two things it deliberately does not reach, both stated at the code: a step that moved
  into `nix/*.sh` (a shared script is reached by a `just` task and by the release path too, so
  *ordinary CI* is not its venue), and a `uses:` behind a YAML anchor.
  **And removing a name from one side leaves it on the other:** the same commit derived the CALL
  side and still rooted the walk at `ci.yml`, so `docs.yml` and `security-audit.yml` - both
  `pull_request`-triggered, neither called by anything - stayed outside it. Caught in review, by
  planting the release build one file over. **A verdict that names no set cannot be told from one
  over a smaller set**, which is why that green line now prints the files it walked.
- **Two readers over one text - and the classes they must NOT share are the whole design.** The
  floor against a key reader going blind is a second, position-blind predicate over the same lines:
  it is what catches a key matched at the head of a trimmed line missing `- uses:` in a sequence or
  a `{ uses: ... }` flow mapping. But run both over the same EXAMINED lines and the block-scalar
  boundary becomes a shape one mistake blinds both to - a `uses:` inside a `run: |` body must be a
  floor for neither, or a correct workflow is refused. So that one class needs fixtures, and here is
  the part that was learned the expensive way: **it needs one per DIRECTION.** The boundary had a
  fixture for the correctly-bounded side only, while the scalar was recorded at the *dash's* column
  rather than the *key's* - so `- if: >` followed by a sibling `uses:` lost its edge silently, at
  exit 0, with the workflow linters green over it because the YAML is valid and GitHub runs the
  step. A fixture over one direction of a two-directional boundary is not the assertion its header
  claims for it. **A second reader is a floor only where the two can disagree**, and saying which
  class is which is the transferable part.
- **A gate that scans a language must lex it, and the failure mode is INVENTING as well as losing.**
  `check-workflows` counted `{` and `}` over `flake.nix`'s raw text to answer "which checks exist".
  Three shapes broke it at once, and two of them were in the tree for months: a brace inside a `#`
  comment (comments were skipped for names and counted for depth, so one sentence quoting the
  block's own header shifted every line below it), a brace inside an indented `''...''` string (a
  tier's body is shell, so `port=` and `realm=` were reported as declared checks), and a `let`
  binding inside a check's value (`let` opens no brace, so seven bindings read as outputs). The
  invented half is the worse one: a caller cannot tell a fabricated name from a real one, and the
  report came out as eighteen workflow references to outputs "that do not exist" rather than as a
  broken parse. **`check-newtype-leaks` had this right first** - it blanks comments and string
  interiors before matching, and says so, because three doc comments in the tree state *there is
  deliberately no `Deref`*. So the pattern to copy is that one. Two rules fell out: blank the
  non-code half before counting anything, and make an unclosed block an ERROR rather than an answer.
- **`nix eval` is the authority for a flake's outputs and cannot be the mechanism here.** Weighed
  and rejected once, so it does not need weighing again: `check-workflows` runs inside
  `checks.hygiene`, a derivation with no nix and no network, and evaluating `checks` needs the
  flake's inputs. The authority is unreachable exactly where the check runs.
- **A count in prose is only as good as the command beside it.** An anchored
  `grep -c '^#\[test\]$'` answers zero for tests in an indented inline `mod tests`. One figure in
  this repo was wrong six times. Write the command and the date, or delete the number.
- **A READOUT under a comment claiming it is an assertion, which is the cheapest version of this
  whole class.** Both of the cross link check's steps ended in `file <path>`, and the older one
  said so: *"Proves the arch, not just the exit code."* It proves neither. Measured: `file` on a
  path that does not exist prints ``cannot open`` and **exits 0**, and nothing compared its answer
  to the triple - so a renamed or missing executable was green, and the feature-probe step reads
  that name out of a manifest. `nix/assert-linked.sh` asserts the two things the sentence claimed
  and names the one it still does not (the libc half, unmeasured, so a musl target linked
  dynamically passes). **The transferable question:** for every command a step runs for its side
  effect, ask what its EXIT CODE is a function of. `file`, `echo`, `grep -c` and any `| head` answer zero on
  inputs a reader would call a failure.
- **Replacing a `contains` with "a real lexer" means picking the reader by the file's COMMENT
  SYNTAX, and the obvious one is Rust-only.** `serde_parse::scan::code_lines` was named twice as the
  fix for a `contains`-based wiring test - it is a real lexer, of **Rust**: `//`, `/* */`, char
  literals, multi-line string interiors blanked and single-line ones kept. Measured on the two lines
  the test had to reject (2026-09-05): `#  run: nix run .#default-feature-tests` and
  `# cargo run -q -p xtask -- check-default-feature-tests` both survive it **verbatim**, so a fix
  built on it keeps the false green it was chosen to close. For `#`-commented files three readers
  exist already: `workflows::collect` for workflow YAML (`a_comment_is_not_a_reference` holds it
  to skipping a `#` line), `tasks::recipe_body` for a justfile recipe, `warm_start::live_lines`
  for nix.
  **And the limit every one of them shares, `code_lines` included:** they are comment-stripped LINE
  scans, so a needle inside a single-line string on a line that IS live is still a live anchor. What
  they buy is that a commented-OUT line is not one - which is the whole property a wiring assertion
  needs, and nothing more.

**A PATH WITH NO KEY IN IT IS ONE PATH FOR EVERY CHECKOUT ON THE MACHINE, and the failure is a
confident wrong verdict rather than an error.** `telekom/sutura#405` collected six collisions
measured in one day; the transferable part is the shape of the argument that hid the live one.
`sutura-conformance` renamed its corpus onto `<temp_dir>/sutura-conformance/<table>.csv` and the
comment beside it said *the bytes are identical either side of the rename* - **true per tree, false
per machine**. Reproduced 2026-09-07 with two worktrees, each running its own `on_disk`, one row
differing by one cent: the `DuckDB` binding failed two cases as CONTENT faults naming this
repository's own corpus, while the run that overwrote the file was green. The window is wide because
`attach_csv` builds a VIEW over `read_csv_auto`, so the bytes are read at QUERY time and the view
holds only the path.

Three things worth carrying:

- **The default is under the worktree, not keyed under a shared root.** `Scope::state_dir()` needs no
  key because the tree IS the key. `Scope::scratch(purpose)` exists for one reason - a unix socket
  path caps around 100 bytes, so a server cannot sit under a deep worktree - and it is a NAME rather
  than an allocation, the same asymmetry `dev/src/scope.rs` argues for naming over ports.
- **The first segment below the root is the question.** That corpus DID carry the process id, in the
  staged file it renamed away from, so a rule asking *is a key anywhere near this* would have passed
  the very defect it was written for. `cargo xtask check-worktree-state` reads the first `.join`
  argument and nothing deeper.
- **AN ANCHOR IS STRICTLY STRONGER THAN A COUNT FLOOR, and the ORDER of two refusals decides
  whether a gate refuses for its own reason.** Both of `check-worktree-state`'s conservation laws
  take their numbers from one scope predicate, so a predicate that stops matching leaves them
  agreeing over a subset with every floor satisfied - which is why the gate anchors named subjects,
  one per arm, instead: an unreachable subject refuses whether or not anybody reads a number. The
  trap is what came next. Written as a refusal inside the witness's constructor, the anchor made the
  gate's verdict over the falsifier tree - where no anchor can exist - come from a MISSING INPUT
  rather than from its own rule, measured - exactly the case `registry::Falsifier`'s per-gate seed
  now exists to rule out. So a violation is reported AHEAD of a missed anchor, through an exhaustive `Decision` a test can
  read. **A fail-closed precondition placed ahead of the rule turns a rule-refusal into an
  input-refusal, and nothing but reading the verdict will tell you.**
- **A NEEDLE HAS TO BE CODE, and the two words the gate's own remedy printed were the ones that
  defeated it.** `check-worktree-state` matched its key spellings as substrings of the raw path
  expression, so `temp_dir().join("sutura-scratch")` passed - the word was in the BASENAME, not in a
  derivation - and so did `"shared-digest-cache"` and `"my-tempdir"`: three written, machine-shared
  paths at exit 0. `scratch` and `state_dir` are exactly what its `explain()` tells a developer to
  use, so following the printed remedy produced a path it then accepted. **And the planted fixture
  could not see it**, because the basename it used (`"sutura-planted-fixture"`) contained no needle -
  a fixture that cannot express the shape it covers is the recurring failure here. The blanking is
  language-scoped (`"$( .. )"` in shell still executes) and keeps `{..}` placeholders, which are
  code: dropping those would redden `format!("sutura-{digest}")`.
- **A `/tmp/` literal cannot be judged from a line, and the measurement is why the gate does not
  try.** Every rooted literal in this workspace is a fixture value that never reaches a filesystem
  - `cargo xtask check-worktree-state` prints the count, so no figure is copied here;
  a rule reddening them would redden correct work, so the gate reads the STATEMENT for a filesystem
  mutation and answers `Unwritten` where there is none. What that does not reach is a mutation
  laundered into a helper - stated at the variant rather than left to be found.
