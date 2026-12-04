//! The shapes the configuration sources are read into, before anything is parsed.
//!
//! Private to this crate, and deliberately dull: every field is a primitive, nothing is
//! validated by the settings parser or its checked field types. No raw shape is re-exported.
//! The `config` crate layers the sources before [`crate::Settings::parse`].
//!
//! **No `Debug` derive on a shape holding a secret.** [`RawSource`] holds the credential, password
//! and key *file paths* as plain `String`s, so a `{:?}` on it would print them; a shape that
//! carries none of that - [`RawWorkloadIdentity`], [`RawGovernance`], [`RawSpendCeiling`] - derives
//! `Debug` deliberately, each saying so beside the derive. The redaction lives in
//! [`sutura_domain::identity::Secret`], and the raw tree is converted into types that hold one
//! before anything logs anything. Not deriving `Debug` on [`RawSource`] is what makes that ordering
//! impossible to get wrong there: there is nothing to print. **This is review discipline, not a
//! gate** - nothing here refuses a `Debug` derive added to a secret-holding shape later.
//!
//! **`deny_unknown_fields` at every depth.** A misspelled key is otherwise dropped in silence and
//! the service runs on the default the operator thought they had overridden - which is the same
//! failure the catalog documents use this attribute to prevent, arrived at from the other side. It
//! also means a stray `SUTURA__*` variable is an error naming the key rather than a value nobody
//! reads.
//!
//! **No `environment` field on the top-level tree.** The environment decides *which file* is
//! layered, so a file that could set it would be self-referential. It comes from one place only -
//! the `SUTURA_ENVIRONMENT` variable - and because there is no field for it here,
//! `SUTURA__ENVIRONMENT=production` is an unknown-field error rather than a setting that silently
//! does nothing. A `RawCatalog` entry does carry an `environment` field, but that names the
//! dictionary rows an `rdbms` catalog selects, not the process environment.

use std::collections::{BTreeMap, BTreeSet};

/// The whole tree, as read.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawSettings {
    pub(crate) server: RawServer,
    #[serde(default)]
    pub(crate) google_endpoints: RawGoogleEndpoints,
    #[serde(default)]
    pub(crate) security: RawSecurity,
    pub(crate) rate_limit: RawRateLimit,
    pub(crate) telemetry: RawTelemetry,
    #[serde(default)]
    pub(crate) api: RawApi,
    /// The metadata sources this deployment reads, in declaration order.
    ///
    /// A LIST rather than a map because declaration order is content order for the contribution
    /// manifest; each entry names itself, which is what a reviewer reads and what the manifest
    /// keys on. The empty-list refusal and the duplicate-name check live in
    /// `crate::catalog::Catalogs`.
    #[serde(default)]
    pub(crate) catalogs: Vec<RawCatalog>,
    pub(crate) runtime: RawRuntime,
    #[serde(default)]
    pub(crate) prompt: RawPrompt,
    #[serde(default)]
    pub(crate) tools: RawTools,
    /// Per-replica, in-process resource ceilings. Absent means none of them are configured.
    #[serde(default)]
    pub(crate) governance: RawGovernance,
    /// The data systems this deployment declares, keyed by the alias a model's `source:` names.
    ///
    /// **A map and not a list**, so the key IS the alias and there is one place a source is named. The
    /// duplicate-alias refusal is still real and still needed: a source name is trimmed when it is
    /// parsed, so `local` and `" local"` are two keys in a YAML mapping and one `SourceName`.
    ///
    /// Defaults to empty, and an empty registry is not a refusal here - see
    /// `crate::sources::SourceRegistry`. What refuses a deployment that declared nothing is the
    /// composition root, on the catalog naming a source it has no declaration for.
    #[serde(default)]
    pub(crate) sources: std::collections::BTreeMap<String, RawSource>,
    /// Read by `sutura-operator` alone; a served deployment carries it and reads none of it.
    pub(crate) operator: RawOperator,
}

/// One source's entry.
///
/// `posture` is REQUIRED and has no default, which is the one thing this shape does that a comment
/// could not: identity has no bind address that makes "one identity for every caller" safe to assume,
/// so an entry that declares no posture is a deserialization error naming the key rather than a value
/// somebody has to remember to check.
///
/// `working_set_max_bytes` is deliberately absent, and `deny_unknown_fields` is what makes that a
/// mechanism: the query-wide ceiling lives under `runtime` and nowhere else, so a per-source override
/// is an unknown-key error rather than a number with nothing to bound.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawSource {
    #[serde(default)]
    pub(crate) admitted_by: Option<Vec<String>>,
    /// What kind of data system this is, which decides which adapter opens it.
    ///
    /// Required, with no default. It replaced a comparison against a hard-coded source NAME in the
    /// composition root - see `crate::sources::SourceKind` for why that comparison was right while the
    /// catalog was the only signal and stops being right once the deployment declares each source.
    pub(crate) kind: String,
    /// Where the files behind this source's models live. Required for `kind: files`, and absolute.
    ///
    /// Optional HERE and required by the KIND, which is the shape a per-kind field has to have in one
    /// flat deserialization target: `crate::sources::parse_placement` is what turns "absent" into a
    /// refusal for the kinds that need it, and what refuses it for the kinds that do not.
    #[serde(default)]
    pub(crate) data_dir: Option<String>,
    /// The removed per-source payer, refused at load in favour of `billing`.
    #[serde(default)]
    pub(crate) billing_project: Option<String>,
    /// The removed default dataset, refused at load: a table path names its project and dataset.
    #[serde(default)]
    pub(crate) dataset: Option<String>,
    /// Who a `bigquery` source's jobs are billed to.
    #[serde(default)]
    pub(crate) billing: Option<RawBilling>,
    /// The most one query job on a `bigquery` source may be billed for scanning. Required for
    /// `kind: bigquery`.
    ///
    /// **Required by the parser for `kind: bigquery` - `Option` here because one flat shape covers all
    /// kinds - and with no default, because it is the one bound in this tree that spends money.** A
    /// default would be a number nobody chose standing between a mistyped question and an invoice, and
    /// the two safe defaults are both wrong: a small one refuses ordinary questions on a large table,
    /// and a large one is indistinguishable from no bound. The adapter's own newtype owns the range -
    /// see the composition root, which parses this number at the line that opens the source.
    #[serde(default)]
    pub(crate) max_bytes_billed: Option<u64>,
    /// `shared-service-user` or `impersonation-at-source`. No default.
    /// `shared-service-user` or `impersonation-at-source`. No default.
    pub(crate) posture: String,
    /// The operator's reason for serving this source under one identity for everybody.
    #[serde(default)]
    pub(crate) acknowledged_because: Option<String>,
    /// The identity this source's anchors re-run under. Only for an impersonating source: on a shared
    /// one the verification identity IS the shared identity, and a name here would be read by nothing.
    #[serde(default)]
    pub(crate) verification_identity: Option<String>,
    /// The token-exchange setup this source needs when it is `impersonation-at-source`.
    ///
    /// Required for an impersonating source, refused for any other posture - see
    /// `crate::sources::parse_entry`. It names the Workload Identity Federation provider this
    /// deployment hands a subject's token to.
    #[serde(default)]
    pub(crate) workload_identity: Option<RawWorkloadIdentity>,
    /// The acknowledgement that lets a `direct` deployment present this source's caller's inbound
    /// token to the pool with no delegation hop - see
    /// `crate::sources::workload_identity::InboundTokenAtPool`.
    #[serde(default)]
    pub(crate) inbound_token_at_pool: Option<String>,
    /// The operator's reason for letting a `clickhouse` source's lookup leg be read in hash
    /// buckets - see `sutura_domain::source::HashBucketsDeclared`.
    #[serde(default)]
    pub(crate) hash_buckets_acknowledged_because: Option<String>,
    #[serde(default)]
    pub(crate) unbounded_number: Option<String>,
    /// How this source's lookup legs may be split - see `crate::sources::split::SourceSplit`.
    #[serde(default)]
    pub(crate) split: Option<String>,
    /// The caller's own Google login, brokered by the identity provider - see
    /// `crate::sources::caller_identity`.
    #[serde(default)]
    pub(crate) google_login: Option<RawGoogleLogin>,
    #[serde(default)]
    pub(crate) caller_google_token: Option<RawCallerGoogleToken>,
    /// Domain-wide delegation through one service account - see `crate::sources::caller_identity`.
    #[serde(default)]
    pub(crate) domain_delegation: Option<RawDomainDelegation>,
    /// The removed `clickhouse` subject map, read only so that a configuration still declaring it is
    /// refused naming the key rather than as an unknown one.
    #[serde(default)]
    pub(crate) impersonate: Option<serde::de::IgnoredAny>,
    /// The removed `oracle` allow-list, read only so that a configuration still declaring it is
    /// refused naming the key rather than as an unknown one.
    #[serde(default)]
    pub(crate) subjects: Option<serde::de::IgnoredAny>,
    /// An `oracle` source's token exchange, as ordered hops: required when it is
    /// `impersonation-at-source`, refused otherwise - see `crate::sources::oracle`.
    #[serde(default, deserialize_with = "null_as_empty")]
    pub(crate) delegation: Option<Vec<RawDelegation>>,
    /// The host a `postgres` source dials over TCP. Mutual with `unix_socket`.
    #[serde(default)]
    pub(crate) host: Option<String>,
    /// The unix socket directory a `postgres` source connects through. Mutual with `host`.
    #[serde(default)]
    pub(crate) unix_socket: Option<String>,
    /// The TCP port a `postgres` source dials, when `host` is set.
    #[serde(default)]
    pub(crate) port: Option<u16>,
    /// The database a `postgres` source connects to.
    #[serde(default)]
    pub(crate) database: Option<String>,
    /// The service name an `oracle` source's listener resolves - the path of an EZCONNECT
    /// `host:port/service_name` string. Not a SID, and not a `database`: the key names what it is.
    #[serde(default)]
    pub(crate) service_name: Option<String>,
    /// The base URL of a `cube` source's REST API, `scheme://host[:port]`, with no credentials in it.
    #[serde(default)]
    pub(crate) endpoint: Option<String>,
    /// The absolute path of the file a `cube` source's token is read from at boot.
    #[serde(default)]
    pub(crate) token_file: Option<String>,
    /// The database file a `duckdb` source opens, read-only. A path, so not `database`, which names
    /// a database on a server.
    #[serde(default)]
    pub(crate) database_file: Option<String>,
    /// The role a `postgres` source connects as.
    #[serde(default)]
    pub(crate) user: Option<String>,
    /// The file a `postgres` source's password is read from at boot.
    #[serde(default)]
    pub(crate) password_file: Option<String>,
    /// How the channel to a `postgres` source is secured: `plaintext`, `verified`, or `mutual`.
    #[serde(default)]
    pub(crate) transport_mode: Option<String>,
    /// Oracle native transport requires its own acknowledgement.
    #[serde(default)]
    pub(crate) native_encryption_acknowledged_because: Option<String>,
    /// Oracle legacy logins are a separate opt-in, with a separate acknowledgement.
    #[serde(default)]
    pub(crate) legacy_password_verifier: Option<bool>,
    #[serde(default)]
    pub(crate) legacy_password_verifier_acknowledged_because: Option<String>,
    /// The trust anchors a TLS `postgres` source verifies against: `system` or an absolute PEM path.
    #[serde(default)]
    pub(crate) transport_anchors: Option<String>,
    /// The client certificate a `mutual` `postgres` source presents. Absolute.
    #[serde(default)]
    pub(crate) client_certificate: Option<String>,
    /// The client key a `mutual` `postgres` source presents. Absolute. A secret; never inlined.
    #[serde(default)]
    pub(crate) client_key: Option<String>,
}

/// One source's Workload Identity Federation provider, as read.
///
/// `Debug`/`Clone` because `RawSourceEntry` (which carries the unparsed entry a refuse-anything-raw
/// reader works from) derives both. Neither touches a secret: an audience is not.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawWorkloadIdentity {
    /// The pool a subject's own assertion is federated against - the one value of this block the
    /// transport sends. A workload identity provider resource, such as
    /// `//iam.googleapis.com/projects/{project}/locations/global/workloadIdentityPools/{pool}/providers/{provider}`.
    pub(crate) audience: String,
    /// The issuer the pool trusts, if the operator wrote it - telekom/sutura#817's seam. Present is
    /// REFUSED at boot: the hop that compared it is deleted, so a declaration nothing reads would
    /// be a control that reads as being in place.
    #[serde(default)]
    pub(crate) expected_issuer: Option<String>,
    /// The audience the pool's provider accepts, if the operator wrote it - `expected_issuer`'s
    /// twin on the audience side.
    #[serde(default)]
    pub(crate) expected_audience: Option<String>,
    /// The delegation hops a `direct` deployment runs before this pool will accept its caller, in
    /// order - see `crate::sources::workload_identity::DelegationDeclared`.
    #[serde(default, deserialize_with = "null_as_empty")]
    pub(crate) delegation: Option<Vec<RawDelegation>>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawCallerGoogleToken {
    #[serde(default)]
    pub(crate) acknowledged_because: Option<String>,
}

/// One source's `google_login` block, as read. `client_secret_file` is a PATH. No `audience` key:
/// a Google access token is opaque, so nothing could compare one.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawGoogleLogin {
    pub(crate) token_endpoint: String,
    pub(crate) client_id: String,
    pub(crate) client_secret_file: String,
}

/// One source's `domain_delegation` block, as read. No `scope` key: the job asks for
/// `bigquery.readonly` only, a constant rather than a choice.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawDomainDelegation {
    pub(crate) delegating_account: String,
    /// The only domains a caller is run as. Absent: every verified address. Written with no value:
    /// refused, as an empty list is.
    #[serde(default, deserialize_with = "null_domains_as_empty")]
    pub(crate) address_domains: RawDomains,
}

/// An `address_domains` key, absent or as written.
type RawDomains = Option<Vec<String>>;

/// An `address_domains` key written with no value reads as an empty list rather than as an absent
/// key, so it is refused as the empty list is.
fn null_domains_as_empty<'de, D>(deserializer: D) -> Result<RawDomains, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <RawDomains as serde::Deserialize>::deserialize(deserializer).map(|written| Some(written.unwrap_or_default()))
}

/// A `delegation` key written with no value (`delegation:` or `delegation: null`) reads as an empty
/// list rather than as an absent key, so it is refused as the empty list is.
fn null_as_empty<'de, D>(deserializer: D) -> Result<Hops, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <Hops as serde::Deserialize>::deserialize(deserializer).map(|hops| Some(hops.unwrap_or_default()))
}

/// A `datahub` entry's `platforms` as written: each platform name to its source alias, which may be null.
pub(crate) type RawPlatformMap = BTreeMap<String, Option<String>>;

/// A `platforms` key, absent or as written.
pub(crate) type RawPlatforms = Option<RawPlatformMap>;

/// A `platforms` key written with no value reads as an empty map rather than as an absent key, so it
/// is refused as the empty map is.
fn null_platforms_as_empty<'de, D>(deserializer: D) -> Result<RawPlatforms, D::Error>
where
    D: serde::Deserializer<'de>,
{
    <RawPlatforms as serde::Deserialize>::deserialize(deserializer).map(|written| Some(written.unwrap_or_default()))
}

/// A `delegation` key, absent or as read.
type Hops = Option<Vec<RawDelegation>>;

/// A `bigquery` source's `billing` block, as read.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawBilling {
    #[serde(default)]
    pub(crate) by_group: Vec<RawBillingGroup>,
    #[serde(default)]
    pub(crate) caller_may_name: bool,
    #[serde(default)]
    pub(crate) service_account_project: Option<String>,
}

/// One `billing.by_group` entry: a group claim value and the project its members are billed to.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawBillingGroup {
    pub(crate) group: String,
    pub(crate) project: String,
}

/// One source's delegation exchange, as read. Every key is required, so a missing one is serde's
/// refusal naming it. `client_secret_file` is a PATH: the secret is read by the composition root.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawDelegation {
    pub(crate) token_endpoint: String,
    pub(crate) client_id: String,
    pub(crate) client_secret_file: String,
    pub(crate) audience: String,
    /// Which request the endpoint is sent. Absent is `token-exchange`, the shape every
    /// configuration had before the key existed.
    #[serde(default)]
    pub(crate) grant: crate::sources::workload_identity::DelegationGrant,
}

/// How much runs at once, how wide the engine is, and how long stopping may take.
///
/// `engine_worker_threads` is the one optional field: absent means "as many threads as this machine
/// can run", resolved to a number at load time so the startup log prints what is in effect. The
/// other four are required, because a bound nobody wrote down is a bound nobody chose.
///
/// `working_set_max_bytes` is here and **nowhere else**, which is what makes 0009's "no per-source
/// override" a mechanism rather than a sentence: `deny_unknown_fields` sits on every shape in this
/// file, so the key written under any other group is an error naming it.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawRuntime {
    pub(crate) max_concurrent_queries: usize,
    pub(crate) admission_timeout_seconds: u64,
    pub(crate) working_set_max_bytes: u64,
    #[serde(default)]
    pub(crate) engine_worker_threads: Option<usize>,
    pub(crate) shutdown_grace_seconds: u64,
}

/// Per-replica, in-process resource ceilings. `docs/adr/0030` decides the shape and names the
/// limit: `Default` (an absent section) means none of them are configured, which is today's
/// behaviour and not a bound of zero.
///
/// Derives `Debug` deliberately: neither field it holds, nor `RawSpendCeiling` inside it, is a
/// secret.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawGovernance {
    /// A byte ceiling one subject may spend, from a dry run's own estimate, before this replica
    /// refuses further questions until the window resets. Absent means no ceiling: this replica
    /// counts nothing and refuses nothing on this account, which is today's behaviour.
    ///
    /// **Counts only spend an adapter priced at pre-flight - today `BigQuery` - and refuses
    /// nothing for an adapter that did not price its dry run.** Writing this key does not meter
    /// every declared source; it meters what the dry run itself was able to estimate.
    ///
    /// A nested object rather than two sibling keys, so the pair is declared together or not at
    /// all - there is no state where only one of `bytes` and `window_seconds` is configured for
    /// `Settings::parse` to have an opinion about.
    #[serde(default)]
    pub(crate) per_replica_spend_ceiling: Option<RawSpendCeiling>,
    /// How many rows a `top` answer is certified over before it is refused - `RowCeiling::DEFAULT`
    /// (`MAX_ROWS`) when absent, which is every deployment's behaviour before this key existed.
    #[serde(default)]
    pub(crate) top_row_ceiling: Option<u32>,
    /// How many rows a federated answer may return whole before it is refused -
    /// `FederatedRowCeiling::DEFAULT` (`MAX_ROWS`) when absent, which is every deployment's
    /// behaviour before this key existed. Bounded above by `FederatedRowCeiling::MAX`.
    ///
    /// The field is not spelled like its key: three `*_ceiling` fields in one struct trip
    /// `clippy::struct_field_names`, and the key is the operator-facing name.
    #[serde(default, rename = "federated_row_ceiling")]
    pub(crate) federated_rows: Option<u32>,
    /// The most distinct data systems one answer may read - `SourceCeiling::DEFAULT` (4) when absent,
    /// which is every deployment's behaviour before this key existed. Bounded above by `SourceCeiling::MAX`.
    #[serde(default)]
    pub(crate) source_ceiling: Option<usize>,
    /// The most lookup legs one metric's plan may read - `LookupLegCeiling::DEFAULT` (3) when absent,
    /// which is every deployment's behaviour before this key existed. Bounded above by `LookupLegCeiling::MAX`.
    #[serde(default)]
    pub(crate) lookup_leg_ceiling: Option<usize>,
    /// The most legs one answer may run, every leg of every metric counted - `LegCeiling::DEFAULT` (6)
    /// when absent, which is every deployment's behaviour before this key existed. Bounded above by `LegCeiling::MAX`.
    #[serde(default)]
    pub(crate) leg_ceiling: Option<usize>,
}

/// The pair of numbers `RawGovernance::per_replica_spend_ceiling` holds together.
///
/// Derives `Debug` deliberately: a byte count and a window are not secrets.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawSpendCeiling {
    pub(crate) bytes: u64,
    pub(crate) window_seconds: u64,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawNodes {
    /// This node's address, as the others reach it.
    pub(crate) own: String,
    pub(crate) others: Vec<RawDeclaredNode>,
    /// The leg bytes above which a question reading several data systems is planned across at once.
    #[serde(default)]
    pub(crate) across_above_bytes: Option<core::num::NonZeroU64>,
    /// Seconds a question that goes across waits for the other nodes it wants to resolve.
    #[serde(default)]
    pub(crate) wait_for_workers_seconds: Option<core::num::NonZeroU32>,
    /// `auto`, `ipv4` or `ipv6`: which family of addresses a host in `others` is dialled at.
    #[serde(default)]
    pub(crate) address_family: sutura_domain::plan::AddressFamily,
}

/// One peer named by `server.nodes.others`: its address, its role (`worker` or
/// `reading-worker`, the same spelling `server.role` takes), and the source aliases it reads.
/// `sources` is meaningful only for a `reading-worker` entry; a `worker` entry naming any source
/// is `#828`'s decision 7, refused at [`crate::server::InvalidTlsMaterial`].
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawDeclaredNode {
    pub(crate) url: String,
    pub(crate) role: String,
    #[serde(default)]
    pub(crate) sources: Vec<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawServer {
    /// `serving`, `worker` or `reading-worker`. Required, so `defaults.yaml` is where the default is
    /// written.
    pub(crate) role: String,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) request_timeout_seconds: u64,
    pub(crate) max_body_bytes: usize,
    /// Absent means "this process does not terminate TLS", which is the default.
    #[serde(default)]
    pub(crate) tls_certificate: Option<String>,
    #[serde(default)]
    pub(crate) tls_key: Option<String>,
    /// The authority whose node certificates the listener accepts from a client. Absent means it
    /// asks a client for none.
    #[serde(default)]
    pub(crate) tls_node_authority: Option<String>,
    /// The nodes a combine is planned across, this one among them. Absent means every combine runs
    /// here alone.
    #[serde(default)]
    pub(crate) nodes: Option<RawNodes>,
    /// Whether the agent surface (the MCP streamable-HTTP transport) is mounted at all.
    ///
    /// Absent (or `false`) means the deployment serves no `/mcp` even in a build that compiled the
    /// `agent` feature - the explicit-bool shape `tools:`, not `security.inbound`'s presence-only
    /// one: a build with the feature linked must still default to not mounting, and only an
    /// operator turning the key on (on a deployment that also declares `security.inbound`) makes a
    /// caller reachable there.
    #[serde(default)]
    pub(crate) agent_surface: RawSurface,
    /// Whether the Arrow Flight surface is mounted. Absent (or `false`) means a build that
    /// compiled the `flight` feature still mounts nothing.
    #[serde(default)]
    pub(crate) flight_surface: RawSurface,
    /// External hosts this deployment answers, beyond the loopback names and its own resource host.
    #[serde(default)]
    pub(crate) allowed_hosts: Vec<String>,
}

/// Whether a surface is mounted, with the safe default being off.
#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawSurface {
    #[serde(default)]
    pub(crate) enabled: bool,
}

/// Every field carries `#[serde(default)]`, because the safe posture is the one that needs no
/// configuration: no token and no TLS declaration is a loopback-only development service, which is
/// what the refusals in [`crate::Settings::parse`] then hold it to. **A serde default is not the same
/// as a usable absence**, and two fields here prove it - `identity` and a present `inbound` with no
/// `mode` both deserialize to `None` and are then refused by name, because the refusal is a better
/// diagnostic than a missing-field error naming a key an operator may never have heard of.
#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawSecurity {
    #[serde(default)]
    pub(crate) access_token: Option<String>,
    /// Where TLS is terminated, as a word. Absent means `none`.
    #[serde(default)]
    pub(crate) tls_termination: Option<String>,
    /// `single-user` or `multi-user`. **Absent means absent**, not a default: absence here is a
    /// refusal rather than a value, because no bind address and no combination of source postures
    /// makes either mode safe to assume. `defaults.yaml` deliberately does not write it.
    ///
    /// `RawInbound::mode` is the only other key in this tree that refuses on absence, and it
    /// refuses only when its own block is present - absent `inbound` is a whole shape, not a gap.
    #[serde(default)]
    pub(crate) identity: Option<String>,
    /// Why single-user mode is correct here. Required with `single-user`, refused with `multi-user`.
    #[serde(default)]
    pub(crate) single_user_because: Option<String>,
    /// How the identity of a CALLER reaches this deployment. Absent means it does not.
    ///
    /// `Option` and not `#[serde(default)]` on the struct, and the difference is the whole design
    /// `crate::inbound` documents: a deployment with no block is a single-player deployment and is
    /// unaffected by any of this, while a block with no `mode` is a deployment that meant to
    /// establish identity and did not say how - and that one does not start.
    #[serde(default)]
    pub(crate) inbound: Option<RawInboundDeclarations>,
    /// The credential that gates `/metrics` and nothing else.
    ///
    /// A holder of the API token can ask any question the catalog certifies; a scrape needs none of
    /// that. So the metrics token is a separate value (`docs/adr/0015` Decision 1). Absent means the
    /// metrics endpoint is not protected by its own secret, which `Settings::refusals` holds to on
    /// any reachable bind. The empty string is the shape an unset variable takes in a shell and is
    /// treated as absent, like `access_token`.
    #[serde(default)]
    pub(crate) metrics_token: Option<String>,
    /// The deployment-wide outbound trust declaration, for a fixed-host client no source names.
    /// Absent means every such client verifies against its own compiled-in roots - see
    /// `crate::security::OutboundAnchors`.
    #[serde(default)]
    pub(crate) outbound: Option<RawOutbound>,
    /// `docs/adr/0028`'s deployment mapping: a verified `groups` claim value to the audience
    /// identifiers it grants. Absent is the empty map, which is the safe direction here - see
    /// `crate::audience::AudienceMapping`.
    #[serde(default)]
    pub(crate) audience_mapping: BTreeMap<String, BTreeSet<String>>,
}

/// `security.outbound` as read - a block of its own rather than a flat key on
/// [`RawSecurity`] because it is a DECLARATION (present-but-empty is a refusal) and not a plain
/// setting, the same shape [`RawInbound`] already uses for that reason.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawOutbound {
    /// A PEM bundle path, or the word `system`. **Required within the block** - see
    /// `crate::security::InvalidOutbound::NoAnchors`.
    #[serde(default)]
    pub(crate) transport_anchors: Option<String>,
    /// The client certificate this deployment presents - `github.com/telekom/sutura#911`. Optional;
    /// see `crate::security::OutboundIdentity`.
    #[serde(default)]
    pub(crate) client_certificate: Option<String>,
    /// The private key for `client_certificate`. Optional; both or neither.
    #[serde(default)]
    pub(crate) client_key: Option<String>,
}

mod inbound;
pub(crate) use inbound::RawInbound;

/// The legacy object and the named list share one mode parser.
pub(crate) enum RawInboundDeclarations {
    Legacy(Box<RawInbound>),
    Named(Vec<RawInbound>),
}

impl<'de> serde::Deserialize<'de> for RawInboundDeclarations {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct InboundVisitor;
        impl<'de> serde::de::Visitor<'de> for InboundVisitor {
            type Value = RawInboundDeclarations;

            fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                formatter.write_str("an inbound declaration or a list of named inbound declarations")
            }

            fn visit_map<M>(self, map: M) -> Result<Self::Value, M::Error>
            where
                M: serde::de::MapAccess<'de>,
            {
                <RawInbound as serde::Deserialize>::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                    .map(|entry| RawInboundDeclarations::Legacy(Box::new(entry)))
            }

            fn visit_seq<S>(self, seq: S) -> Result<Self::Value, S::Error>
            where
                S: serde::de::SeqAccess<'de>,
            {
                <Vec<RawInbound> as serde::Deserialize>::deserialize(serde::de::value::SeqAccessDeserializer::new(seq))
                    .map(RawInboundDeclarations::Named)
            }
        }
        deserializer.deserialize_any(InboundVisitor)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawRateLimit {
    /// Absent means "whatever this environment gets": off in development and test, on in
    /// production. An `Option` and not a `bool` with a default in `defaults.yaml`, for the reason
    /// `telemetry.format` and `api.docs` are: once the value is stored, a default nobody wrote down
    /// is indistinguishable from a decision somebody made, and the startup log has to tell them
    /// apart. `false` in production is refused whichever layer produced it.
    #[serde(default)]
    pub(crate) enabled: Option<bool>,
    pub(crate) probe_per_second: u32,
    pub(crate) probe_burst: u32,
    pub(crate) api_per_second: u32,
    pub(crate) api_burst: u32,
    /// Where the address a bucket is keyed on comes from. Absent means `peer`.
    #[serde(default)]
    pub(crate) client_address: Option<String>,
    /// The hops whose forwarded header is believed. Empty by default, which is what makes the
    /// default posture unspoofable.
    #[serde(default)]
    pub(crate) trusted_proxies: Vec<String>,
    /// The operator's by-name acceptance of a `trusted_proxies` block with a `/0` prefix, without
    /// which it does not start.
    #[serde(default)]
    pub(crate) accept_every_address_as_proxy: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawTelemetry {
    pub(crate) service_name: String,
    pub(crate) filter: String,
    /// Absent means "whatever this environment gets", which is the whole point of the split.
    #[serde(default)]
    pub(crate) format: Option<String>,
}

/// Absent means "whatever this environment gets": on everywhere but production.
#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawApi {
    #[serde(default)]
    pub(crate) docs: Option<bool>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawCatalog {
    /// The declared name, which the contribution manifest keys on.
    pub(crate) name: String,
    /// Which adapter opens this catalog. Defaulted to `markdown` - the only kind every build can
    /// open - so a deployment that has not yet chosen reads the same model it always did, and the
    /// explicit word in `defaults.yaml` is what a reader is pointed at. `datahub` here does not
    /// fail the PARSE; it is refused by the composition root that would have to link the adapter,
    /// which is where `SourceKind::BigQuery` makes the same stand.
    #[serde(default = "catalog_kind_markdown")]
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) dir: Option<String>,
    #[serde(default)]
    pub(crate) data_dir: Option<String>,
    pub(crate) version: String,
    /// `catalog.kind: datahub`/`openmetadata`'s endpoint (`scheme://host[:port]`, no trailing
    /// slash). Absent for every other kind; `parse_catalogs` requires it when `kind` parses as
    /// `datahub` or `openmetadata`.
    #[serde(default)]
    pub(crate) endpoint: Option<String>,
    /// `catalog.kind: datahub`/`openmetadata`'s personal access token FILE - never the token itself.
    /// The naming convention `sources.<alias>.password_file` already holds.
    #[serde(default)]
    pub(crate) token_file: Option<String>,
    /// `catalog.kind: datahub`'s deployment-chosen structured property name - `docs/adr/0016`
    /// decision 7's *not ours to say*, so there is no default and no adapter-chosen constant.
    #[serde(default)]
    pub(crate) metric_property: Option<String>,
    /// `catalog.kind: datahub` only: each `DataHub` platform name mapped to the declared `sources:`
    /// alias that serves its datasets. Absent selects the single `bigquery` platform served by this
    /// catalog's own name; written empty, null or with a null value it is refused, and
    /// `parse_catalogs` refuses the key on any other kind.
    #[serde(default, deserialize_with = "null_platforms_as_empty")]
    pub(crate) platforms: RawPlatforms,
    /// `catalog.kind: datahub` only - `#2141`. Instance token (leading `<instance>` segment of
    /// `<instance>.<db>.<schema>.<table>`) mapped to its `sources:` alias; same empty/null shape.
    #[serde(default, deserialize_with = "null_platforms_as_empty")]
    pub(crate) platform_instances: RawPlatforms,
    /// `catalog.kind: datahub` only - `github.com/telekom/sutura#2138`. Absent means `false`: skip
    /// and record a malformed aspect, an unresolvable relationship or a collision rather than
    /// refusing the whole load. `parse_catalogs` refuses the key on any other kind.
    #[serde(default)]
    pub(crate) strict: Option<bool>,
    /// `catalog.kind: datahub` only - the allow-list of urn `<env>` tokens (e.g. `PROD`) a dataset
    /// must carry to load. Absent or empty means every environment loads. Scoped out, not dropped,
    /// so `strict` does not apply. `parse_catalogs` refuses the key on any other kind.
    #[serde(default)]
    pub(crate) environments: Option<Vec<String>>,
    /// Deny-list counterpart to [`Self::environments`], applied after the allow-list: a matching `<env>` token never loads.
    #[serde(default)]
    pub(crate) exclude_environments: Option<Vec<String>>,
    /// `catalog.kind: datahub` only - the allow-list of urn prefixes a dataset's urn must start
    /// with to load. Absent or empty means every urn loads.
    #[serde(default)]
    pub(crate) urn_prefixes: Option<Vec<String>>,
    /// Deny-list counterpart to [`Self::urn_prefixes`], applied after the allow-list: a matching urn prefix never loads.
    #[serde(default)]
    pub(crate) exclude_urn_prefixes: Option<Vec<String>>,
    /// `catalog.kind: datahub` only - `#2144`. Allow-list of domain urns; shaped for the
    /// server-side query `#2148` builds. Non-empty is refused at this head - nothing reads it yet.
    #[serde(default)]
    pub(crate) domains: Option<Vec<String>>,
    /// Deny-list counterpart to [`Self::domains`].
    #[serde(default)]
    pub(crate) exclude_domains: Option<Vec<String>>,
    /// Allow-list of `urn:li:tag:...` urns, same shape as [`Self::domains`].
    #[serde(default)]
    pub(crate) tags: Option<Vec<String>>,
    /// Deny-list counterpart to [`Self::tags`].
    #[serde(default)]
    pub(crate) exclude_tags: Option<Vec<String>>,
    /// `catalog.kind: datahub`/`openmetadata`'s read deadline, in seconds, shared across the
    /// requests one `read()` makes. Absent means the reader's own recommended default - the
    /// matching adapter crate's `DEFAULT_TIMEOUT_SECONDS` - which `sutura-config` cannot name (it
    /// does not depend on that crate), so the default lives where the composition root reads it,
    /// and this field's absence is what selects it.
    #[serde(default)]
    pub(crate) deadline_seconds: Option<u64>,
    /// `catalog.kind: datahub`/`openmetadata`'s response-size cap, in bytes, read before decode.
    /// Absent means the reader's own recommended default - the matching adapter crate's
    /// `DEFAULT_MAX_RESPONSE_BYTES` - for the same reason `deadline_seconds` above does not name it here.
    #[serde(default)]
    pub(crate) max_response_bytes: Option<u64>,
    /// Every kind, not `datahub` alone - `github.com/telekom/sutura#975`. Absent means
    /// `CatalogSettings::DEFAULT_REFRESH_SECONDS`, filled here because a deployment's `catalogs:`
    /// list replaces the one in `defaults.yaml` rather than merging into it; a declared `0` is
    /// refused by `CatalogSettings::with_refresh_seconds` rather than read as either "never" or
    /// "every tick".
    #[serde(default = "catalog_refresh_seconds")]
    pub(crate) refresh_seconds: u64,
    /// Every kind, not `rdbms` alone - `github.com/telekom/sutura#2071`. Absent means
    /// `sutura_domain::catalog::DefinitionsByteBound::default()` (1 MiB); a declared `0` or a value
    /// above `sutura_domain::catalog::DEFINITIONS_BYTES_CEILING` (16 MiB) is refused by
    /// `CatalogSettings::with_max_definitions_bytes`.
    #[serde(default)]
    pub(crate) max_definitions_bytes: Option<u64>,
    /// Every kind, not one mixed pair alone - `github.com/telekom/sutura#2127`. Absent means
    /// `CatalogKind::default_precedence` for the declared `kind`. Which contributor wins a
    /// same-entity collision when this deployment's `catalogs:` mix more than one kind; two
    /// colliding contributors resolving to one weight (declared or defaulted) is refused at
    /// composition, never silently broken by declaration order.
    #[serde(default)]
    pub(crate) precedence: Option<u32>,
    /// `catalog.kind: rdbms` only, and every rdbms key below it: `parse_catalogs` refuses each on
    /// any other kind. The environment key that selects this deployment's rows in the dictionary.
    #[serde(default)]
    pub(crate) environment: Option<String>,
    /// The closed-form predicate a dictionary row must satisfy to be live. Never raw SQL.
    #[serde(default)]
    pub(crate) live_row_predicate: Option<RawLiveRowPredicate>,
    /// The declared `sources:` alias the dictionary's described objects are served from.
    #[serde(default)]
    pub(crate) source_alias: Option<String>,
    /// The schema holding the documentation rows - a typed identifier, never a SQL fragment. Absent
    /// selects the reader's documented default.
    #[serde(default)]
    pub(crate) dictionary_schema: Option<String>,
    /// The row cap on one dictionary read. Absent selects the reader's default.
    #[serde(default)]
    pub(crate) max_dictionary_rows: Option<u64>,
    /// The byte cap on one dictionary read. Absent selects the reader's default.
    #[serde(default)]
    pub(crate) max_dictionary_bytes: Option<u64>,
    /// Which dictionary the reader reads: `documentation_schema` (default) or
    /// `native_dictionary` (the database's own dictionary views). Absent selects the default, the
    /// same shape as the Postgres reader.
    #[serde(default)]
    pub(crate) dictionary_source: Option<String>,
    /// Absent leaves inferred models invisible to verified callers.
    #[serde(default)]
    pub(crate) audience: Option<crate::audience::RawAudience>,
    #[serde(default)]
    pub(crate) include: Option<Vec<RawDictionaryInclude>>,
    #[serde(default)]
    pub(crate) exclude_tables: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) exclude_columns: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) exclude_types: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) column_rules: Option<Vec<crate::catalog::RawColumnRule>>,
    /// Native selection only: what to do with a column whose native type has no exact supported
    /// mapping. Absent stays `refuse` - `omit` drops the column (logged) instead of refusing the
    /// whole catalog.
    #[serde(default)]
    pub(crate) on_unsupported_column: Option<String>,
    /// Native selection only: what to do with a table left with no included column after exclusion
    /// and `on_unsupported_column` have run. Absent stays `refuse` - `omit` drops the table (logged).
    #[serde(default)]
    pub(crate) on_empty_table: Option<String>,
    /// The catalog's OWN read-only connection - never borrowed from a `sources:` entry, because a
    /// catalog read has no caller to run as.
    #[serde(default)]
    pub(crate) connection: Option<RawCatalogConnection>,
    #[serde(default)]
    pub(crate) relationships: Vec<crate::catalog::rdbms::RawRelationship>,
    #[serde(default)]
    pub(crate) relationships_view: Option<String>,
    #[serde(default)]
    pub(crate) descriptions_from: Vec<crate::catalog::rdbms::descriptions::RawDescriptionSource>,
    /// The per-catalog default for every relationship's `on_missing_endpoint` - a configuration
    /// declaration that writes its own key still overrides this; a `relationships_view` row has no
    /// per-row key, so this default is the only way to opt a documentation view into `omit`. Absent
    /// stays `refuse`, the behaviour before this key existed.
    #[serde(default)]
    pub(crate) on_missing_endpoint: Option<String>,
    /// Native selection only: what an unusable native table or column comment does. Absent stays
    /// `refuse` - `omit` drops the comment (logged) and serves the column or table without prose
    /// instead of refusing the whole catalog.
    #[serde(default)]
    pub(crate) on_invalid_comment: Option<String>,
    /// Opt-in: replace a C1 control character (U+0080-U+009F) in a native comment with U+FFFD
    /// before the comment is validated, instead of the comment being refused or omitted outright.
    /// Absent leaves native comment text untouched.
    #[serde(default)]
    pub(crate) sanitize_control_characters: bool,
}

/// Native dictionary include pair. Patterns are data, never SQL fragments.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawDictionaryInclude {
    pub(crate) schema: String,
    pub(crate) table: String,
}

/// An rdbms catalog's `connection:` block, as read: the keys `sources.<alias>` uses for
/// `kind: postgres`, under their own names, so one mental model covers both.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawCatalogConnection {
    /// Which dialect this connection dials: `postgres` (default) or `oracle`. Absent reads as
    /// `postgres`, so a deployment that wrote no `dialect` key reads the same connection it did
    /// before the Oracle variant existed.
    #[serde(default)]
    pub(crate) dialect: Option<String>,
    #[serde(default)]
    pub(crate) host: Option<String>,
    #[serde(default)]
    pub(crate) unix_socket: Option<String>,
    #[serde(default)]
    pub(crate) port: Option<u16>,
    /// `dialect: oracle` only - the service name the driver resolves over EZCONNECT. Absent for
    /// `dialect: postgres`, which names the database by `database` instead.
    #[serde(default)]
    pub(crate) service_name: Option<String>,
    #[serde(default)]
    pub(crate) database: Option<String>,
    #[serde(default)]
    pub(crate) user: Option<String>,
    /// A path read at boot, never the password itself.
    #[serde(default)]
    pub(crate) password_file: Option<String>,
    #[serde(default)]
    pub(crate) transport_mode: Option<String>,
    /// Oracle native transport requires its own acknowledgement.
    #[serde(default)]
    pub(crate) native_encryption_acknowledged_because: Option<String>,
    /// Oracle legacy logins are a separate opt-in, with a separate acknowledgement.
    #[serde(default)]
    pub(crate) legacy_password_verifier: Option<bool>,
    #[serde(default)]
    pub(crate) legacy_password_verifier_acknowledged_because: Option<String>,
    #[serde(default)]
    pub(crate) transport_anchors: Option<String>,
    #[serde(default)]
    pub(crate) client_certificate: Option<String>,
    #[serde(default)]
    pub(crate) client_key: Option<String>,
}

/// An rdbms catalog's `live_row_predicate:`, as read: column, operator, optional value - there is
/// no key a SQL fragment could be written under. Used for the dictionary-level predicate and for
/// a description source's singular `live_row_predicate:`; neither names a table, so `table` here
/// is an unknown field and `deny_unknown_fields` refuses it rather than silently ignoring it.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawLiveRowPredicate {
    pub(crate) column: String,
    pub(crate) operator: String,
    #[serde(default)]
    pub(crate) value: Option<String>,
}

/// One entry of a description source's `live_row_predicates:` list - the same closed predicate as
/// [`RawLiveRowPredicate`], plus the `table` naming which physical table (the mapped table or its
/// `key.via` parent) it applies to. A list entry without `table` is refused by this type having no
/// `#[serde(default)]` on the field, not by a downstream check.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawTablePredicate {
    pub(crate) table: String,
    pub(crate) column: String,
    pub(crate) operator: String,
    #[serde(default)]
    pub(crate) value: Option<String>,
}

/// The default spelling of [`crate::catalog::CatalogKind::Markdown`], for `#[serde(default)]`.
///
/// A `const fn` is not possible because `serde` calls it by pointer. It returns a literal, and
/// review is what keeps that literal a word `CatalogKind::NAMES` lists.
fn catalog_kind_markdown() -> String {
    String::from("markdown")
}

/// The default `catalogs[].refresh_seconds`, for `#[serde(default)]`.
const fn catalog_refresh_seconds() -> u64 {
    crate::catalog::CatalogSettings::DEFAULT_REFRESH_SECONDS
}

/// The tool surface's own settings. Off by default, per tool: an absent `tools:` key is exactly the
/// deployment `docs/adr/0013` calls the normal case, and there is deliberately no plural default
/// direction to get wrong - each tool defaults to off, named by its own key.
#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawTools {
    #[serde(default)]
    pub(crate) run_sql: RawRunSql,
}

/// The raw SQL tool's own settings - `docs/adr/0013`.
#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawRunSql {
    /// Off unless an operator writes `true`, and then [`Self::sources`] must list a source.
    #[serde(default)]
    pub(crate) enabled: bool,
    /// The source aliases the tool runs over. Nothing is inferred: an empty or repeating list does
    /// not parse, an enabled tool without the key is a startup refusal, and more than one in a build
    /// without the `sql` feature is another.
    #[serde(default)]
    pub(crate) sources: Option<Vec<sutura_domain::model::SourceName>>,
    /// Whether one statement may name tables in more than one source. Off unless an operator writes
    /// `true`, and `true` in a build without the `sql` feature is a startup refusal.
    #[serde(default)]
    pub(crate) federation_allowed: bool,
}

/// What goes into the agent-facing prompt beyond the bundle and the tool list.
///
/// Both fields default, and they default to different KINDS of absent. `instructions_file` absent
/// means there is no operator section at all, which is the shape a deployment that wrote nothing
/// has. `catalog_prose` absent means `quoted`, which is also what `defaults.yaml` says - written
/// there rather than only here so the value in effect is readable in one file, the way
/// `rate_limit.client_address` is.
#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawPrompt {
    #[serde(default)]
    pub(crate) instructions_file: Option<String>,
    #[serde(default)]
    pub(crate) instructions_max_bytes: Option<u64>,
    #[serde(default)]
    pub(crate) catalog_prose: Option<String>,
    #[serde(default)]
    pub(crate) list_physical_schema: bool,
}

mod google;
pub(crate) use google::RawGoogleEndpoints;

mod operator;
pub(crate) use operator::RawOperator;
