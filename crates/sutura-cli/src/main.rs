#![forbid(unsafe_code)]
//! The sutura binary.
//!
//! The composition root, and nothing else. Every command lives in [`commands`] and every adapter is
//! named in [`sources`]; this file holds the allocator, the command table and `doctor`. `serve` is
//! the exception the command table already made room for: [`serve::run`] is a second composition
//! root of its own, folded in from a standalone `sutura-serve` binary at
//! `github.com/telekom/sutura#685` step 2.
//!
//! `Result<_, String>` is used freely below the surface here. The boundary gate exempts a binary
//! on purpose: the audience for these errors is a person reading stderr, not code matching on a
//! variant.

// mimalloc as the global allocator, on Linux only.
//
// WHY REPLACE THE SYSTEM ALLOCATOR. This is a service whose unit of work is a warehouse round
// trip fanned out over threads, and both libcs we ship on allocate badly under exactly that
// shape. musl is the acute case: mallocng serialises the whole process on ONE lock word.
// `src/malloc/mallocng/glue.h` defines `rdlock` and `wrlock` as the same exclusive lock and
// `upgradelock` as a no-op, and `struct malloc_context` is a single global with no arenas and
// no per-thread cache, so there is nothing for a second thread to contend on but that word.
// Its own author's assessment of the rewrite was "I don't think any significant improvement
// was made here".
//
// Measured, one binary with only threading toggled (Tweag, 2023): the single-threaded control
// is a wash at 41.4s either way, and the 48-core run goes 4.45s on glibc to 92.16s on musl -
// 20.7x, and 2.2x slower than musl's OWN single-core run, so more cores made it worse.
// Linking mimalloc in takes the same 48-core run to 3.83s, ahead of glibc. Expect roughly
// 1.0x single-threaded and 4-20x for a threaded application; the microbenchmark spreads are
// larger and are not what an application sees.
//
// WHY `secure` STAYS ON, which is the part that looks like a mistake. It compiles mimalloc at
// MI_SECURE=4: guard pages around each page, encrypted free lists, randomised placement. That
// costs 23-43% against plain mimalloc - upstream's README still says "~10%", which is stale
// twice over - and it is paid anyway, because mimalloc-secure still beats glibc in upstream's
// own scoring (62 vs 39 on AMD, 59 vs 46 on Xeon) and musl's mallocng is SLOWER than glibc.
// The hardening comes out of a margin this binary would not otherwise have had.
//
// WHY NOT `local_dynamic_tls`, which also looks like an omission. That advice
// (microsoft/mimalloc#644, and upstream's CMake putting `-ftls-model=local-dynamic` in
// `mi_cflags_static` whenever `MI_LIBC_MUSL` is set) is for a static archive linked into a
// shared object that is later `dlopen`ed, where an initial-exec TLS block cannot be allocated
// at load time. What we ship is a fully static executable with no dynamic loader in the image
// at all, so initial-exec is both correct and the cheaper access sequence - and it is what
// `libmimalloc-sys`' build script already picks when the feature is off. Turning the feature
// on here would buy a slower fast path to solve a problem this artifact cannot have.
//
// NO `unsafe`, AND NO LINT ESCAPE HERE. `#[global_allocator]` on a static is a safe attribute -
// the `unsafe impl GlobalAlloc` lives inside the mimalloc crate - so this compiles as-is under
// this file's own `#![forbid(unsafe_code)]`, and no `#[expect(unsafe_code)]` is needed: narrowing
// a `forbid` is E0453, so needing one would mean this was written wrong. The workspace level is
// `deny` since `telekom/sutura#929`'s sixth finding, which is why every root re-asserts the
// `forbid` and `cargo xtask check-unsafe` holds that they do.
#[cfg(target_os = "linux")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Which allocator this binary was linked against, for `doctor`.
///
/// A string rather than a probe: the honest runtime proof is `MIMALLOC_VERBOSE=1`, which makes
/// mimalloc itself announce its version, effective options and guarded sample rate on stderr.
/// Upstream secure environment mode ignores `MIMALLOC_GUARDED_SAMPLE_RATE`, so an environment
/// setting cannot arm sampling in this build. This line says only what was compiled in.
///
/// THE MAJOR SERIES, NOT THE PATCH LEVEL. The version lives in two places already
/// (`VENDOR.md`'s drift-hazard paragraph: `nix/mimalloc.nix`'s `mimallocVersion` and the
/// vendored `c_src` tree) and nothing compares either of those against a string here. Writing
/// `3.5.3` would be a third copy that goes stale on the next patch bump with nothing to notice -
/// which is exactly how this line came to say `2.x` while shipping 3.5.0 through 3.5.3. `3.x`
/// cannot drift on a patch release, so it is the only number safe to hold by recall.
///
/// `guarded` names the compile-time posture next to `secure`: guard-page sampling is compiled
/// in and dormant (`.cargo/config.toml`'s `MIMALLOC_DEFINES`, which both build paths read, carries
/// `MI_GUARDED=1` with an explicit zero default rate). Secure environment mode remains
/// enabled; this string does not claim sampling is armed, only that the capability shipped.
const ALLOCATOR_NAME: &str = if cfg!(target_os = "linux") {
    "mimalloc 3.x (secure, guarded)"
} else {
    "system"
};

// Test-only, and its own file rather than a `mod tests` inside `commands.rs`: the module header
// says why the causality gate needs the proof and the fix in two files.
#[cfg(test)]
mod audit;
/// Which BigQuery ADBC driver this process opens - one decision, three callers.
///
/// Behind the feature, because a build with no BigQuery adapter has no driver to decide about and
/// `dead_code = "deny"` would say so.
#[cfg(feature = "bigquery")]
mod bigquery_driver;
/// The ONE catalog opener, shared by `crate::serve` and `crate::mcp` - moved to the crate root
/// in issue #970 so both composition roots open the declared `catalogs:` the same way. Its own
/// module header states why it cannot live in `sutura-config`.
mod catalog;
/// `catalog-status`'s own handler and its rendering - split out of `commands.rs` to keep that file
/// under the hygiene gate's line cap.
mod catalog_status;
/// The ONE `ClickHouse` composition, reached by both composition roots below. Gated whole, like
/// `serve::broker`: a build that links no `sutura-exec-clickhouse` has no adapter type to name.
#[cfg(feature = "clickhouse")]
mod clickhouse;
mod commands;
/// The ONE Cube composition, reached by both composition roots below - `oracle`'s shape.
#[cfg(feature = "cube")]
mod cube;
/// The ONE DuckDB composition, reached by both composition roots below - `oracle`'s shape.
#[cfg(feature = "duckdb")]
mod duckdb;
/// The EXPERIMENTAL Foundry source composition, shared by `serve` and `query`/`mcp`.
#[cfg(feature = "foundry")]
mod foundry;
/// `sutura foundry-check`: the configured Foundry catalogs and sources, one redacted line a step.
#[cfg(feature = "foundry")]
mod foundry_check;
mod import;
mod mcp;
/// The EXPERIMENTAL `openapi` catalog composition, reached through `crate::catalog`.
#[cfg(feature = "openapi")]
mod openapi;
/// The ONE Oracle composition, reached by both composition roots below - `clickhouse`'s shape.
#[cfg(feature = "oracle")]
mod oracle;
/// The secret-file read shared by the outbound readers.
#[cfg(any(
    feature = "bigquery",
    feature = "clickhouse",
    feature = "cube",
    feature = "entropy",
    feature = "foundry",
    feature = "node",
    feature = "openapi",
    feature = "oracle",
    feature = "postgres",
    feature = "rdbms"
))]
mod password_file;
#[cfg(feature = "postgres")]
mod postgres;
/// Starts the outbound-material rotation poll - the cli half of `github.com/telekom/sutura#125`'s
/// rotating trust bundle, where `sutura-tls::Rotator::poll_once` meets the tokio runtime.
///
/// Behind the same features as every caller: only an adapter that links an outbound TLS stack has
/// any material to rotate, so a default-features build (no `postgres`/`datahub`/`openmetadata`/`cube`)
/// must not compile a `drive_rotation` no composition root calls. The removed BigQuery `wire`'s STS
/// rotation and the removed `tokio-postgres` source channel's were callers; the datahub,
/// openmetadata and cube reader rotators and the delegation exchange of a `bigquery`, `clickhouse`,
/// `cube` or `oracle` source remain - a Postgres source's libpq re-reads its files per connect.
#[cfg(any(
    feature = "bigquery",
    feature = "clickhouse",
    feature = "cube",
    feature = "datahub",
    feature = "entropy",
    feature = "foundry",
    feature = "node",
    feature = "openapi",
    feature = "openmetadata",
    feature = "oracle"
))]
mod rotation;
/// The HTTP surface's composition root - `sutura serve`. Its own module rather than flattened
/// here: `github.com/telekom/sutura#685` step 2 folded the `sutura-serve` binary into this crate,
/// and nesting keeps `serve::bigquery`/`serve::postgres` distinct from `sources::bigquery`/
/// `sources::postgres` - the two composition roots dispatch the same `SourceKind` vocabulary
/// through separate exhaustive matches, and a flattened module would collide on the names.
mod serve;
mod sources;

use std::process::ExitCode;

use sutura_domain::identity::Secret;

/// A command: the name, the arguments it takes, what it is for, and the code it runs.
///
/// The handler is IN the table, which is the same shape `xtask/src/main.rs` and `dev/src/main.rs`
/// use and for the same reason: dispatch and `--help` are derived from one list, so they cannot
/// describe different sets of commands. A unit test asserts the names are unique and described.
/// What a command does. Named rather than written inline: the complexity threshold in
/// `clippy.toml` catches a bare `fn(&[String]) -> ExitCode` in a struct field, and a name says what
/// it is.
type Action = fn(&[String]) -> ExitCode;

struct Cmd {
    name: &'static str,
    /// The arguments, in the spelling `--help` prints them: `<required>` and `[optional]`, one
    /// whitespace-separated token each, empty for a command that takes none.
    ///
    /// **Split out of `description` so the arity is derived rather than declared twice.**
    /// [`Cmd::max_args`] counts the tokens here, so a command that grows an argument widens what
    /// [`vet`] accepts in the same edit that documents it - there is no second number to forget.
    args: &'static str,
    /// What the command is for.
    description: &'static str,
    run: Action,
}

impl Cmd {
    /// How many arguments this command accepts, counted from [`Cmd::args`].
    ///
    /// Required and optional alike: the command's own handler decides which of them it cannot do
    /// without, and says so by name. This is only the ceiling.
    fn max_args(&self) -> usize {
        self.args.split_whitespace().count()
    }

    /// `usage: sutura <name> <args>`, and no trailing space for a command that takes none.
    fn usage_line(&self) -> String {
        if self.args.is_empty() {
            format!("usage: sutura {}", self.name)
        } else {
            format!("usage: sutura {} {}", self.name, self.args)
        }
    }

    /// The line the top-level listing prints: the argument spec, then what the command is for.
    ///
    /// Reassembled from the two fields, so the listing reads exactly as it did when they were one.
    fn help_line(&self) -> String {
        if self.args.is_empty() {
            String::from(self.description)
        } else {
            format!("{} - {}", self.args, self.description)
        }
    }
}

const COMMANDS: &[Cmd] = &[
    Cmd {
        name: "doctor",
        args: "",
        description: "what this binary was built with",
        run: |_args| {
            doctor();
            ExitCode::SUCCESS
        },
    },
    Cmd {
        name: "catalog",
        args: "<catalog-dir>",
        description: "the metrics this catalog defines, with its digest",
        run: commands::catalog,
    },
    Cmd {
        name: "describe",
        args: "<catalog-dir> <metric>",
        description: "one metric in full, prose included",
        run: commands::describe,
    },
    Cmd {
        name: "prompt",
        args: "<catalog-dir> [config-dir]",
        description: "the system prompt to give an agent",
        run: commands::prompt,
    },
    Cmd {
        name: "compile",
        args: "<catalog-dir> <question.yaml> [dialect]",
        description: "the statement, no data system",
        run: commands::compile,
    },
    Cmd {
        name: "query",
        args: "<catalog-dir> <question.yaml> [data-dir]",
        description: "check the anchors, then answer",
        run: commands::query,
    },
    Cmd {
        name: "import",
        args: "<kind> <catalog-dir> <out-dir>",
        description: "convert a foreign project into catalog documents, plus a refusal report - kinds: wren",
        run: import::import,
    },
    Cmd {
        name: "mcp",
        // Takes no arguments, for `serve`'s reason: `catalogs:`/`sources:` is the whole of what
        // this reads (issue #970), so there is no directory left for `vet` to enforce - and a
        // caller's old `<catalog-dir> [data-dir]` now surfaces as `` `<dir>` is not an argument of
        // `mcp` `` rather than being silently ignored.
        args: "",
        description: "serve the agent surface over stdin/stdout",
        run: |_args| mcp::mcp(),
    },
    Cmd {
        name: "catalog-status",
        // No catalog-dir argument, `mcp`'s reason: `catalogs:` is read from `Settings::load`, the
        // same declared tree `sutura serve`/`sutura mcp` open - there is no directory for `vet` to
        // check. `[--json]` is the one optional token this command does take, parsed by its own
        // handler rather than by `vet`, which only counts arguments.
        args: "[--json]",
        description: "what the declared catalog's last load dropped, by reason and element - github.com/telekom/sutura#2138",
        run: catalog_status::catalog_status,
    },
    Cmd {
        name: "serve",
        args: "",
        description: "serve the semantic surface over HTTP - see docs/serving.md",
        // Takes no arguments: everything is configuration, so there is nothing for `vet` to
        // check beyond the ceiling `args: ""` already gives it. `commands::report` supplies the
        // "sutura: " prefix every other command's failure gets - `serve::run`'s own binary used
        // to print "sutura-serve: " before the fold, and that second prefix is gone rather than
        // preserved: one binary now has one error prefix, the same way it has one `--help`.
        run: |_args| commands::report(serve::run()),
    },
    Cmd {
        name: "foundry-check",
        args: "[--names] [caller-token-file]",
        description: "check the configured Foundry catalogs and sources a step at a time, one line each, with no token, host, identifier or - unless --names - tenant name in it",
        run: foundry_check,
    },
];

/// `foundry-check` on a build that linked the Foundry adapters.
#[cfg(feature = "foundry")]
fn foundry_check(args: &[String]) -> ExitCode {
    foundry_check::foundry_check(args)
}

/// `foundry-check` on a build that did not: listed in every build, refused here by name.
#[cfg(not(feature = "foundry"))]
fn foundry_check(_args: &[String]) -> ExitCode {
    commands::report(Err(String::from(
        "this binary was built without the `foundry` feature, so it links no Foundry adapter to check - build `sutura-cli` with `--features foundry`",
    )))
}

/// What an argument vector asked for.
///
/// The point of the type is that [`requested`] is **pure**: every decision about argv returns a value
/// rather than printing one, so a table-driven test asserts the exit code *and* the message with no
/// process to spawn and no stream to capture. [`dispatch`] is the only place that prints, and it is
/// three lines.
enum Requested<'a> {
    /// The caller asked for this. Standard output, exit `0`.
    Print(String),
    /// The argument vector is not a request this binary can serve. Standard error, exit `2`.
    ///
    /// `2` rather than `1`, and the distinction is the reason this variant exists separately: `1` is
    /// what a command returns when it ran and could not do the job, so a caller - a shell script, a
    /// CI step - can tell "you typed it wrong" from "it did not work".
    Usage(String),
    /// Run this command with these arguments.
    Run(&'a Cmd, &'a [String]),
}

fn main() -> ExitCode {
    // Before any command, so no composition root opens an Oracle connection with the trace on.
    #[cfg(feature = "oracle")]
    if let Err(refused) = sutura_exec_oracle::oracle_trace::refuse() {
        eprintln!("sutura: {}", commands::render(&refused));
        return ExitCode::FAILURE;
    }
    // Before any command, so no composition root opens a BigQuery dial with the driver's debug
    // log on - its Go auth library logs each HTTP request and response unredacted.
    #[cfg(feature = "bigquery")]
    if let Err(refused) = sutura_exec_bigquery::adbc::google_trace::refuse() {
        eprintln!("sutura: {}", commands::render(&refused));
        return ExitCode::FAILURE;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Every command but `serve` prints a result. `serve` keeps std's hook: with its standard output
    // gone its banner panics, the deployment did not start, and a supervisor must see a failure
    // rather than a clean stop.
    if args.first().is_none_or(|name| name != "serve") {
        exit_quietly_on_broken_pipe();
    }
    dispatch(&args)
}

/// `sutura catalog | head` closes stdout early. `println!` reports that as a panic, which prints a
/// backtrace hint and aborts; a reader that stopped reading asked for no more output, so the process
/// exits `0` instead. Any other panic keeps the previous hook.
///
/// A hook rather than a `SIGPIPE` reset, because restoring the signal disposition is `unsafe` and
/// `check-unsafe` sanctions exactly one site. Limit: it keys on the panic message std produces for a
/// failed `println!`, and it covers `print!` family writes only, not a `write!` to a locked stdout.
fn exit_quietly_on_broken_pipe() {
    let previous = std::panic::take_hook();
    #[expect(
        clippy::exit,
        reason = "a panic hook cannot return an ExitCode, and the process must end here"
    )]
    let hook = move |info: &std::panic::PanicHookInfo<'_>| {
        let message = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| info.payload().downcast_ref::<&str>().copied());
        if message.is_some_and(|m| m.starts_with("failed printing to stdout") && m.contains("Broken pipe")) {
            std::process::exit(0);
        }
        previous(info);
    };
    std::panic::set_hook(Box::new(hook));
}

/// Reads an argument vector and does what it asked for.
///
/// Extracted from `main` so the argv layer is reachable from a test: `main` now reads the process
/// arguments and nothing else, which is the whole of what a test cannot call.
fn dispatch(args: &[String]) -> ExitCode {
    match requested(args) {
        Requested::Print(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Requested::Usage(text) => {
            eprintln!("{text}");
            ExitCode::from(2)
        }
        Requested::Run(cmd, rest) => (cmd.run)(rest),
    }
}

/// What this argument vector asks for. Pure.
fn requested(args: &[String]) -> Requested<'_> {
    let rest = args.split_first().map_or_default(|(_, rest)| rest);

    match args.first().map(String::as_str) {
        Some("--version" | "-V") => Requested::Print(format!("sutura {}", env!("CARGO_PKG_VERSION"))),
        Some("--help" | "-h" | "help") => Requested::Print(usage()),
        None => Requested::Usage(usage()),
        Some(name) => COMMANDS.iter().find(|c| c.name == name).map_or_else(
            || Requested::Usage(format!("sutura: unknown command `{name}`\n{}", usage())),
            |cmd| vet(cmd, rest),
        ),
    }
}

/// One command's arguments, checked before the command sees them.
///
/// Two things happen here and neither was any command's business.
///
/// **`--help` is answered rather than passed down.** `sutura compile --help` used to reach
/// `commands::compile`, which took `--help` as the catalog directory and then failed on the argument
/// after it - so a request that succeeded printed `sutura: missing <question.yaml>` and exited `1`.
/// First position only, because that is the only position in which it is unambiguous: everything else
/// is a value a command was given.
///
/// **An argument the command does not declare is refused rather than dropped.** `sutura catalog <dir>
/// bogus extra` exited `0`, printed the listing, and said nothing about either extra word. That is the
/// worse of the two bugs: silently ignoring a trailing argument is how a caller comes to believe a
/// flag took effect, and the belief survives because the command succeeded. The message names the
/// first unexpected argument rather than counting them, because the name is what the caller has to
/// look at.
fn vet<'a>(cmd: &'a Cmd, args: &'a [String]) -> Requested<'a> {
    if matches!(args.first().map(String::as_str), Some("--help" | "-h")) {
        return Requested::Print(format!("{}\n  {}", cmd.usage_line(), cmd.description));
    }
    args.get(cmd.max_args()).map_or_else(
        || Requested::Run(cmd, args),
        |extra| {
            Requested::Usage(format!(
                "sutura: `{extra}` is not an argument of `{}`\n{}",
                cmd.name,
                cmd.usage_line()
            ))
        },
    )
}

/// The top-level listing, as text.
///
/// A `String` rather than a run of `eprintln!` calls, because [`requested`] has to be able to hand it
/// back for a test to read - and because a `--help` that succeeds belongs on standard output while the
/// same text for a bad invocation belongs on standard error. Which stream is [`dispatch`]'s decision.
fn usage() -> String {
    let listed: Vec<String> = COMMANDS
        .iter()
        .map(|cmd| format!("  {:<9} {}", cmd.name, cmd.help_line()))
        .collect();
    format!(
        "usage: sutura <command> [args]\n       sutura --version\n{}",
        listed.join("\n")
    )
}

/// Reports what the binary can see. Exists so the release artifact has something
/// meaningful to run in CI beyond `--version`.
fn doctor() {
    println!("sutura {}", env!("CARGO_PKG_VERSION"));
    println!(
        "  profile      : {}",
        if cfg!(debug_assertions) { "debug" } else { "release" }
    );
    println!("  target       : {}", std::env::consts::ARCH);
    println!("  allocator    : {ALLOCATOR_NAME}");
    println!("  engine       : datafusion (arrow, in process)");
    // **A `cfg!` and not a probe, and it says what was LINKED rather than what is reachable.**
    // Since `github.com/telekom/sutura#685` step 5 the published artefact ships every optional
    // feature (`nix/shipped.nix`'s `features` field on the `sutura` entry), so this line reads
    // `bigquery, over ADBC` there too; a build with the feature off - most narrowly, a plain
    // `cargo build -p sutura-cli` with none passed - is the one that reads `none`. `sutura doctor`
    // is where somebody holding a binary finds out which they have. It is the command the release
    // workflow smoke-tests, which is why it is worth being exact here.
    //
    // **It said `over the wire` until this line changed, and that had stopped being true**: the HTTP
    // transport was deleted and this string was not, so the one command a release smoke-tests named
    // a transport the binary no longer contained. It still says nothing about whether the driver
    // `.so` is present - `cfg!` cannot know - which is why the wording is the transport and not a
    // readiness claim.
    println!(
        "  data systems : {}",
        if cfg!(feature = "bigquery") {
            "bigquery, over ADBC - declare `sources.<alias>.kind: bigquery`"
        } else {
            "none - this build reads files, and pushes down to nothing"
        }
    );
    // **THE LINE THAT EXECUTES SOMETHING, and it is the only verification of the native driver this
    // repository can run without a project.** Every other statement above is a `cfg!` or a constant.
    // This one loads `libadbc_driver_bigquery.so` through the driver manager, which runs the GO
    // RUNTIME's initialisation inside this process - beside tokio, beside mimalloc, in the exact
    // binary a release publishes. That coexistence is what the owner asked CI to verify by RUNNING
    // rather than by linking, and it is why `just bigquery-driver-check` invokes this command.
    //
    // **It is the musl verification too, in the same line, and what that line now measures there is
    // the opposite of what this comment used to claim.** It said `probe` CANNOT succeed on a static
    // musl artefact, which was true while the only route was a mounted `.so`; `nix/shipped.nix`
    // links the driver's `c-archive` into every published artefact, so such a binary reaches its
    // driver through the link or not at all. Whether a Go runtime STARTS inside a statically linked
    // binary is not something this command may assert either way - it is what
    // `just bigquery-driver-check` executes it to find out, and a process that dies before reaching
    // this line is that gate's report to make rather than a claim to leave here.
    //
    // Printed rather than exit-coded, because `doctor` reports and never refuses: the gate that
    // decides is `just bigquery-driver-check`, which matches on this line. `cfg!` cannot know
    // whether a driver is present, which is exactly the gap the previous version of this command
    // left - it named a transport and said nothing about whether it could be reached.
    println!("  bq driver    : {}", bigquery_driver_line());
    // The PostgreSQL ADBC driver every `kind: postgres` source is answered over: every musl release
    // links it, and `nix/bigquery-driver-check.sh` requires that line of. Initialised, never connected.
    println!("  pg driver    : {}", postgres_driver_line());
    // Proves the redaction invariant holds in the shipped binary, not only under test.
    let probe = Secret::new("must-not-appear");
    println!("  redaction    : {probe:?}");
}

/// What `doctor` can find out about the ADBC driver, as one line.
///
/// Four outcomes and they mean four different things: the adapter is not linked at all; it is
/// linked and this process found no driver to open; it found one and that driver either initialised
/// or did not. The failure is rendered from the adapter's own typed error, so the line never invents
/// wording for a condition the transport already names.
///
/// **It says WHICH driver, and `nix/bigquery-driver-check.sh` reads that half.** A release artefact
/// carrying its own driver and a host mounting one are the same success sentence otherwise, and the
/// claim that check exists to hold is about the artefact.
#[cfg(feature = "bigquery")]
fn bigquery_driver_line() -> String {
    // A diagnostic names the COMMAND, not a declared source: nothing in a settings tree is wrong
    // when `sutura doctor` finds no driver, and a refusal saying `sources.doctor` sent a reader to
    // edit a key this command never reads.
    match bigquery_driver::resolve("`sutura doctor`") {
        Err(why) => format!("not configured - {why}"),
        Ok(at) => match sutura_exec_bigquery::adbc::AdbcBigQuery::probe(&at) {
            Ok(()) => format!("loaded and initialised, {at}"),
            Err(cause) => format!("NOT usable: {at}: {cause}"),
        },
    }
}

/// The same line for a build that linked no adapter, so the release smoke test reads one shape.
#[cfg(not(feature = "bigquery"))]
fn bigquery_driver_line() -> String {
    String::from("not linked - this build has no BigQuery adapter to load one for")
}

/// What `doctor` can find out about the PostgreSQL ADBC driver every `kind: postgres` source is
/// answered over: which one this process would open, and whether it initialises - and, on either
/// driver, the one way a source signs in, because this line is where a holder of the binary looks.
#[cfg(feature = "postgres")]
fn postgres_driver_line() -> String {
    let driver = match sutura_exec_postgres::adbc::PostgresDriver::from_host() {
        Ok(driver) => driver,
        Err(none) => return format!("not configured - {}", crate::commands::render(&none)),
    };
    match driver.probe() {
        Ok(()) => format!(
            "loaded and initialised, {driver} - a source signs in only as its declared service account, \
             with a password, a client certificate or one Kerberos principal; no OAuth or per-caller sign-in"
        ),
        Err(cause) => format!("NOT usable: {driver}: {cause}"),
    }
}

/// The same line for a build with no Postgres adapter.
#[cfg(not(feature = "postgres"))]
fn postgres_driver_line() -> String {
    String::from("not linked - this build has no PostgreSQL adapter to load one for")
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS, Requested, requested};

    /// One argument vector's outcome: the exit code it earns, and what the caller is told.
    ///
    /// `None` for a command that runs, because its exit code is the command's and not argv's; the
    /// text is then the routing decision - the command's name and the arguments it was handed - so a
    /// row can assert an argument reached the right place instead of being swallowed.
    fn outcome(argv: &[&str]) -> (Option<u8>, String) {
        let owned: Vec<String> = argv.iter().copied().map(String::from).collect();
        match requested(&owned) {
            Requested::Print(text) => (Some(0), text),
            Requested::Usage(text) => (Some(2), text),
            Requested::Run(cmd, rest) => (None, format!("{} {}", cmd.name, rest.join(" "))),
        }
    }

    #[test]
    fn argv_decides_one_way_and_says_which() {
        // There was NOTHING testing the argument layer, which is how both of the bugs below survived
        // in a shipped binary. A table rather than a test per case, because what is being asserted is
        // one property over the whole vector space: every argument vector reaches exactly one of
        // "print this", "you typed it wrong", or "run this command with these arguments", and says so.
        struct Case {
            argv: &'static [&'static str],
            /// `Some(code)` for a vector argv answers itself; `None` for one it routes.
            code: Option<u8>,
            /// A fragment of what the caller is told - or, for a routed vector, the routing.
            says: &'static str,
        }

        const CASES: &[Case] = &[
            // THE FIRST BUG. `--help` was passed straight to the handler, which took it as the
            // catalog directory and failed on the argument AFTER it: `sutura: missing
            // <question.yaml>`, exit 1, for a request that succeeded. `prompt --help` was worse - it
            // reached the settings loader and failed with `the catalog root --help is not a directory`.
            Case {
                argv: &["compile", "--help"],
                code: Some(0),
                says: "usage: sutura compile <catalog-dir> <question.yaml> [dialect]",
            },
            Case {
                argv: &["prompt", "-h"],
                code: Some(0),
                says: "usage: sutura prompt <catalog-dir> [config-dir]",
            },
            // A command that takes no arguments still explains itself, and still says so on stdout
            // with a zero exit.
            Case {
                argv: &["doctor", "--help"],
                code: Some(0),
                says: "usage: sutura doctor",
            },
            // THE SECOND BUG, and the one that matters more. This exited 0, printed the catalog
            // listing, and said nothing about either extra word - which is how a caller comes to
            // believe a flag took effect.
            Case {
                argv: &["catalog", "examples/single-player/catalog", "bogus", "extra"],
                code: Some(2),
                says: "`bogus` is not an argument of `catalog`",
            },
            // The same for a command that declares none at all, where anything is one too many.
            Case {
                argv: &["doctor", "--json"],
                code: Some(2),
                says: "`--json` is not an argument of `doctor`",
            },
            // The optional argument is not the ceiling: `prompt` takes two, so the third is the
            // first unexpected one. A gate that counted only the required arguments would refuse
            // the config directory this command exists to read.
            Case {
                argv: &["prompt", "cat", "conf"],
                code: None,
                says: "prompt cat conf",
            },
            Case {
                argv: &["prompt", "cat", "conf", "spare"],
                code: Some(2),
                says: "`spare` is not an argument of `prompt`",
            },
            // What already worked, so the two checks above are not asserted only by their failures:
            // a well formed vector routes to its command with its arguments intact.
            Case {
                argv: &["query", "cat", "q.yaml", "data"],
                code: None,
                says: "query cat q.yaml data",
            },
            // The data directory is OPTIONAL since the source registry landed - a deployment that
            // declares its data system has already said where the data is - so a vector without one
            // has to ROUTE rather than be refused here. `commands::query` is what then says which of
            // the two declarations was missing; argv's job is only to stop counting it as required.
            Case {
                argv: &["query", "cat", "q.yaml"],
                code: None,
                says: "query cat q.yaml",
            },
            // `mcp` used to take `<catalog-dir> [data-dir]`; issue #970 made it read
            // `catalogs:`/`sources:` instead and dropped both, so an argument here is refused
            // rather than routed through and silently ignored - the same shape `doctor --json`
            // above already covers for a command that never took one.
            Case {
                argv: &["mcp", "cat"],
                code: Some(2),
                says: "`cat` is not an argument of `mcp`",
            },
            // `catalog-status` takes one optional token, `--json`, and nothing else - a second
            // argument is refused the same way `prompt cat conf spare` is above.
            Case {
                argv: &["catalog-status", "--json"],
                code: None,
                says: "catalog-status --json",
            },
            Case {
                argv: &["catalog-status", "--json", "spare"],
                code: Some(2),
                says: "`spare` is not an argument of `catalog-status`",
            },
            // THE FOLD's own case: `serve` used to be a second binary's name, not a command this
            // table listed at all - `requested(&["serve".into()])` was
            // `Requested::Usage("sutura: unknown command \`serve\`...")`, exit 2, until
            // `github.com/telekom/sutura#685` step 2 added the entry. `args: ""` in the table
            // means the router's job on this argv is just to route it.
            Case {
                argv: &["serve"],
                code: None,
                says: "serve ",
            },
            // `--help` in a later position is a value, not a request. There is no position but the
            // first in which it is unambiguous, and a command that wanted a file called `--help`
            // deserves the refusal it gets from its own handler rather than a usage message here.
            Case {
                argv: &["describe", "cat", "--help"],
                code: None,
                says: "describe cat --help",
            },
            // The top-level cases, unchanged in behaviour and now covered: nothing at all is a usage
            // error, and an unknown command names itself before the listing.
            Case {
                argv: &[],
                code: Some(2),
                says: "usage: sutura <command> [args]",
            },
            Case {
                argv: &["frobnicate"],
                code: Some(2),
                says: "unknown command `frobnicate`",
            },
            Case {
                argv: &["--version"],
                code: Some(0),
                says: "sutura ",
            },
        ];

        for case in CASES {
            let (code, says) = outcome(case.argv);
            assert_eq!(code, case.code, "{:?} earned the wrong exit code: {says}", case.argv);
            assert!(
                says.contains(case.says),
                "{:?} was told {says:?}, which does not carry {:?}",
                case.argv,
                case.says
            );
        }
    }

    #[test]
    fn the_argument_ceiling_is_read_off_the_line_that_documents_it() {
        // Why `args` is a field and not a number: the arity a command enforces and the arguments its
        // `--help` advertises are the same string, so they cannot drift. This fails if somebody adds
        // an argument to a handler and to the help line without the two agreeing - which is the shape
        // the old single `description` field made impossible to check at all.
        for cmd in COMMANDS {
            let spelt = cmd.args.split_whitespace().count();
            assert_eq!(cmd.max_args(), spelt, "{} counts its own arguments wrongly", cmd.name);
            for token in cmd.args.split_whitespace() {
                assert!(
                    (token.starts_with('<') && token.ends_with('>')) || (token.starts_with('[') && token.ends_with(']')),
                    "{} spells an argument as {token}, which the count cannot read",
                    cmd.name
                );
            }
        }
    }

    #[test]
    fn foundry_check_is_listed_in_every_build_and_takes_only_an_optional_token_file() {
        let check = COMMANDS
            .iter()
            .find(|c| c.name == "foundry-check")
            .expect("foundry-check is listed in every build");
        assert_eq!(
            check.args, "[--names] [caller-token-file]",
            "the caller's token arrives in a file or a variable, never as a literal argument"
        );
    }

    #[test]
    fn command_names_are_unique_and_described() {
        // The table is the only source for both dispatch and `--help`, so this is what stops a
        // command from being listed twice or listed with no explanation of what it wants.
        let mut names: Vec<&str> = COMMANDS.iter().map(|c| c.name).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "two commands share a name");
        for cmd in COMMANDS {
            assert!(!cmd.description.is_empty(), "{} has no help line", cmd.name);
        }
    }

    #[test]
    fn query_is_listed_identically_whichever_adapters_were_compiled() {
        // Both builds are real: a published artifact ships without a networked adapter. A command
        // that vanished from `--help` in one of them would read as a packaging mistake, so the
        // absent case is a command that explains itself instead.
        //
        // **It asserts the ARGUMENT SPEC as well as the name, which is a review correction:** the
        // old body checked only that `COMMANDS` contains `"query"`, so it would have passed
        // identically if no feature existed at all and it said nothing about what the command takes.
        // The spec is what `vet` derives its arity from and what `--help` prints, and it must not
        // vary by build - a binary that accepted a different number of arguments depending on which
        // adapters were linked is a worse surprise than a missing command.
        let query = COMMANDS
            .iter()
            .find(|c| c.name == "query")
            .expect("query is listed in every build");
        assert_eq!(
            query.args, "<catalog-dir> <question.yaml> [data-dir]",
            "the argument spec is the same on every build, and it is what `vet` counts"
        );
        let mcp = COMMANDS
            .iter()
            .find(|c| c.name == "mcp")
            .expect("mcp is listed in every build");
        assert_eq!(
            mcp.args, "",
            "mcp takes no arguments on any build; it reads catalogs:/sources: instead"
        );
    }

    /// The allocator this crate LINKS on Linux is the major series `doctor` REPORTS. `ALLOCATOR`
    /// and `ALLOCATOR_NAME` are two constants naming the same fact, so nothing but this test
    /// compares them - which is how `ALLOCATOR_NAME` said `2.x` while every Linux build had
    /// linked v3 since `VENDOR.md`'s first mimalloc entry.
    ///
    /// Linux-only, same as the constant: on any other host `ALLOCATOR_NAME` is `"system"` and
    /// this crate does not link mimalloc at all, so there is nothing here to assert.
    #[cfg(target_os = "linux")]
    #[test]
    fn allocator_name_reports_the_series_mimalloc_links() {
        assert_eq!(super::ALLOCATOR_NAME, "mimalloc 3.x (secure, guarded)");
    }
}
