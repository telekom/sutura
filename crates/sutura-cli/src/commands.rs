//! The commands: their arguments, what they read, and how an outcome is printed.
//!
//! Half of the composition root - the half that turns a directory into a [`LocalCatalog`]. The other
//! half is [`crate::sources`], which turns a DECLARED data system into an open one, and it is its own
//! module because the two answer different questions and because this file is under the same
//! 1000-line cap everything else is. Nothing above either of them names an adapter, which is what
//! lets the same service code be exercised against a fake.
//!
//! `Result<_, String>` throughout, deliberately. The boundary gate fails that in a library crate and
//! exempts a binary, because here the error's audience is a person reading stderr rather than code
//! matching on a variant. Every message is built from a typed error's own `Display`, so the variant
//! is still what decided the wording.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sutura_app::prompt::{CatalogProse, PromptInputs, Tool};
use sutura_app::surface::{LocalService, Surface as _};
use sutura_catalog_local::LocalCatalog;
use sutura_domain::identity::{PrincipalChain, RequestContext, Subject};
use sutura_domain::measure::RequiredFilter;
use sutura_domain::model::RelationshipName;
use sutura_domain::pinned::view::ScopedView;
use sutura_domain::pinned::{DefinitionVersion, PinnedDefinitions, SemanticCatalog as _};
use sutura_domain::plan::LegPlan;
use sutura_domain::query::{Query, RefusalReason, ToolOutcome};
use sutura_domain::warehouse::Value;
use sutura_runtime::TracingAuditSink;
use sutura_semantic::Compiled;
use sutura_sql::{Dialect, GeneratedQuery};

/// The version a locally-read catalog is stamped with when the caller did not say.
///
/// Named rather than derived from the digest: the digest already says what the content is, and a
/// version that repeats it leaves no way to tell two builds of identical content apart. A real
/// deployment passes a commit id.
const DEFAULT_VERSION: &str = "local-working-tree";

/// The label `catalog` and `describe` print beside a metric's `sutura_domain::expression::Computation`:
/// `MEASURE_LABEL` for the ordinary case, `AUTHORED_LABEL` for the authored-SQL one - a metric
/// whose `authored_sql:` combines two aggregates is not a measure, and printing it as one misnames
/// the field the same reader is told, two lines below, uses the named escape hatch.
const MEASURE_LABEL: &str = "measure";
const AUTHORED_LABEL: &str = "authored";

const fn computation_label(computation: &sutura_domain::expression::Computation) -> &'static str {
    if computation.authored_sql().is_some() {
        AUTHORED_LABEL
    } else {
        MEASURE_LABEL
    }
}

// The `{:<11}` column both call sites pad this label into leaves no space before the value once a
// label reaches 11 characters. Checked against the SAME constants `computation_label` returns,
// not a second copy of the literals - a rename inside that function changes what this asserts, so
// the assert can actually fail on the rename it exists to catch.
const _: () = assert!(
    MEASURE_LABEL.len() < 11 && AUTHORED_LABEL.len() < 11,
    "a label this long touches the value in the padded column catalog/describe print it in"
);

/// The metric's definitional filters, for a person reading a catalog.
///
/// Worth showing rather than hiding: a caller cannot choose these and they change what the number
/// means, so somebody reading what a metric is needs to see them beside the measure.
fn render_filters(filters: &[RequiredFilter]) -> String {
    if filters.is_empty() {
        return String::from("none");
    }
    filters.iter().map(ToString::to_string).collect::<Vec<String>>().join(", ")
}

/// The first catalog the configuration declares - the embedded default (`model`) unless a
/// configuration directory says otherwise - so `sutura catalog <dir>` and a served deployment of
/// the same directory print one digest and are checked against one bound. A command-line tool
/// reads one directory, so with several declared catalogs it cannot reproduce the composed digest a
/// server reports.
///
/// Read from the settings the CALLER loaded, so a command that takes its configuration directory as
/// an argument names and bounds the catalog from that directory and not from the environment.
fn first_catalog(settings: &sutura_config::Settings) -> Result<&sutura_config::CatalogSettings, String> {
    settings
        .catalogs()
        .each()
        .next()
        .ok_or_else(|| String::from("the configuration declares no catalog to name this directory"))
}

/// The catalog a command reads, built from its directory on the command line.
///
/// Split out of [`load`] so a command that must serve a `LocalService` - the `mcp` one - has the
/// catalog itself to hand to the service's constructor, which loads and validates it, rather than
/// rebuilding it. Named `catalog_reader` because `catalog` is already this module's listing
/// subcommand. Everything else keeps using `load`.
///
/// Carries the first declared catalog's own `max_definitions_bytes`
/// (`github.com/telekom/sutura#2071`), not [`sutura_domain::catalog::DefinitionsByteBound::default`].
/// This command-line path reads the same settings a served deployment does, and skipping
/// `with_definitions_bound` here would check this directory against a bound the configuration never
/// declared.
pub(crate) fn catalog_reader(root: &Path, settings: &sutura_config::Settings) -> Result<LocalCatalog, String> {
    let version =
        DefinitionVersion::parse(DEFAULT_VERSION).map_err(|e| format!("the built-in default version is not a version: {e}"))?;
    let catalog = first_catalog(settings)?;
    Ok(LocalCatalog::new(catalog.name().clone(), PathBuf::from(root), version)
        .with_definitions_bound(catalog.max_definitions_bytes()))
}

/// Reads a catalog directory into a pinned bundle.
pub(crate) fn load(root: &Path, settings: &sutura_config::Settings) -> Result<PinnedDefinitions, String> {
    catalog_reader(root, settings)?.load().map_err(|e| render(&e))
}

/// A typed error and every cause beneath it, on one line each.
///
/// Written out rather than relying on `Display`, which shows only the outermost message. The causes
/// are where the useful part is: "could not read the frontmatter of x.md as a metric" is a location,
/// and its source is the reason.
pub(crate) fn render(error: &dyn core::error::Error) -> String {
    let mut out = error.to_string();
    let mut cursor = error.source();
    while let Some(cause) = cursor {
        out.push_str("\n  caused by: ");
        out.push_str(&cause.to_string());
        cursor = cause.source();
    }
    out
}

/// Reads a question file.
fn read_question(path: &Path) -> Result<Query, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("could not read the question at {}: {e}", path.display()))?;
    serde_norway::from_str(&text).map_err(|e| format!("{} is not a question: {e}", path.display()))
}

/// Turns a `Result` into an exit code, printing the message on failure.
pub(crate) fn report(outcome: Result<(), String>) -> ExitCode {
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("sutura: {message}");
            ExitCode::FAILURE
        }
    }
}

/// The next argument, or a usage message.
pub(crate) fn arg(args: &[String], index: usize, name: &str, usage: &str) -> Result<String, String> {
    args.get(index)
        .cloned()
        .ok_or_else(|| format!("missing <{name}>\nusage: sutura {usage}"))
}

/// `catalog <dir>`: what this catalog defines.
pub(crate) fn catalog(args: &[String]) -> ExitCode {
    report((|| {
        let root = arg(args, 0, "catalog-dir", "catalog <catalog-dir>")?;
        let pinned = load(Path::new(&root), &crate::sources::configured()?)?;
        println!("version {}", pinned.version());
        println!("digest  {}", pinned.digest().as_str());
        println!();
        for (name, metric) in pinned.definitions().metrics() {
            let grains: Vec<&str> = metric.grains().iter().map(|g| g.as_str()).collect();
            let dimensions: Vec<&str> = metric
                .dimensions()
                .keys()
                .map(sutura_domain::model::DimensionName::as_str)
                .collect();
            println!("{name}");
            println!("  {:<11}{}", computation_label(metric.computation()), metric.computation());
            println!("  filters    {}", render_filters(metric.required_filters()));
            println!("  grains     {}", grains.join(", "));
            println!(
                "  dimensions {}",
                if dimensions.is_empty() {
                    String::from("none")
                } else {
                    dimensions.join(", ")
                }
            );
            println!(
                "  anchor     {}",
                metric
                    // `{:?}` on the value, for the reason `RequiredFilter`'s `Display` gives: this
                    // is the line somebody reads to decide whether a metric still means what it
                    // claimed, and quoting is what makes the spacing of a certified number visible.
                    .anchor()
                    .map_or_else(|| String::from("none"), |a| format!("{:?} over {}", a.value(), a.range()))
            );
        }
        Ok(())
    })())
}

/// `catalog-status`: what the declared `catalogs:` tree's last load dropped, by reason -
/// `github.com/telekom/sutura#2138` part d.
///
/// Reads `catalogs:` through the SAME opener `sutura serve` and `sutura mcp` both call -
/// `crate::catalog::open_catalog`/`load` - rather than a directory argument, so a shared-service-
/// user deployment checks the catalog it actually serves. The status printed is read back from
/// each opened catalog's own [`sutura_domain::pinned::SemanticCatalog::load_status`] after that one
/// load, never a second accounting pass.
pub(crate) fn catalog_status(_args: &[String]) -> ExitCode {
    report((|| {
        let settings = crate::sources::configured()?;
        let outbound = crate::serve::outbound::resolve(&settings)?;
        let catalogs = crate::catalog::open_catalog(settings.catalogs(), outbound.as_ref())?;
        let _pinned = crate::catalog::load(&catalogs)?;
        let status = crate::catalog::load_status(&catalogs);
        if status.is_empty() {
            println!("clean - this load dropped nothing");
        } else {
            println!("dropped {} element(s)", status.total());
            for (reason, count) in status.counts() {
                println!("  {reason:<20}{count}");
            }
        }
        Ok(())
    })())
}

/// `describe <dir> <metric>`: one metric in full, prose included.
///
/// **`prompt.catalog_prose` is deliberately not read here, and the reader is why.** That setting
/// decides who may put words in front of an AGENT; this command prints to a terminal for somebody
/// who named the catalog directory on the command line and can therefore read the documents
/// themselves. Withholding the prose from them would omit nothing they do not already have.
pub(crate) fn describe(args: &[String]) -> ExitCode {
    report((|| {
        let usage = "describe <catalog-dir> <metric>";
        let root = arg(args, 0, "catalog-dir", usage)?;
        let wanted = arg(args, 1, "metric", usage)?;
        let pinned = load(Path::new(&root), &crate::sources::configured()?)?;
        let name =
            sutura_domain::model::MetricName::parse(&wanted).map_err(|e| format!("{wanted:?} is not a metric name: {e}"))?;
        let metric = pinned
            .definitions()
            .metric(&name)
            .ok_or_else(|| format!("this catalog defines no metric called {wanted}"))?;
        println!("{name}");
        println!("  model      {}", metric.model());
        println!("  {:<11}{}", computation_label(metric.computation()), metric.computation());
        println!("  filters    {}", render_filters(metric.required_filters()));
        println!("  time       {}", metric.time_column());
        for (dimension_name, dimension) in metric.dimensions() {
            println!(
                "  dimension  {dimension_name} -> {}{}{}",
                dimension.column(),
                dimension.via().map_or_else(String::new, |via| {
                    format!(
                        " via {}",
                        via.iter().map(RelationshipName::as_str).collect::<Vec<_>>().join(" -> ")
                    )
                }),
                if dimension.is_filterable() {
                    " (filterable)"
                } else {
                    " (group-by only)"
                }
            );
        }
        if !metric.description().is_empty() {
            println!();
            println!("{}", metric.description());
        }
        Ok(())
    })())
}

/// `prompt <dir> [config-dir]`: the system prompt an agent should be given.
///
/// **The reachable consumer of the `prompt` configuration group**, and that is why it exists as a
/// command rather than only as an endpoint. A key that is parsed, range-checked and read by nothing
/// reads as a control that is in place; this is what reads it. An operator pipes the output into an
/// agent's configuration.
///
/// Two arguments, and the second one is the deployment's configuration directory - the same
/// `base.yaml` plus `<environment>.yaml` a service would read, layered under the same
/// `SUTURA__PROMPT__*` variables. So the text rendered here is the text that deployment would hand
/// out, rather than a second rendering with its own flags that could disagree.
///
/// **A configuration that will not serve will not describe what it serves either.** `Settings::load`
/// runs the posture refusals, so `SUTURA_ENVIRONMENT=production` with no access token configured
/// fails here exactly as it would at startup. That is deliberate: the alternative is a second,
/// weaker door into the settings, and the refusal names the key to fix.
pub(crate) fn prompt(args: &[String]) -> ExitCode {
    report((|| {
        let usage = "prompt <catalog-dir> [config-dir]";
        let root = arg(args, 0, "catalog-dir", usage)?;
        let environment = sutura_config::environment_from_process().map_err(|e| render(&e))?;
        // **The positional wins, and the VARIABLE is the fallback - which is a fix rather than a
        // convenience.** Review reproduced one binary reading the deployment configuration from two
        // places: `sutura prompt <catalog>` printed `configuration from embedded defaults only`
        // while `sutura query <catalog> <question>` refused on the content of the directory
        // `SUTURA_CONFIG_DIR` names, on one machine, at the same moment. Two subcommands resolving
        // different settings is exactly what exporting the variable name from `sutura_config` was
        // meant to stop.
        let settings = sutura_config::Settings::load(&sutura_config::Sources::from_process_environment(
            environment,
            args.get(1).map(PathBuf::from).or_else(sutura_config::config_dir_from_process),
        ))
        .map_err(|e| render(&e))?;
        // **Standard error, and that is not a detail.** This command's standard output is piped into
        // an agent's configuration, so a provenance line on it would become part of the prompt. The
        // same text the startup report logs, for the same reason: this command renders what a
        // deployment WOULD hand out, and a prompt rendered from a configuration directory that was
        // never found is the failure it exists to make visible.
        eprintln!("sutura: configuration from {}", settings.layers());
        let pinned = load(Path::new(&root), &settings)?;
        let (rendered, _operator) = agent_instructions(&pinned, &settings)?;
        print!("{rendered}");
        Ok(())
    })())
}

/// Every tool this deployment's agent surface actually mounts, the way a served transport decides
/// it: the certified pair unconditionally, plus the raw SQL tool only when `tools.run_sql.enabled`
/// turned it on.
///
/// Every certified operation is included unconditionally, because the HTTP surface mounts every
/// one of them unconditionally too. A transport that hid one would pass the subset it mounts and
/// the workflow would drop the step rather than telling an agent to call something that is not
/// there. `run_sql` is added on top rather than folded into `Tool::ALL`: it is off by default and a
/// deployment turns it on separately, so this reads the same settings a service would boot with
/// rather than assuming every deployment mounts it.
fn agent_tools(settings: &sutura_config::Settings) -> Vec<Tool> {
    let mut tools = Tool::ALL.to_vec();
    if settings.tools().run_sql_enabled() {
        tools.push(Tool::RunSql);
    }
    tools
}

/// The whole rendered agent prompt and the operator's own text, read ONCE.
///
/// What `prompt` prints: the operator's whole-bundle view. A served MCP transport's
/// `initialize.instructions` is the same document rendered per caller from [`served_prompt`]'s
/// inputs, so a served agent receives its own view of the bundle's knowledge instead of a fixed
/// sentence naming none of it. The second element is the raw operator text, read from the same
/// file and same settings by the same call.
///
/// Its inputs are shared with [`served_prompt`] rather than reimplemented per composition root, for
/// the reason `#266`'s `H1` already named for `catalog_prose`: two roots resolving one document
/// separately is how a later change to either stops matching what this command prints for the same
/// settings.
pub(crate) fn agent_instructions(
    pinned: &PinnedDefinitions,
    settings: &sutura_config::Settings,
) -> Result<RenderedPromptWithOperator, String> {
    let (prose, operator) = prompt_inputs(settings.prompt())?;
    let tools = agent_tools(settings);
    let inputs = PromptInputs::new(&tools, prose, operator.as_deref())
        .listing_physical_schema(settings.prompt().list_physical_schema())
        .ceilings(settings.ceilings());
    Ok((sutura_app::prompt::render(&ScopedView::everything(pinned), &inputs), operator))
}

/// What a served agent surface renders its `initialize` prompt from, per caller: the tools this
/// deployment mounts and the operator's own text, read ONCE - the same file and settings
/// [`agent_instructions`] reads for `prompt`.
pub(crate) fn served_prompt(settings: &sutura_config::Settings) -> Result<ServedPrompt, String> {
    let (_prose, operator) = prompt_inputs(settings.prompt())?;
    Ok((std::sync::Arc::from(agent_tools(settings)), operator))
}
/// The served prompt's tools and the operator's own text, returned together by [`served_prompt`].
///
/// Named for the reason [`RenderedPromptWithOperator`] is.
type ServedPrompt = (std::sync::Arc<[Tool]>, Option<String>);
/// The rendered prompt and the operator's own text, returned together by [`agent_instructions`].
///
/// A named alias because the inline tuple is over the complexity threshold in `clippy.toml` - the
/// same reason [`ResolvedPromptText`] is named.
type RenderedPromptWithOperator = (String, Option<String>);
/// How the catalog's prose is treated, and the operator's own text if a path was configured.
///
/// A named alias because the inline tuple is over the complexity threshold in `clippy.toml`, and
/// naming it is the better half of that trade: the pair is what the settings resolve to.
type ResolvedPromptText = (CatalogProse, Option<String>);

/// The prompt's two non-catalog inputs, resolved from the settings.
///
/// **A configured instructions file that cannot be read is an error, not an omitted section.** The
/// implementation this prompt is modelled on omits its `instructions.md` silently when the file is
/// absent, which is right for a convention - no file means nobody wrote one. Here the path was
/// written down, so absence means the operator's rules are missing from a document that says it
/// carries them, and serving that quietly is the failure this repository refuses everywhere else.
fn prompt_inputs(settings: &sutura_config::PromptSettings) -> Result<ResolvedPromptText, String> {
    let prose = catalog_prose(settings.catalog_prose());
    let instructions = match settings.instructions_file() {
        None => None,
        Some(configured) => {
            let path = configured.path();
            let file = std::fs::File::open(path).map_err(|e| {
                format!(
                    "prompt.instructions_file is {} and it could not be read: {e}\nremove the key to \
                     render the prompt without an operator section",
                    path.display()
                )
            })?;
            let cap = settings.instructions_max_bytes().get();
            let bound = u64::try_from(cap)
                .map_err(|cause| format!("prompt.instructions_max_bytes exceeds the supported size: {cause}"))?;
            let mut bytes = Vec::new();
            file.take(bound + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| format!("prompt.instructions_file is {} and it could not be read: {e}", path.display()))?;
            if bytes.len() > cap {
                return Err(format!(
                    "prompt.instructions_file is at least {} bytes, above the {} byte prompt.instructions_max_bytes cap",
                    bytes.len(),
                    cap
                ));
            }
            Some(
                String::from_utf8(bytes)
                    .map_err(|e| format!("prompt.instructions_file is {} and it is not UTF-8: {e}", path.display()))?,
            )
        }
    };
    Ok((prose, instructions))
}

/// The word an operator wrote, as the type that acts on it.
///
/// **The one place the two vocabularies meet, and an exhaustive match rather than a question asked
/// of one variant** - `is_quoted()` inside an `if` reads every future spelling as the `else`, which
/// on this setting means it reads it as *omitted* and silently withholds prose nobody asked to
/// withhold. Here a third variant is a compile error.
///
/// It is a function and not an inline conversion because it has two callers, and the second one is
/// the point: `crate::mcp` served `CatalogProse::Quoted` as a constant and read the setting nowhere,
/// so a deployment that had dropped its catalog prose got every description over the agent surface
/// (`#266`'s `H1`). A conversion with one home cannot be forgotten in a second root.
pub(crate) const fn catalog_prose(setting: sutura_config::CatalogProse) -> CatalogProse {
    match setting {
        sutura_config::CatalogProse::Quoted => CatalogProse::Quoted,
        sutura_config::CatalogProse::Omitted => CatalogProse::Omitted,
    }
}

/// `compile <dir> <question> [dialect]`: the statement, without a data system.
pub(crate) fn compile(args: &[String]) -> ExitCode {
    report((|| {
        let usage = "compile <catalog-dir> <question.yaml> [dialect]";
        let root = arg(args, 0, "catalog-dir", usage)?;
        let question_path = arg(args, 1, "question.yaml", usage)?;
        let dialect = match args.get(2) {
            Some(name) => Dialect::parse(name).map_err(|e| e.to_string())?,
            None => Dialect::DuckDb,
        };
        let pinned = load(Path::new(&root), &crate::sources::configured()?)?;
        let question = read_question(Path::new(&question_path))?;
        match sutura_semantic::compile(
            &question,
            &ScopedView::everything(&pinned),
            sutura_domain::plan::Ceilings::DEFAULT,
        )
        .map_err(|e| render(&e))?
        {
            Compiled::Refused { reason } => {
                println!("{}", render_refusal(&reason)?);
            }
            Compiled::Planned { plan } => {
                let query = sutura_sql::generate(&plan, dialect).map_err(|e| render(&e))?;
                print_statement(dialect, &query, serde_norway::to_string(&*plan))?;
            }
            Compiled::Stacked { plan } => {
                let query = sutura_sql::generate_stacked(&plan, dialect).map_err(|e| render(&e))?;
                print_statement(dialect, &query, serde_norway::to_string(&*plan))?;
            }
            Compiled::Federated { plan } => {
                print_legs("federated", &plan.legs(), serde_norway::to_string(&*plan), dialect)?;
            }
            Compiled::DrillAcross { plan } => {
                print_legs("drill-across", &plan.legs(), serde_norway::to_string(&*plan), dialect)?;
            }
        }
        Ok(())
    })())
}

/// The one statement for `dialect`, its parameters, then the plan it renders.
fn print_statement(dialect: Dialect, query: &GeneratedQuery, plan: Result<String, serde_norway::Error>) -> Result<(), String> {
    println!("-- dialect {dialect}");
    println!("{}", query.sql());
    println!();
    for (index, param) in query.params().iter().enumerate() {
        println!("-- ${} = {}", index.saturating_add(1), param.render());
    }
    println!();
    println!("-- plan");
    print!("{}", plan.map_err(|e| format!("the plan could not be rendered: {e}"))?);
    Ok(())
}

/// One statement per leg for `dialect`, then the plan that holds them.
fn print_legs(kind: &str, legs: &[&LegPlan], plan: Result<String, serde_norway::Error>, dialect: Dialect) -> Result<(), String> {
    println!("-- {kind}, one statement per leg for {dialect}");
    for leg in legs {
        let query = sutura_sql::generate_leg(leg, dialect).map_err(|e| render(&e))?;
        println!("{}", query.sql());
        println!();
    }
    println!("-- plan");
    print!("{}", plan.map_err(|e| format!("the plan could not be rendered: {e}"))?);
    Ok(())
}

/// `query <dir> <question> [data-dir]`: check the anchors, then answer.
///
/// **The data directory is OPTIONAL now, and that is what reading the `sources:` tree bought.** A
/// deployment that declares its data system - kind, location, identity - has already said where the
/// data is, so a third argument there would be a second answer to one question and is refused as
/// one. A caller with no configuration at all is the ordinary command-line case and still passes the
/// directory, which is why `crates/sutura-cli/tests/example.rs` and the quickstart are unchanged.
pub(crate) fn query(args: &[String]) -> ExitCode {
    report((|| {
        let usage = "query <catalog-dir> <question.yaml> [data-dir]";
        let root = arg(args, 0, "catalog-dir", usage)?;
        let question_path = arg(args, 1, "question.yaml", usage)?;
        let data = args.get(2).map(PathBuf::from);

        // The catalog READER and not the bundle, because the service's constructor is what loads it:
        // `LocalService::start` takes the port, re-runs every anchor, and hands back a service only
        // if the bundle is fit to serve. The bundle is still needed here, before the engine exists,
        // to know which tables to attach - which is the same double load `crate::mcp` and
        // `crate::serve` both do, and `refuse_unattached` below is what closes the gap it leaves.
        let settings = crate::sources::configured()?;
        let catalog = catalog_reader(Path::new(&root), &settings)?;
        let pinned = catalog.load().map_err(|e| render(&e))?;
        let question = read_question(Path::new(&question_path))?;
        // Read ONCE and shared by every `WireAgent` this command builds - `security.outbound`,
        // `github.com/telekom/sutura#125`.
        let outbound = crate::sources::resolve_outbound_anchors(&settings)?;
        // **The exhaustive match is the caller's, and that is what erasing later would have cost.**
        // `sutura_app::Warehouses<W>` is generic in ONE adapter, so the answer path is monomorphised
        // per kind; naming both arms here is what makes a third linked adapter a compile error at
        // this line rather than a `SourceUnavailable` on the first question. On a build without the
        // `bigquery` feature the enum has one variant and this reads as it always did.
        match crate::sources::open_engine(
            &pinned,
            settings.sources(),
            settings.runtime(),
            settings.server().request_timeout(),
            data.as_deref(),
            outbound.as_ref(),
        )? {
            crate::sources::Opened::Files(opened) => answered(
                &catalog,
                &question,
                opened,
                settings.runtime(),
                settings.server().request_timeout(),
                settings.spend_budget(),
                settings.ceilings(),
            ),
            #[cfg(feature = "bigquery")]
            crate::sources::Opened::BigQuery(opened) => answered(
                &catalog,
                &question,
                opened,
                settings.runtime(),
                settings.server().request_timeout(),
                settings.spend_budget(),
                settings.ceilings(),
            ),
            #[cfg(feature = "postgres")]
            crate::sources::Opened::Postgres(opened) => answered(
                &catalog,
                &question,
                opened,
                settings.runtime(),
                settings.server().request_timeout(),
                settings.spend_budget(),
                settings.ceilings(),
            ),
            #[cfg(feature = "clickhouse")]
            crate::sources::Opened::ClickHouse(opened) => answered(
                &catalog,
                &question,
                opened,
                settings.runtime(),
                settings.server().request_timeout(),
                settings.spend_budget(),
                settings.ceilings(),
            ),
            #[cfg(feature = "oracle")]
            crate::sources::Opened::Oracle(opened) => answered(
                &catalog,
                &question,
                opened,
                settings.runtime(),
                settings.server().request_timeout(),
                settings.spend_budget(),
                settings.ceilings(),
            ),
            #[cfg(feature = "cube")]
            crate::sources::Opened::Cube(opened) => answered(
                &catalog,
                &question,
                opened,
                settings.runtime(),
                settings.server().request_timeout(),
                settings.spend_budget(),
                settings.ceilings(),
            ),
            #[cfg(feature = "duckdb")]
            crate::sources::Opened::Duckdb(opened) => answered(
                &catalog,
                &question,
                opened,
                settings.runtime(),
                settings.server().request_timeout(),
                settings.spend_budget(),
                settings.ceilings(),
            ),
        }
    })())
}

/// The service this binary composes, over one of the adapters it links.
///
/// Named because the concrete type is over `clippy::type_complexity`: the warehouse, the audit sink
/// and the broker are the three collaborators every command here composes. Generic in the warehouse
/// since the `bigquery` feature landed; the other two are this binary's own choice and never vary.
///
/// **The same type [`crate::catalog::Started`] names with its broker generic fixed** to
/// `StaticCredentialBroker` - this binary's own, never-varying choice - rather than a second alias
/// over the same four collaborators that could drift from it.
pub(crate) type Composed<W> = crate::catalog::Started<W, sutura_config::StaticCredentialBroker>;

/// Starts the service over what a command opened, and refuses a bundle the engine cannot serve.
///
/// **The ONE place this binary builds a service, which is what makes the audit row true for both
/// commands rather than for whichever one was written last.** [`LocalService::start`] takes an audit
/// sink and has no form that omits one, and `Surface::answer` writes one record per outcome before
/// its `Ok` - so a command that answers through here cannot answer without recording. `query` used
/// to call `sutura_app::answer` itself and drop the deadline with `into_outcome`, which is issue
/// #266's A1: the one shipped command a person runs on a terminal answered with no record while the
/// invariants row named a mechanism it was outside of. `cargo xtask check-boundaries` is what stops
/// the direct call coming back.
///
/// `catalog` is handed over rather than a bundle rebuilt, because the constructor loads it again and
/// re-runs every anchor - that is its contract - so the two loads cannot disagree about the version
/// or the source name. [`sutura_app::preflight::refuse_unattached`] closes the one gap that remains: a
/// model added to the catalog directory between a caller's own load and the load inside `start`
/// would otherwise be served with no table registered behind it, failing its first question at query
/// time. Skipped for a data system nothing was attached to, which is the narrowing
/// `crate::sources::OpenedWith` documents - nothing to compare is not the same as nothing missing.
///
/// **For `query` that is a behaviour change and not a refactor**, which the commit that introduced
/// this function understated: the honest sentence is that `query` gains the refusals `mcp` already
/// had. A bundle this command previously served, and then failed on at query time, is now refused
/// here. Right direction, and a reader of a diff deserves to be told rather than reassured.
///
/// **The working-set number is `runtime.working_set_max_bytes` and not a `1 << 30` literal** - a
/// review correction, and the same one `crate::sources` took. The answer path reads it only on the
/// federated leg, which both commands refuse, so nothing observable changes today; what changes is
/// that an operator who lowered that key is not quietly ignored by the one number this call passes.
///
/// The sink is [`TracingAuditSink`] and this binary installs no subscriber, so a record is written
/// onto a dispatcher that discards it until a composition installs one. That is the honest default
/// and it is the limit the invariants row states: a written record is not a retained one.
pub(crate) fn started<W>(
    catalog: &LocalCatalog,
    opened: crate::sources::OpenedWith<W>,
    runtime: sutura_config::RuntimeSettings,
    spend_budget: Option<sutura_config::SpendBudget>,
    ceilings: sutura_domain::plan::Ceilings,
) -> Result<Composed<W>, String>
where
    W: sutura_domain::warehouse::Warehouse + Send + Sync + 'static,
    W::Error: Send + Sync,
{
    let spend_ledger = sutura_app::SpendLedger::new(
        spend_budget.map(|budget| sutura_app::SpendBudget::new(budget.ceiling_bytes(), budget.window())),
    );
    // **The composition root is where the combiner is chosen**, which is the whole point of
    // `docs/adr/0007`'s second driven port: `sutura-app` is generic in it and names no engine, and
    // this binary already links the one implementor.
    let combiner = crate::catalog::one_node_combiner()?;
    let service = LocalService::start(
        catalog,
        opened.engines,
        TracingAuditSink::new(),
        opened.broker,
        combiner,
        runtime.working_set().bytes().get() as u64,
    )
    .map(|service| service.with_spend_ledger(spend_ledger).with_ceilings(ceilings))
    .map_err(|cause| format!("{}\nthis bundle is not fit to serve", render(&cause)))?;
    if let Some(attached) = opened.attached {
        sutura_app::preflight::refuse_unattached(&sutura_app::preflight::served_tables(&service.definitions()), &attached)
            .map_err(|changed| changed.to_string())?;
    }
    Ok(service)
}

/// Answers the question through the service and prints the outcome.
///
/// Generic in the adapter, so the two arms above share every line after them. The composition is
/// [`started`], which both commands go through; what is left here is the driving port - a question
/// read from a path on the command line and a table written to standard output.
fn answered<W>(
    catalog: &LocalCatalog,
    question: &Query,
    opened: crate::sources::OpenedWith<W>,
    runtime: sutura_config::RuntimeSettings,
    request_timeout: sutura_config::RequestTimeout,
    spend_budget: Option<sutura_config::SpendBudget>,
    ceilings: sutura_domain::plan::Ceilings,
) -> Result<(), String>
where
    W: sutura_domain::warehouse::Warehouse + Send + Sync + 'static,
    W::Error: Send + Sync,
{
    let service = started(catalog, opened, runtime, spend_budget, ceilings)?;
    // `Subject::TheDeploymentItself` is the honest subject: there is no transport and no caller, and
    // the identity the data system is reached under is the process's own.
    //
    // The broker came off the same value the engines did, which is the whole point of `OpenedWith`
    // carrying it: there is no path here that executes without a credential - `Warehouse::execute`
    // has no signature for it - and what the leg presents agrees with what the adapter was opened
    // under because ONE decision produced both.
    let context = RequestContext::of(PrincipalChain::of(Subject::TheDeploymentItself));
    // One deadline, opened here: this command has no admission wait and no other caller to share it
    // with, so the instant it is opened at is this call's own start - `docs/adr/0029`.
    let deadline = sutura_domain::warehouse::deadline::Deadline::opened_at(std::time::Instant::now(), request_timeout.budget());
    let outcome = service.answer(&context, question, deadline).map_err(|e| render(&e))?;
    print_outcome(&outcome)
}

/// A refused question, for a person: what it means, what to do about it, and the refusal's own
/// fields.
///
/// **The wording is not written here and is not written in this crate.**
/// [`sutura_app::prompt::guidance`] is an accessor over the one table the agent-facing prompt renders
/// from, so a person at a terminal and an agent reading that document are told the same thing about
/// the same refusal. What this replaced was `println!("refused: {reason:?}")` - the Rust `Debug` of a
/// governance decision, which names the variant and says nothing an operator can act on.
///
/// **The typed fields stay, and are not what was wrong.** `TimeRangeTooLong`'s remedy says outright
/// that both day counts are carried so the split can be computed rather than guessed, so a rendering
/// that dropped them would leave the remedy pointing at nothing. They arrive through `serde_norway`,
/// the way the plan does in [`compile`] and the way the example suite pins them - not as a `Debug`
/// dump, which is the part that goes.
///
/// A `Result`, because the serialization is fallible and this is a binary where the alternative is a
/// silently missing detail line. Nothing in a `RefusalReason` can actually fail to serialize today;
/// the branch is here so that a variant carrying something that could does not lose the field
/// quietly.
fn render_refusal(reason: &RefusalReason) -> Result<String, String> {
    let (meaning, remedy) = sutura_app::prompt::guidance(reason);
    let fields = serde_norway::to_string(reason).map_err(|e| format!("the refusal could not be rendered: {e}"))?;
    let mut lines = fields.lines();
    // The first line is the variant, which this serializer writes as the YAML type tag `!Variant`;
    // the fields follow it at column zero. Both are reshaped here rather than taken as they come: the
    // tag marker is noise to a person, and the fields are indented so the block reads as one refusal.
    //
    // The variant name itself is kept: it is the machine-readable identity of the refusal, it is what
    // the prompt tells an agent to expect, and it is the one part of the old `Debug` output that was
    // worth anything.
    //
    // NOT the same string the HTTP surface sends, and an earlier version of this comment said it was.
    // The wire `code` is snake_case - `metric_unknown` - assigned by the exhaustive match in
    // `sutura_http::wire::refusal`; this is the PascalCase Rust variant. Same identity, two spellings,
    // and a caller matching on one must not be told it is the other.
    let variant = lines.next().unwrap_or_default().trim_start_matches('!').trim_end_matches(':');
    let mut out = format!("refused: {variant}\n  {meaning}");
    for field in lines {
        out.push_str("\n  ");
        out.push_str(field);
    }
    out.push_str("\n  remedy: ");
    out.push_str(remedy);
    Ok(out)
}

/// Prints an outcome as a table, or as the refusal it is.
fn print_outcome(outcome: &ToolOutcome) -> Result<(), String> {
    match *outcome {
        ToolOutcome::Refusal { ref reason } => println!("{}", render_refusal(reason)?),
        ToolOutcome::Answer {
            ref provenance,
            ref rows,
        } => {
            println!("-- definitions {} {}", provenance.version(), provenance.digest().as_str());
            println!("{}", rows.columns().join("\t"));
            for row in rows.rows() {
                let cells: Vec<String> = row.iter().map(Value::render).collect();
                println!("{}", cells.join("\t"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use sutura_domain::model::{DimensionName, MetricName};
    use sutura_domain::query::{MAX_RANGE_DAYS, RefusalReason};

    use super::{catalog_prose, prompt_inputs, render_refusal};

    /// The two spellings of one decision agree, and this crate is the only place that can say so.
    ///
    /// `sutura_config` parses the word an operator wrote and `sutura_app` owns the type that acts on
    /// it, and neither crate can see the other - which is what keeps a driving port from being owned
    /// by a caller. So the claim *a surface echoing the setting echoes the operator's own word* has
    /// its mechanism here, in the one member that depends on both, rather than in a comment on
    /// either side.
    ///
    /// **What this loop proves is narrower than it reads, and the narrower claim is the true one:**
    /// the two spellings agree for every name currently offered to an operator. It walks
    /// `sutura_config::CatalogProse::NAMES`, which is hand-written, and `parse` has a `_ =>` arm - so
    /// nothing here grows when the enum does. *A third variant cannot be added on one side alone* is
    /// held by the exhaustive match in [`catalog_prose`], as a compile error, and by nothing else.
    #[test]
    fn the_two_spellings_of_the_prose_setting_are_one_vocabulary() {
        for name in sutura_config::CatalogProse::NAMES {
            let configured = sutura_config::CatalogProse::parse(name).expect("an accepted spelling parses");
            assert_eq!(catalog_prose(configured).as_str(), configured.as_str(), "{name}");
        }
    }

    #[test]
    fn the_prompt_settings_reach_the_renderer() {
        // The point of the whole configuration group: what an operator wrote down is what the
        // rendered prompt is built from. Both keys, both directions, and no process environment
        // involved - `PromptSettings` is constructed directly so this stays hermetic.
        let (prose, instructions) = prompt_inputs(&sutura_config::PromptSettings::new(None, sutura_config::CatalogProse::Quoted))
            .expect("no operator file is not an error");
        assert_eq!(prose, sutura_app::prompt::CatalogProse::Quoted);
        assert!(instructions.is_none());

        let (prose, _) = prompt_inputs(&sutura_config::PromptSettings::new(
            None,
            sutura_config::CatalogProse::Omitted,
        ))
        .expect("no operator file is not an error");
        assert_eq!(prose, sutura_app::prompt::CatalogProse::Omitted);
    }

    #[test]
    fn a_configured_instructions_file_that_is_not_there_is_an_error_and_not_a_missing_section() {
        // The divergence from the implementation this prompt is modelled on, asserted. That one
        // omits its `instructions.md` in silence when the file is absent, which is right for a
        // CONVENTION. Here a path was written down, so silence would serve a document that claims
        // to carry the operator's rules and does not.
        let configured = sutura_config::InstructionsFile::parse("/nowhere/house-rules.md").expect("a path is a path");
        let error = prompt_inputs(&sutura_config::PromptSettings::new(
            Some(configured),
            sutura_config::CatalogProse::Quoted,
        ))
        .expect_err("a configured file that cannot be read is an error");
        assert!(error.contains("/nowhere/house-rules.md"), "{error}");
        assert!(error.contains("remove the key"), "the error does not say what to do: {error}");
    }

    #[test]
    fn the_operator_text_is_read_from_the_configured_path() {
        // The other half, so the assertion above is not merely "reading a missing file fails". The
        // scratch directory is named after the process, which is the shape the catalog adapter's own
        // filesystem tests use: `CARGO_TARGET_TMPDIR` is defined for an integration target and not
        // for a unit test in `src/`.
        let dir = std::env::temp_dir().join(format!("sutura-cli-prompt-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).expect("a scratch directory is creatable");
        let path = dir.join("house-rules.md");
        std::fs::write(&path, "Prefer the month grain.\n").expect("a scratch file is writable");
        let configured = sutura_config::InstructionsFile::parse(path.to_string_lossy().as_ref()).expect("a path is a path");
        let (_, instructions) = prompt_inputs(&sutura_config::PromptSettings::new(
            Some(configured),
            sutura_config::CatalogProse::Quoted,
        ))
        .expect("a readable file is read");
        assert_eq!(instructions.as_deref(), Some("Prefer the month grain.\n"));
        drop(std::fs::remove_dir_all(&dir));
    }

    #[test]
    fn instructions_at_the_cap_load_and_one_byte_over_refuses_before_rendering() {
        let dir = std::env::temp_dir().join(format!("sutura-cli-prompt-bound-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        let path = dir.join("instructions.md");
        let configured = sutura_config::InstructionsFile::parse(path.to_string_lossy().as_ref()).expect("path");
        let settings = sutura_config::PromptSettings::new(Some(configured), sutura_config::CatalogProse::Quoted);
        let at_cap = "x".repeat(32 * 1024);
        std::fs::write(&path, &at_cap).expect("at-cap file");
        let (_, loaded) = prompt_inputs(&settings).expect("at-cap instructions load");
        assert_eq!(loaded.as_deref(), Some(at_cap.as_str()));

        std::fs::write(&path, format!("{at_cap}x")).expect("over-cap file");
        let error = prompt_inputs(&settings).expect_err("over-cap instructions refuse");
        assert!(error.contains("prompt.instructions_file"), "{error}");
        assert!(error.contains("32769"), "{error}");
        assert!(error.contains("32768"), "{error}");
        drop(std::fs::remove_dir_all(&dir));
    }

    #[test]
    fn a_configured_instructions_limit_reaches_the_file_read() {
        let dir = std::env::temp_dir().join(format!("sutura-cli-prompt-custom-bound-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        let path = dir.join("instructions.md");
        std::fs::write(&path, "x".repeat(65)).expect("instructions file");
        let overlay = format!(
            "prompt:\n  instructions_file: {}\n  instructions_max_bytes: 64\n",
            path.display()
        );
        let settings = sutura_config::Settings::load(
            &sutura_config::Sources::defaults(sutura_config::Environment::Development).with_overlay(overlay),
        )
        .expect("configured limit loads");
        let error = prompt_inputs(settings.prompt()).expect_err("one byte above the configured cap refuses");
        assert!(error.contains("prompt.instructions_file"), "{error}");
        assert!(error.contains("65"), "{error}");
        assert!(error.contains("64"), "{error}");
        drop(std::fs::remove_dir_all(&dir));
    }

    #[test]
    fn an_oversized_instructions_file_reads_only_one_byte_past_the_cap() {
        let dir = std::env::temp_dir().join(format!("sutura-cli-prompt-read-probe-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        let path = dir.join("instructions.md");
        std::fs::write(&path, "x".repeat(128)).expect("oversized instructions file");
        let configured = sutura_config::InstructionsFile::parse(path.to_string_lossy().as_ref()).expect("path");
        let settings = sutura_config::PromptSettings::with_max_bytes(
            Some(configured),
            sutura_config::InstructionsMaxBytes::parse(64).expect("valid cap"),
            sutura_config::CatalogProse::Quoted,
        );
        let error = prompt_inputs(&settings).expect_err("oversized instructions refuse");
        assert!(error.contains("at least 65 bytes"), "{error}");
        assert!(!error.contains("128 bytes"), "the read passed its bound: {error}");
        drop(std::fs::remove_dir_all(&dir));
    }

    #[test]
    fn a_refused_question_is_printed_as_a_sentence_and_a_remedy_and_not_as_a_debug_dump() {
        // THE BUG. Both refusal paths - `compile` and `query` - printed `refused: {reason:?}`, so what
        // a person got for a governance decision was
        // `DimensionValueNotAllowed { metric: MetricName("recurring_revenue"), .. }`: the variant's
        // name, the newtype wrappers, and nothing about what to do next. Two renderings of this exact
        // set already existed in the workspace, which is what makes it a duplication bug rather than a
        // missing feature.
        //
        // Asserted against `sutura_app::prompt::guidance` rather than against pasted text, on purpose:
        // a copy of the wording here would be the fourth one, and would let this test pass while the
        // command and the prompt disagreed.
        let reason = RefusalReason::DimensionValueNotAllowed {
            metric: MetricName::parse("recurring_revenue").expect("a test metric is a metric"),
            dimension: DimensionName::parse("region").expect("a test dimension is a dimension"),
        };
        let rendered = render_refusal(&reason).expect("a refusal renders");
        let (meaning, remedy) = sutura_app::prompt::guidance(&reason);
        assert!(rendered.contains(meaning), "the sentence is missing:\n{rendered}");
        assert!(rendered.contains(remedy), "the remedy is missing:\n{rendered}");
        // The variant survives as the identity a client branches on, and the newtype wrappers around
        // it do not: `MetricName("..")` in the output is the `Debug` dump coming back.
        assert!(rendered.starts_with("refused: DimensionValueNotAllowed\n"), "{rendered}");
        assert!(!rendered.contains("MetricName("), "the Debug dump is back:\n{rendered}");
    }

    #[test]
    fn the_whole_block_is_pinned_including_the_day_counts_a_split_is_computed_from() {
        // The layout, end to end, and the reason the typed fields are kept rather than replaced by
        // the sentence: `TimeRangeTooLong`'s remedy tells the caller the refusal carries both day
        // counts so the split can be computed rather than guessed, so a rendering that printed only
        // the sentence and the remedy would leave that remedy pointing at nothing.
        //
        // `assert_eq!` over the whole string rather than four `contains` calls, deliberately. The
        // `Debug` dump this replaced ALSO contains `days: 3652058` and `limit: 3653` - it is
        // `TimeRangeTooLong { days: 3652058, limit: 3653 }` - so a test built from `contains` on the
        // fields passes against the bug it exists to catch. The expected text is assembled from
        // `guidance` for the same reason the test above is: the wording is not copied here.
        let reason = RefusalReason::TimeRangeTooLong {
            days: 3_652_058,
            limit: MAX_RANGE_DAYS,
        };
        let (meaning, remedy) = sutura_app::prompt::guidance(&reason);
        assert_eq!(
            render_refusal(&reason).expect("a refusal renders"),
            format!("refused: TimeRangeTooLong\n  {meaning}\n  days: 3652058\n  limit: {MAX_RANGE_DAYS}\n  remedy: {remedy}")
        );
    }
}
