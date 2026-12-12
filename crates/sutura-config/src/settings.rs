//! The resolved configuration, and the combinations this service refuses to start with.
//!
//! Two halves, and keeping them apart is the design. [`Settings::parse`] turns a raw tree into
//! typed values, so a malformed value is a parse error naming the key. [`Settings::refusals`] then
//! asks a different question - not "is this value well formed" but "is this deployment one we are
//! willing to serve" - and its answers are the security posture in [`NotFitToServe`].
//!
//! The second half exists because the first cannot express it. Every field of a refused
//! configuration is individually valid: `0.0.0.0` is an address, `false` is a boolean, an absent
//! token is an absent token. What is wrong is the *combination*, and a combination has no
//! constructor to hide behind.
//!
//! **The refusals are checked against the loaded value and not against a file.** The environment
//! layer is applied last, so a variable beats whatever the production file said - which means a
//! check that read the file would be checking something the process is not running on.

use std::collections::BTreeMap;
use std::path::PathBuf;

use sutura_domain::model::SourceName;
use sutura_domain::plan::{Ceilings, FederatedRowCeiling, PlanCeilings, RowCeiling};
use sutura_domain::source::{ImpersonationCapability, host_is_loopback};

use crate::api::ApiSettings;
use crate::catalog::Catalogs;
use crate::environment::Environment;
use crate::governance::SpendBudget;
use crate::limits::RateLimitSettings;
use crate::prompt::PromptSettings;
use crate::raw::RawSettings;
use crate::runtime::RuntimeSettings;
use crate::security::{DeploymentIdentity, SecuritySettings};
use crate::server::{ServerRole, ServerSettings};
use crate::sources::SourceRegistry;
use crate::telemetry::TelemetrySettings;

/// The variable that chooses the deployment environment.
///
/// One name, exported so a startup message and the documentation cannot disagree about it.
pub const ENVIRONMENT_VARIABLE: &str = "SUTURA_ENVIRONMENT";

/// The variable that points at the configuration directory a load layers files from.
///
/// **One name, because both `sutura query`/`sutura mcp` and `sutura serve` read it and neither may own it** - exported for the same reason
/// [`ENVIRONMENT_VARIABLE`] is, so a startup message, a command's `--help` and the documentation
/// cannot disagree about a name none of them owns.
pub const CONFIG_DIR_VARIABLE: &str = "SUTURA_CONFIG_DIR";

/// The prefix every configuration variable carries, and the separator between key segments.
///
/// `SUTURA__SERVER__PORT` sets `server.port`. Two underscores for both, so a key segment that
/// itself contains an underscore - `access_token`, `max_body_bytes` - needs no escaping.
pub const VARIABLE_PREFIX: &str = "SUTURA";
/// The separator between nested key segments in a configuration variable name.
pub const VARIABLE_SEPARATOR: &str = "__";

pub use error::SettingsError;
pub(crate) use layers::read;
pub use layers::{ConfigLayers, SettingsLoadError};
pub use posture::{NotFitToServe, TokenRequiredBy};

/// The built-in defaults, embedded so a missing file cannot become a posture nobody chose.
const DEFAULTS: &str = include_str!("defaults.yaml");

/// Where a load reads from.
///
/// A value rather than a set of arguments, for one reason: the process environment is global, and
/// `std::env::set_var` is `unsafe` in this edition - so a test that wanted to exercise the variable
/// layer by setting variables could not be written under this crate's root `forbid(unsafe_code)`. Supplying the
/// variables as a map makes that layer a pure function of its input, and
/// [`Sources::from_process_environment`] is the one place that reads the real environment.
#[derive(Debug, Clone)]
pub struct Sources {
    environment: Environment,
    directory: Option<PathBuf>,
    overlay: Option<String>,
    variables: Option<BTreeMap<String, String>>,
}

impl Sources {
    /// The defaults for `environment`, and nothing else.
    ///
    /// No files and no variables. This is what a test starts from, and what the documentation examples describe.
    #[inline]
    pub const fn defaults(environment: Environment) -> Self {
        Self {
            environment,
            directory: None,
            overlay: None,
            variables: Some(BTreeMap::new()),
        }
    }

    /// The defaults, a configuration directory, and the real process environment.
    ///
    /// What the binary calls.
    #[inline]
    pub const fn from_process_environment(environment: Environment, directory: Option<PathBuf>) -> Self {
        Self {
            environment,
            directory,
            overlay: None,
            variables: None,
        }
    }

    /// Layers a YAML document on top of the defaults.
    ///
    /// The same position a deployment's own file occupies, supplied as text. This is how the
    /// refusal tests build a production configuration without a filesystem.
    #[must_use]
    pub fn with_overlay(mut self, yaml: impl Into<String>) -> Self {
        self.overlay = Some(yaml.into());
        self
    }

    /// Layers explicit variables instead of the process environment.
    #[must_use]
    pub fn with_variables(mut self, variables: BTreeMap<String, String>) -> Self {
        self.variables = Some(variables);
        self
    }

    /// Layers the files in a configuration directory: `base.yaml`, then `<environment>.yaml`.
    ///
    /// The counterpart to [`Self::with_overlay`] for a real directory: it leaves the variable
    /// layer alone, so a caller that started from [`Self::defaults`] keeps the empty variable map
    /// and a `SUTURA__*` in a developer's shell cannot change what the files resolve to.
    #[must_use]
    pub fn with_directory(mut self, directory: PathBuf) -> Self {
        self.directory = Some(directory);
        self
    }

    #[inline]
    pub const fn environment(&self) -> Environment {
        self.environment
    }
}

/// Reads the deployment environment from the process.
///
/// Absent means [`Environment::Development`]: a developer running the binary with no environment
/// set is on a laptop, and the permissive default is safe there precisely because the other
/// defaults are loopback-only. An environment that is *present and unrecognised* is an error and
/// never falls back, because falling back would select the permissive branch of five decisions.
pub fn environment_from_process() -> Result<Environment, SettingsError> {
    match std::env::var(ENVIRONMENT_VARIABLE) {
        Ok(raw) => Environment::parse(raw).map_err(|cause| SettingsError::Environment { cause }),
        Err(std::env::VarError::NotPresent) => Ok(Environment::Development),
        Err(std::env::VarError::NotUnicode(_)) => Err(SettingsError::EnvironmentNotUnicode),
    }
}

/// Reads the configuration directory from the process, if one was named.
///
/// **An empty value is the same as an absent one, deliberately.** A container platform that
/// templates `SUTURA_CONFIG_DIR` from an unset field sets it to the empty string, and
/// `PathBuf::from("")` layers `base.yaml` relative to whatever the working directory happens to be -
/// which is a file nobody wrote resolving somewhere nobody chose. The absence is the safe reading:
/// the embedded defaults are complete.
///
/// Not fallible, and that is not a shortcut: unlike [`environment_from_process`] there is no
/// permissive branch to fall into. A non-Unicode path is still a path this process can open, so it
/// is carried through as an `OsString` rather than refused.
#[must_use]
pub fn config_dir_from_process() -> Option<PathBuf> {
    std::env::var_os(CONFIG_DIR_VARIABLE)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The whole resolved configuration.
///
/// `Clone` because it is held in the request state, and every field is either `Copy` or a small
/// owned value. `Debug` is safe to log in full: the only credential-shaped field is held in
/// [`sutura_domain::identity::Secret`], whose `Debug` redacts, and a test in [`crate::security`]
/// asserts that at struct depth. A catalog endpoint, an inbound URL, a delegation token endpoint or a
/// source host carrying an `@` - userinfo, however a URL parser splits it - is refused before a `Settings` exists.
/// The limit: a secret with no `@`, such as one written into a path, is printed.
#[derive(Debug, Clone)]
pub struct Settings {
    layers: ConfigLayers,
    environment: Environment,
    server: ServerSettings,
    security: SecuritySettings,
    rate_limit: RateLimitSettings,
    telemetry: TelemetrySettings,
    api: ApiSettings,
    catalogs: Catalogs,
    runtime: RuntimeSettings,
    prompt: PromptSettings,
    tools: crate::tools::ToolsSettings,
    sources: SourceRegistry,
    spend_budget: Option<SpendBudget>,
    row_ceiling: RowCeiling,
    federated_row_ceiling: FederatedRowCeiling,
    plan_ceilings: PlanCeilings,
}

impl Settings {
    /// The destinations every Google API request is composed with.
    #[must_use]
    pub const fn google_endpoints(&self) -> &crate::google_endpoints::GoogleEndpoints {
        self.sources.google_endpoints()
    }

    /// Reads every source, parses the result, and refuses a deployment it will not serve.
    ///
    /// The order is the contract: defaults, then `<dir>/base.yaml`, then
    /// `<dir>/<environment>.yaml`, then the variables. Later beats earlier, so a variable is the
    /// last word - which is exactly why [`Self::refusals`] runs on the parsed result rather than
    /// on any one layer.
    pub fn load(sources: &Sources) -> Result<Self, SettingsLoadError> {
        let (raw, layers) = read(sources)?;
        // At most two paths: retain file context if parsing fails without cloning settings.
        let settings =
            Self::parse(&raw, sources.environment, layers.clone()).map_err(|reason| SettingsLoadError::new(layers, reason))?;
        let refusals = settings.refusals();
        if refusals.is_empty() {
            Ok(settings)
        } else {
            Err(SettingsLoadError::new(
                settings.layers,
                SettingsError::NotFitToServe { refusals },
            ))
        }
    }

    /// Turns a raw tree into typed values.
    ///
    /// Private: the raw shapes are private, so there is no way to call this with anything other
    /// than what [`read`] produced. That is what makes [`Self::load`] the only door in, and
    /// therefore what makes the refusal check unskippable.
    fn parse(raw: &RawSettings, environment: Environment, layers: ConfigLayers) -> Result<Self, SettingsError> {
        // Security before sources, and the order is a dependency rather than a habit: a shared source
        // in single-user mode borrows the mode's own declaration as its acknowledgement, so the mode
        // has to be parsed before the entry that may read it.
        let security = parse::parse_security(raw)?;
        let mut sources = parse::parse_sources(raw, security.identity(), security.inbound())?;
        let mut catalogs = catalogs::parse_catalogs(raw, &sources)?;
        // One effective list per alias: whichever of the catalog and the source wrote one, and both
        // only when they hold the same patterns.
        for catalog in catalogs.each_mut() {
            let name = catalog.name().clone();
            let Some(foundry) = catalog.foundry_mut() else {
                continue;
            };
            match foundry.written_exclusions() {
                Some(exclusions) => crate::sources::foundry::exclude_object_types(&mut sources, &name, exclusions)
                    .map_err(|cause| SettingsError::Sources { cause })?,
                None => {
                    if let Some(exclusions) = crate::sources::foundry::written_exclusions(&sources, &name) {
                        foundry.adopt_exclusions(exclusions);
                    }
                }
            }
        }
        Ok(Self {
            layers,
            environment,
            server: parse::parse_server(raw)?,
            security,
            rate_limit: parse::parse_rate_limit(raw, environment)?,
            telemetry: parse::parse_telemetry(raw, environment)?,
            api: ApiSettings::new(
                raw.api.docs.unwrap_or_else(|| ApiSettings::docs_default_for(environment)),
                raw.api.docs.is_some(),
            ),
            catalogs,
            runtime: parse::parse_runtime(raw)?,
            prompt: parse::parse_prompt(raw)?,
            tools: parse::parse_tools(raw)?,
            spend_budget: parse::parse_spend_budget(raw)?,
            row_ceiling: parse::parse_row_ceiling(raw)?,
            federated_row_ceiling: parse::parse_federated_row_ceiling(raw)?,
            plan_ceilings: parse::parse_plan_ceilings(raw)?,
            sources,
        })
    }

    /// The tool surface's own settings - which capability beside the certified one this deployment turned on.
    #[inline]
    #[must_use]
    pub const fn tools(&self) -> &crate::tools::ToolsSettings {
        &self.tools
    }

    /// Every reason this deployment will not be served, or an empty list.
    ///
    /// Public and side-effect-free, so a test can assert on the set and a startup message can
    /// print all of it. It is called by [`Self::load`], so a caller cannot obtain a `Settings`
    /// that has not been through it - the method is exposed for inspection, not as the gate.
    #[must_use]
    pub fn refusals(&self) -> Vec<NotFitToServe> {
        let mut refusals = Vec::new();
        let bind = self.server.bind();
        let off_host = self.reachable_off_host();

        // The bind alone, not `off_host`: what this records is the cleartext hop in front of THIS
        // listener, and on a loopback bind that hop is loopback whatever forwards to it.
        if !bind.is_loopback() && !self.security.tls_termination().is_declared() {
            // The key the refusal names, and the layer that supplied it. `layers` retained the
            // provenance `read` used to drop, so the operator is told WHICH variable or file set
            // the off-host bind rather than being handed the list of candidates #386 left them.
            let origin = self
                .layers
                .origin_of("server.host")
                .map_or_else(|| String::from("embedded defaults"), |o| o.describe("server.host"));
            refusals.push(NotFitToServe::TlsTerminationUndeclared { bind, origin });
        }
        refusals.extend(self.tls_refusals());
        refusals.extend(self.keying_refusals());
        refusals.extend(self.identity_refusals());
        refusals.extend(delegation::hop_refusals(self.security.inbound(), &self.sources));
        refusals.extend(admission::verifier_refusals(self.security.inbound()));
        refusals.extend(admission::source_refusals(self.security.inbound(), &self.sources));
        refusals.extend(posture::workers_wait_refusal(&self.server));
        refusals.extend(posture::run_sql_multi_user_refusal(
            &self.tools,
            self.security.identity(),
            &self.sources,
        ));
        refusals.extend(posture::run_sql_source_refusals(&self.tools, self.run_sql_refusal_only()));
        refusals.extend(self.spend_refusals());
        refusals.extend(self.credential_refusals(off_host));
        if self.server.agent_surface_enabled() {
            refusals.extend(self.agent_surface_refusals());
        }
        if self.server.flight_surface_enabled() {
            refusals.extend(self.flight_surface_refusals());
        }
        refusals.extend(role::worker_refusals(self));
        refusals.extend(role::declared_node_refusals(self));
        refusals.extend(role::reading_node_refusals(self));
        refusals.extend(role::hash_bucket_refusals(self));
        refusals.extend(role::flashback_split_refusals(self));
        // Keyed exactly like `metrics_refusals` below it: an unbounded caller is an unbounded
        // aggregate over the same history whether the deployment is labelled `production` or is
        // simply reachable from other hosts. `EphemeralPortInProduction` stays production-only -
        // port 0 off-host is the normal read-the-port-back shape a test uses.
        if (off_host || self.environment.is_production()) && !self.rate_limit.enabled() {
            refusals.push(NotFitToServe::RateLimitingDisabled {
                because: if self.environment.is_production() {
                    TokenRequiredBy::Production
                } else {
                    TokenRequiredBy::OffHost
                },
            });
        }
        if self.environment.is_production() && bind.port() == 0 {
            refusals.push(NotFitToServe::EphemeralPortInProduction);
        }
        refusals
    }

    /// Everything wrong with the TLS declaration and the material that goes with it.
    ///
    /// Split out of [`Self::refusals`] so each half stays under the complexity threshold, and
    /// because these three are one question asked three ways: does the declaration, the material
    /// and the binary agree about who terminates the connection?
    fn tls_refusals(&self) -> Vec<NotFitToServe> {
        let mut refusals = Vec::new();
        let declared = self.security.tls_termination();
        let material = self.server.tls();
        if declared.terminates_here() {
            if material.is_none() {
                refusals.push(NotFitToServe::InProcessTlsWithoutMaterial);
            }
            // `cfg!` rather than `#[cfg]`, so both arms are compiled and neither can rot: the
            // refusal is a value either way and only the boolean changes.
            if !cfg!(feature = "tls") {
                refusals.push(NotFitToServe::InProcessTlsNotCompiledIn);
            }
        } else if material.is_some() {
            refusals.push(NotFitToServe::TlsMaterialWithoutInProcessTermination {
                declared: declared.as_str(),
            });
        }
        refusals
    }

    /// Everything wrong with who this deployment says its queries run as.
    ///
    /// **This is the half of the boot check configuration can see, and only that half.** It reads the
    /// declared mode and the per-source acknowledgements - a parsed tree, nothing else - and returns
    /// typed refusals naming the source to change. Whether the *linked adapter* can carry a per-subject
    /// credential at all is a property of the build, so it is checked in the composition root beside
    /// `open_engine` and not here; and neither half belongs in `verify_and_validate`, which re-runs
    /// anchors and would be re-running a configuration check whose inputs a catalog reload cannot change.
    fn identity_refusals(&self) -> Vec<NotFitToServe> {
        let mut refusals = Vec::new();
        if self.sources.is_empty() {
            return refusals;
        }
        let Some(mode) = self.security.identity() else {
            // No mode, so there is no rule to apply per source: the missing declaration is the whole
            // finding, and listing every shared source underneath it would be noise on top of the one
            // thing to fix.
            refusals.push(NotFitToServe::DeploymentIdentityUndeclared {
                count: self.sources.count(),
            });
            return refusals;
        };
        if !mode.needs_per_source_acknowledgement() {
            return refusals;
        }
        // In multi-user mode a shared source's witness has to come from its own entry, so a source that
        // parsed with no identity at all is exactly the unacknowledged case - `SourceRegistry::parse`
        // had no other witness to reach for.
        for (alias, source) in self.sources.each() {
            if source.identity().is_none() {
                refusals.push(NotFitToServe::SharedSourceNotAcknowledged { alias: alias.clone() });
            }
        }
        refusals
    }

    /// Why this deployment may not serve a mounted `/mcp`, or an empty list - see
    /// [`NotFitToServe::AgentSurfaceWithoutInboundIdentity`] and
    /// [`NotFitToServe::AgentSurfaceOverAnImpersonatingSource`].
    ///
    /// **One predicate, two call sites.** [`Self::refusals`] asks it where
    /// `server.agent_surface.enabled` is set, and `sutura_http`'s assembly asks it again for any
    /// mounted agent surface, because no type ties the mount a composition root attaches to that
    /// switch. Public and side-effect-free for that second caller.
    ///
    /// The guard condition is stated here even though `AccessTokenRequired` and
    /// `RateLimitingDisabled` refuse the same off-host shapes today, so this rule does not depend on
    /// those two staying as they are. Off-host is `reachable_off_host`, the one predicate those two
    /// ask too, so `/v1` and `/mcp` cannot disagree about it.
    #[must_use]
    pub fn agent_surface_refusals(&self) -> Vec<NotFitToServe> {
        if !self.security.inbound().is_empty() {
            return Vec::new();
        }
        let mut refusals = Vec::new();
        let single_user = matches!(self.security.identity(), Some(DeploymentIdentity::StaticCredentials { .. }));
        let guarded = !self.reachable_off_host() || (self.security.access_token().is_some() && self.rate_limit.enabled());
        if !(single_user && guarded) {
            refusals.push(NotFitToServe::AgentSurfaceWithoutInboundIdentity);
        }
        refusals.extend(
            self.impersonating_sources()
                .map(|alias| NotFitToServe::AgentSurfaceOverAnImpersonatingSource { alias: alias.clone() }),
        );
        refusals
    }

    /// Why the Flight surface may not start - see [`NotFitToServe::FlightSurfaceWithoutDirectInbound`].
    #[must_use]
    pub fn flight_surface_refusals(&self) -> Vec<NotFitToServe> {
        posture::flight_surface_refusals(self.security.inbound())
    }

    /// Why `/v1` may not start with no `security.inbound` on this deployment, or an empty list - see
    /// [`NotFitToServe::QuerySurfaceWithoutInboundIdentity`] and
    /// [`NotFitToServe::QuerySurfaceOverAnImpersonatingSource`].
    ///
    /// Not in [`Self::refusals`], because no key mounts `/v1`: every command that loads settings
    /// would be refused by it. `sutura serve` asks it where it starts `/v1` with no inbound block. It
    /// does not read that block, so asked of a deployment that declares one it still refuses. Only
    /// the mode is asked: an off-host `/v1` is already refused without the deployment token and the
    /// limiter.
    #[must_use]
    pub fn query_surface_refusals(&self) -> Vec<NotFitToServe> {
        let mut refusals = Vec::new();
        if !matches!(self.security.identity(), Some(DeploymentIdentity::StaticCredentials { .. })) {
            refusals.push(NotFitToServe::QuerySurfaceWithoutInboundIdentity);
        }
        refusals.extend(
            self.impersonating_sources()
                .map(|alias| NotFitToServe::QuerySurfaceOverAnImpersonatingSource { alias: alias.clone() }),
        );
        refusals
    }

    /// The sources whose posture only an adapter with a place for a subject can deliver, so each
    /// needs a verified subject. `deliverable_by` is exhaustive over the posture, so a third posture
    /// cannot fall through.
    fn impersonating_sources(&self) -> impl Iterator<Item = &SourceName> {
        self.sources
            .each()
            .filter(|(alias, source)| {
                source.posture().is_some_and(|posture| {
                    posture
                        .deliverable_by(ImpersonationCapability::NoPlaceForASubject, alias)
                        .is_err()
                })
            })
            .map(|(alias, _)| alias)
    }

    /// Whether callers can arrive from beyond this host, asked by every refusal that guards a surface
    /// against them: `AccessTokenRequired`, `MetricsTokenRequired`, `RateLimitingDisabled` and
    /// [`Self::agent_surface_refusals`].
    ///
    /// A non-loopback bind, a declared `rate_limit.trusted_proxies` hop, a `security.tls_termination`
    /// that names a terminator other than this process, or a `server.allowed_hosts` entry that
    /// `host_is_loopback` does not accept - each alone says callers arrive from elsewhere, whatever
    /// the bind is. A name is not an address, so `localhost` counts. **The limit:** it reads what the
    /// operator declared, so a hop the configuration does not name is outside it.
    fn reachable_off_host(&self) -> bool {
        let tls = self.security.tls_termination();
        !self.server.bind().is_loopback()
            || !self.rate_limit.trusted_proxies().is_empty()
            || (tls.is_declared() && !tls.terminates_here())
            || self
                .server
                .allowed_hosts()
                .iter()
                .any(|host| !host_is_loopback(host.as_str()))
    }

    /// Every `bigquery` source a declared spend ceiling would not bound - see [`NotFitToServe::UnpricedSourceUnderSpendCeiling`].
    fn spend_refusals(&self) -> Vec<NotFitToServe> {
        if self.spend_budget.is_none() {
            return Vec::new();
        }
        self.sources
            .each()
            .filter(|&(_, source)| source.kind() == crate::sources::SourceKind::BigQuery)
            .map(|(alias, _)| NotFitToServe::UnpricedSourceUnderSpendCeiling { alias: alias.clone() })
            .collect()
    }

    /// Everything wrong with what a request has to present, and with where it presents it.
    ///
    /// **Two rules that used to be one, and separating them is the change.** The deployment token was
    /// required whenever the service was reachable off-host or was in production, because the
    /// alternative was an unauthenticated way to read whatever the process can read. That argument is
    /// about there being *no* credential - and a deployment that verifies every caller's own token has
    /// one, per caller, audience-bound and expiring. So the requirement now reads "some credential",
    /// and the message still names which of the two reasons asked for it. A worker serves no `/v1`, so neither asks it.
    fn credential_refusals(&self, off_host: bool) -> Vec<NotFitToServe> {
        let mut refusals = Vec::new();
        let inbound = self.security.inbound();
        if self.security.access_token().is_none() && inbound.is_empty() && self.server.role() == ServerRole::Serving {
            // Two different reasons, and the message says which: an operator whose production
            // deployment refuses should not have to work out whether it was the bind or the
            // environment that asked for the token.
            if self.environment.is_production() {
                refusals.push(NotFitToServe::AccessTokenRequired {
                    because: TokenRequiredBy::Production,
                });
            } else if off_host {
                refusals.push(NotFitToServe::AccessTokenRequired {
                    because: TokenRequiredBy::OffHost,
                });
            }
        }
        // Asked of the requirement rather than of the variant, so a mode added later that also lands
        // in `Authorization` cannot slip past this.
        if self.security.access_token().is_some() && inbound.iter().any(crate::InboundVerifier::reads_the_authorization_header) {
            refusals.push(NotFitToServe::DeploymentTokenSharesTheHeader);
        }
        // The metrics token is a SECOND credential for a DIFFERENT surface, and the separation
        // `docs/adr/0015` Decision 1 exists for. Three rules, each a silent collapse otherwise.
        refusals.extend(self.metrics_refusals(off_host));
        refusals
    }

    /// Everything wrong with the metrics credential's separation, or none of it.
    ///
    /// `docs/adr/0015` Decision 1: the metrics endpoint is gated by its own token, never the
    /// deployment's, so a scrape cannot interrogate the business. Three startup refusals each
    /// prevent a silent collapse of that separation.
    fn metrics_refusals(&self, off_host: bool) -> Vec<NotFitToServe> {
        let mut refusals = Vec::new();
        let Some(metrics) = self.security.metrics_token() else {
            // The metrics endpoint is always mounted on the one listener, so a deployment that is
            // reachable off-host or is production has an unauthenticated way to read its counters.
            // The same argument `AccessTokenRequired` makes for the API applies to whatever the
            // process can read, which for `/metrics` is the deployment's own counters.
            if off_host || self.environment.is_production() {
                refusals.push(NotFitToServe::MetricsTokenRequired {
                    because: if self.environment.is_production() {
                        TokenRequiredBy::Production
                    } else {
                        TokenRequiredBy::OffHost
                    },
                });
            }
            return refusals;
        };
        // Collision: one token gating both surfaces is the exact privilege escalation the
        // separation exists to prevent, and nothing at runtime would show it.
        if self.security.access_token().is_some_and(|api| api.equals(metrics)) {
            refusals.push(NotFitToServe::MetricsTokenSharesTheApiToken);
        }
        refusals
    }

    /// Everything wrong with what a rate-limit bucket would be keyed on.
    fn keying_refusals(&self) -> Vec<NotFitToServe> {
        let mut refusals = Vec::new();
        let proxies = self.rate_limit.trusted_proxies();
        if self.rate_limit.client_address().reads_a_header() {
            if proxies.is_empty() {
                refusals.push(NotFitToServe::ForwardedWithoutTrustedProxies);
            }
        } else if !proxies.is_empty() {
            refusals.push(NotFitToServe::TrustedProxiesWithoutForwarding { count: proxies.len() });
        }
        refusals
    }

    /// Which configuration files this deployment is actually running on.
    ///
    /// Separate from every other accessor here in what it answers: the rest report a resolved value,
    /// and this reports where the values could have come from. A deployment whose configuration
    /// directory is wrong resolves exactly like one that has no directory, so this is the only thing
    /// in a `Settings` that can tell the two apart.
    #[inline]
    pub const fn layers(&self) -> &ConfigLayers {
        &self.layers
    }

    #[inline]
    pub const fn environment(&self) -> Environment {
        self.environment
    }

    #[inline]
    pub const fn server(&self) -> &ServerSettings {
        &self.server
    }

    #[inline]
    pub const fn security(&self) -> &SecuritySettings {
        &self.security
    }

    #[inline]
    pub const fn rate_limit(&self) -> &RateLimitSettings {
        &self.rate_limit
    }

    #[inline]
    pub const fn telemetry(&self) -> &TelemetrySettings {
        &self.telemetry
    }

    #[inline]
    pub const fn api(&self) -> ApiSettings {
        self.api
    }

    /// The metadata sources this deployment reads, in declaration order.
    #[inline]
    pub const fn catalogs(&self) -> &Catalogs {
        &self.catalogs
    }

    /// Whether `run_sql` is present only to return catalog-derived refusals in a no-source
    /// `DataHub` discovery deployment.
    #[must_use]
    pub fn run_sql_refusal_only(&self) -> bool {
        self.tools.run_sql_enabled()
            && self.tools.run_sql_sources().is_empty()
            && self.sources.each().next().is_none()
            && self.metadata_only_deployment()
    }

    /// Whether all catalogs use discovery mode, with or without explicit database opt-ins.
    #[must_use]
    pub fn metadata_only_deployment(&self) -> bool {
        self.catalogs
            .each()
            .all(|catalog| catalog.kind() == crate::catalog::CatalogKind::Datahub && catalog.metadata_only())
    }

    /// Whether any catalog admits database reads only through explicit bindings.
    #[must_use]
    pub fn uses_database_sources(&self) -> bool {
        self.catalogs.each().any(|catalog| !catalog.database_sources().is_empty())
    }

    /// How much runs at once, how wide the engine is, and how long stopping may take.
    ///
    /// `Copy`, unlike the sections above it: every field is a bound rather than a string, so
    /// returning it by value costs nothing and a caller cannot hold a borrow of the settings for
    /// the life of a query.
    #[inline]
    pub const fn runtime(&self) -> RuntimeSettings {
        self.runtime
    }

    /// The per-replica, in-process spend ceiling, if this deployment configured one.
    ///
    /// `None` is a real answer and not an unset field: `docs/adr/0030` decides that absence means
    /// this replica counts nothing and refuses nothing on this account, which is the behaviour
    /// every deployment had before this key existed.
    #[inline]
    pub const fn spend_budget(&self) -> Option<SpendBudget> {
        self.spend_budget
    }

    /// The `top` row ceiling this deployment certifies over - [`RowCeiling::DEFAULT`] unless
    /// `governance.top_row_ceiling` configured a different one (`github.com/telekom/sutura#777`).
    #[inline]
    pub const fn row_ceiling(&self) -> RowCeiling {
        self.row_ceiling
    }

    /// The most rows a federated answer may return whole - [`FederatedRowCeiling::DEFAULT`] unless
    /// `governance.federated_row_ceiling` configured another, at most [`FederatedRowCeiling::MAX`]
    /// (`github.com/telekom/sutura#828`).
    #[inline]
    pub const fn federated_row_ceiling(&self) -> FederatedRowCeiling {
        self.federated_row_ceiling
    }

    /// Every configured ceiling, as the one value a service is composed with.
    #[inline]
    pub const fn ceilings(&self) -> Ceilings {
        Ceilings::new(self.row_ceiling, self.federated_row_ceiling, self.plan_ceilings)
    }

    /// What goes into the agent-facing system prompt beyond the pinned bundle and the tool list.
    ///
    /// Read by the `prompt` command in `sutura-cli`, which renders what this deployment would hand
    /// an agent. A borrow rather than a copy, unlike [`Self::runtime`]: the operator's path is an
    /// owned value, and nothing in this group is a bound.
    #[inline]
    pub const fn prompt(&self) -> &PromptSettings {
        &self.prompt
    }

    /// The data systems this deployment declared, keyed by the alias a model's `source:` names.
    ///
    /// Read by the composition root, which opens one adapter per entry, hands each the posture its
    /// entry declared, and refuses a deployment whose catalog names a source with no entry here.
    #[inline]
    pub const fn sources(&self) -> &SourceRegistry {
        &self.sources
    }
}

/// Why a configuration could not be turned into settings. Carved out because this file hit the line
/// limit.
mod error;

/// The typed parse of each settings section. Carved out because this file hit the line limit, along
/// the seam this module's own documentation names: the parse is here, the combination checks are there.
mod parse;

/// Reading the inbound-identity declaration. Carved out because this file hit the line limit.
mod inbound;

mod catalogs;
/// Reading the outbound trust declaration. Carved out for the same reason.
mod outbound;

mod admission;
/// The delegation-hop combination checks. Carved out for the same reason.
mod delegation;
mod role;

mod layers;

/// The refusal vocabulary. Carved out for the same reason, along the seam this module's own
/// documentation names: the parse is here, the combination checks are there.
mod posture;

/// Which `SUTURA__*` variables a PROCESS has, for a refusal that has to name them. Carved out
/// because this file hit the line limit again, on the seam the two above use: nothing there parses
/// or refuses anything, it reads an environment and filters names.
mod overlay;

pub use overlay::configuration_variables_from_process;

#[cfg(test)]
mod tests;
