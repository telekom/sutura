---
name: identity
description: Which half of e2e impersonation exists and exactly where it stops, the mechanisms that are weaker than they read, and what may never be cited as leg 2 delivered. Open before touching tokens, credentials, postures, provenance or an audit record.
---

# Identity

End-to-end impersonation is the point of the product: a query executes as the subject who asked it.
**Be precise about which half exists - the overstatement is the defect here.**

| | State | What that means |
| --- | --- | --- |
| **Leg 1** - knowing who is asking | **Built** | A deployment declaring `security.inbound` verifies a caller's own token under its declared verifier policy |
| **Leg 2** - a source executing as them | **Observed at the BigQuery adapter; served human caller unproven** | On BigQuery this process exchanges every verified caller's own assertion at Google's token service for the declared pool and hands the driver the token that comes back, which IS that subject's pool principal (`principal://.../subject/<sub>`) - no service-account impersonation hop, no subject map. BigQuery's grants on that principal, and the pool's attribute conditions, decide who reaches data. `each_subject_executes_as_its_own_principal_at_the_declared_pool`, `the_deployments_own_identity_is_neither_subjects_principal` and `an_inbound_token_presented_without_the_hop_is_refused_at_the_pool` passed on 2026-11-02 in `github.com/telekom/sutura/actions/runs/41431036477`, over the in-process exchange with a fake standing in for the delegation hop; service-account keys mint fixture assertions, so this is direct WIF access and not human sign-in. The served venue remains not built. On ClickHouse the same broker names the declared user each statement switches to (`EXECUTE AS`), and on Oracle it exchanges the asker's assertion through the declared hops, then opens that question's own session with the returned token - as its login, or, under `caller_session: end-user-context`, as the end-user security context of a session logged in as the declared user; neither has a venue row that answers yes. **Oracle is supported as `shared-service-user` only, for now**: the token paths are built and the settings accept them, but no run has shown a database executing as the asker. The end-user context path is held by fakes. The 23.26.4 `oracle-tier` image accepts the `OAUTH2` identity provider type (Keycloak first) as a parameter value (run 51036029746), which shows nothing about a token; the cell `a_keycloak_subjects_token_is_not_refused_as_an_end_user_context` is declared and does not run, and no run verifies Keycloak, Entra ID or OCI IAM login. An experimental `foundry` source with `foundry_login` is presented the caller's own brokered Foundry token and sends it as the bearer - built, held by fakes, observed on no tenant. Every other source still executes as one identity |

So a deployment can name the subject in every audit record, record which posture each leg ran under,
and **still read every row as one identity.** `docs/adr/0014` and `docs/adr/0010` both warn about
that confusion, which is why the startup log prints the limit beside the mode rather than only the
mode.

**A scope narrows the SURFACE and is not leg 2 arriving early.** Two grants mean a caller can be
allowed to read the catalog and not to ask a question - real least authority over the *operations*.
It buys nothing over the rows: both operations read the same bundle and every question runs with
whatever access the process already had. Describing scope filtering as per-caller **data** access
would be exactly the overstatement to avoid.
The same holds for a `foundry_login` source's `catalog_visibility: per-caller`
(`docs/adr/20261125083027-catalog-visibility-per-caller.md`): it hides models whose object type the
caller's own token does not list, from the catalog and listing doors only - questions still compile
against the whole bundle, and Foundry's refusal under that token is the data control.

`docs/where-identity-is-proven.md` is one row per identity claim and the venue that can honestly
answer it, with what each venue **cannot** answer beside it. Read it before citing a green run as
proof of impersonation.

## Mechanisms that are weaker than they read

- **`verify_anchor` is kept to the boot path by a LINT, not by its type.** The `clippy.toml` ban plus
  one `#[expect]` is what makes a second call site an error under `-D warnings`; an `#[allow]` walks
  past it. Its `AnchorPlan` input is a **self-check on that one caller** - it reads the metric, the
  anchor's range and the coarsest grain off the pinned bundle, so it catches a boot path that
  compiled the wrong question. It is **not a barrier**: every value it reads is publicly
  constructible, and a reviewer disproved the earlier claim by fabricating a tuple that passed four
  guards. A fifth guard is not the answer - Rust has no cross-crate friend visibility, so a
  constructor the application can call is one the workspace can call. **Do not cite the type as a
  control.**
- **The shared-identity witness closes the path from a FILE, not from another crate.** It has no
  `Deserialize`, so a settings file cannot produce it and the posture cannot be reached by leaving a
  key out - but the constructors are `pub`.
- **`agrees_with` compares prose by equality.** A fabricated witness whose text is byte-for-byte
  this source's is indistinguishable from it. Added by a review that found the *shape* being checked
  and the *agreement* not.
- **Two subject shapes, one delivered.** The BigQuery adapter refuses a principal-switch shape by
  name, because GoogleSQL has no proxy-user mechanism and `agrees_with` cannot catch it - both
  shapes are the same POSTURE, so accepting it would submit the job under the transport's own
  credential while provenance reported the answer as impersonated.
- **Recording is not a control**, and the field's own documentation says so: it reaches a caller
  after the rows did. sutura retains nothing, so a record is worth what the deployment's sink is
  worth. `ToolOutcome` has two variants, both transports serialize `executed_as` and `rows` in one
  body per call, and there is no streaming and no second message - so the only outcome that reaches a
  caller without rows is a `Refusal`. **A federated answer whose legs decide identity differently IS
  disclosed rather than refused since `docs/adr/0040`, and that does not make the disclosure a
  control.** The refusal that stood there (`ExecutedAs::uniform` and the `UniformlyExecuted` that
  `PinnedDefinitions::provenance` took) is deleted because BigQuery was then the only impersonating adapter,
  so refusing the mix prevented BigQuery from federating with a shared-posture adapter. The
  arithmetic it named is unchanged -
  rows a shared identity may see plus rows the asker may see is a total no identity is entitled to -
  and what answers for it is the BOOT acknowledgement each source's own entry carries, refused by
  `Settings::refusals` before a listener binds. Written as: *a mixed answer does span two
  authorization domains, an operator declared each one in writing on its own entry before this
  process started, and the answer names which leg came from which* - not *the operator opted in, so
  it is fine*. **And one budget over the two domains:** the spend charge sums both legs against one
  subject key whichever leg ran as whom.
- **The OAuth client claims are recorded and grant nothing, by type plus review.** Each audit line
  carries the token's `azp` and its RFC 9068 client id as two fields, unmasked, both kept when they
  disagree, `unreadable` when present but not an identifier. `OAuthClient` has no `==`, hash or
  `as_str`, so no grant can compare one; its `Display` string can still be compared, and only review
  stops that. A client literally named `unreadable` renders like an unreadable claim. The one
  exception is leg 1's own check: with `extra_scope_claims` set, a token whose `azp` is absent or
  names the API is refused.
- **BigQuery job labels name the agent, not the user, and join; they authorize nothing.**
  `sutura_domain::warehouse::labels::JobLabels::of(&RequestContext)` is the only constructor, so a
  label holds the token's client, the MASKED immediate actor and 128 random bits DRAWN for the
  request, never a question's text - but `RequestContext`'s constructors are `pub`. The caller's
  `x-correlation-id` stays in the span: `RequestContext::correlated` takes `[u8; 16]`, not
  text. The same values reach the audit line
  (`sutura_client`/`sutura_actor`/`sutura_correlation`).
  Limits: the id is unique with overwhelming probability, not by construction; a host that will
  not supply randomness refuses the request `503 no_randomness` before any job
  (`sutura_http::correlation::resolve` and `capability::establish_asked`); only
  `Warehouse::*_billed` carries labels, so the boot path
  and a plain `execute` (the conformance pack) send none; under `shared-service-user` the job's
  principal is the deployment, so only the `sutura_correlation` join names the user; the
  read-back from `INFORMATION_SCHEMA.JOBS` is a live cell of the `bigquery-conformance` CI job; it
  passed there (it finds the job by its correlation label and reads its client and actor labels
  back), under the one CI identity in `shared-service-user`, so it shows BigQuery kept the labels
  for that run and nothing about a served human caller, and it fails while `SUTURA_BQ_REGION` is
  unset.
- **`delegated_as` names a `domain_delegation` (or `EXECUTE AS`) leg's principal, masked; it is a
  record, not a control.** `DelegatedAs::minted` reads what the broker MINTED, through
  `NotingBroker` in `LocalService`, so a call that then fails is recorded `failed` with it - a
  `SurfaceFailure` used to write no record at all. Masked by `DelegatedPrincipal`'s construction, so
  no raw address or credential material can reach the field; the full address is the job's
  `user_email`, joined on `sutura_correlation`. Limits: it is not what the source ran as, and
  `a_delegated_bigquery_job_is_recorded_under_the_delegated_address` is deliberately ignored until
  owner-provided domain-wide delegation infrastructure exists, so BigQuery's recorded principal
  remains unmeasured; masks collide; a holder of the deployment credential acts as any domain user
  without sutura writing anything.
- **`SourcePosture` must never reach a `RefusalReason`.** It and `AcknowledgementReason` both derive
  `Serialize`, so a posture value in a refusal publishes the operator's own acknowledgement prose to
  every caller, log and agent context. The refusal carries the LABELS off `SourcePosture::NAMES`.
  Same reason: **compare the posture VARIANT and never the value** - the acknowledgement resolves per
  source, so two ordinary shared legs are two unequal values and one posture, and a `!=` would refuse
  a valid shared-posture federation.
- **`docs/adr/0008` part 6's expiry FLOOR is not implemented, and nothing replaces it.** *Is there
  enough life left for what this query may take* lived in `WorkloadIdentityBroker::with_floor`, which
  was deleted with that broker (`docs/adr/0018`, eighth amendment) - and it had **already been
  unwired** since the `wire` removal took the composition that called it, so no served deployment
  ever had a floor. What IS checked is narrower and is the domain's: `Expiry::passed_by` plus
  `Minted::agreeing_with` refuse an **already-dead** credential, and `BoundToTheRequest::still_usable_at`
  is the reader. So a credential with one second left is presented and a question that takes two
  seconds fails at the source. `grep -rn with_floor crates` is empty - do not cite a floor.
  **What the deleted floor is still worth reading for:** it asked `Expiry::passed_by` rather than
  writing its own `unix >= now + floor`, because the two comparisons disagreed at the boundary
  second, and its absence was `Option<NonZeroU64>` rather than a zero sentinel. A second deadline
  comparison beside a documented one is the defect, not the off-by-one.
- **The clock was a port there too, for a measured reason worth keeping if a broker ever needs one
  again.** While it was `SystemTime::now()` inside `mint`, the broker suite minted a fixed 2027
  expiry against the live clock and was therefore *scheduled* to go red in early 2027 - a failure
  nobody would have been looking for. `UnixClock`/`SystemClock` made the instant an input; both are
  deleted. `sutura_runtime::relative_range::WallClock` is the surviving instance of that shape, and
  the reason `CredentialBroker::mint` never took the instant as a parameter is that widening that
  domain port reaches ten implementors across eight crates.
- **The caller's assertion is carried, and whether it is read depends on the broker.** `RequestContext`
  holds it as an `Option<(Secret, Expiry)>` - one field, because material with no lifetime is the
  disagreement that matters; `DeclaredPrincipalBroker` presents it for the adapter to exchange at the pool (a
  subject with none at an impersonating source is refused as `credential_unavailable`), while
  `StaticCredentialBroker` never reads it. `docs/adr/0014`'s fourth amendment settles which document
  each mode retains: in `direct` the inbound token serves leg 1 only and a source declared with a
  `Delegation` presents the exchanged token; `sutura serve` composes that for a source declaring `workload_identity.delegation`, refused at boot unless the inbound mode is `direct`. That field is also why `RequestContext` drops `PartialEq`/`Eq`: `==` on credential material
  is a timing oracle.

## Leg 1, and the four things it does not answer

`InboundIdentity` is closed with no default, because defaulting either way is wrong in opposite
directions. The non-obvious parts:

- **Algorithm confusion is unrepresentable twice rather than checked**: no `None` and no `HS*`
  variant, and the key set refuses a symmetric key.
- **The token CLASS is decided separately from the signature**, on the header *after* it, so it is a
  rule about a document the issuer signed rather than about an unauthenticated header. A token with
  no `typ` is refused, so the check is not satisfiable by omission. **This exists because review
  found it missing:** an OIDC ID token has the same issuer and, where the resource identifier is
  also a client id, the same audience - and it verified.
- **Revocation is bounded by AGE, and the caller-driven trigger provably cannot bound it.** A revoked
  key's `kid` is one the cache holds, so nothing fires. That is why both triggers exist, and why the
  age re-read is armed from the lookup path as well as from a timer - forgetting the timer must not
  leave a serving deployment stale.
- **That age bound EXCLUDES a failing refresh; a declared ceiling bounds that instead.** A read that
  fails and a document the cache refuses both keep the previous keys verifying, while the reservation
  stamps the *attempt* - so the age bound bounds nothing then. `key_set_max_stale_seconds` (3600 s
  default, 300 to 86400, no off switch) is compared against the last **success**, never the last
  attempt: past it no key verifies and every caller gets `503 identity_unavailable` - the
  availability cost `docs/adr/0014`'s twelfth amendment accepts. The bound, stated whole: **a
  removed key stops verifying within `MAX_KEY_SET_AGE` plus one read while refresh works, and within
  the ceiling while it does not.** It measures the last usable read, not whether the source is
  current, and is per process. **Do not cite the age bound without the exclusion.**
- **One write-lock acquisition compares and stamps the window**, so a forged `kid` cannot turn every
  request into an outbound call at any concurrency, and the bound is measured from the last
  *attempt* so a dead source is limited too. **The wording was right and the code was wrong against
  it once:** the check sat outside the lock and review measured three reads where two were required.
  A bound three documents state and concurrency breaks is a defect in the code, not the claim.
- **Nothing binds an assertion to a request and nothing records what has been seen**, unless
  `transit_single_use` is declared, which refuses a second presentation per process; otherwise
  inside the lifetime ceiling an intercepted assertion replays. A regression test asserts the replay rather than
  pretending otherwise, and `docs/adr/0014` downgrades its own *"proof that the request transited"*
  wording to a *gateway-issued identity assertion* for that reason.

The other three limits: keys come from `key_set_file` or an `https` `key_set_url` - a URL fetch
trusts `security.outbound`'s anchors loaded once at start, presents no client identity, and an
unknown `kid` is `503` only while the last look failed to read the source; of the two metadata
documents `docs/adr/0014` describes, only protected-resource metadata is served, and only in direct
mode; and scopes decide **operations**, not rows.

## Brokers

`StaticCredentialBroker` mints what an operator declared and is **the one every build linking
none of `bigquery`, `clickhouse` and `oracle` uses** (and the `sutura` command's). It holds an entry only for a source declared shared, so an
impersonating source gets nothing and the question is refused rather than answered as the process.

`DeclaredPrincipalBroker` (`crates/sutura-config/src/credentials/declared.rs`, beside
`StaticCredentialBroker` and in no adapter crate) is what a served `bigquery`, `clickhouse` or
`oracle` deployment attaches, and it is the reason `RequestContext` carries an assertion at all. A
`bigquery` source is added with `federating`: no subject map, every verified caller is presented
their own assertion (or the delegation exchange's result), and an anonymous request is refused. A
`clickhouse` source is added with `switching`: its leg carries the declared user alone, as
`Presented::SubjectPrincipal`, and no subject material leaves the process. An `oracle` source is
added with `authenticating`: its ordered delegation exchanges the asker's assertion, and the
database resolves the returned token to a user itself. A `foundry_login` source is added with
`authenticating` over one `Delegation::linked` hop - `google_login`'s request, its token sent as the
Foundry bearer; it holds no deployment token, so it boots no anchor.
Maps by source, so one plan reading a shared source and an impersonating one is served by one
broker. On `clickhouse` a declared per-source map keyed on the full verified
[`SubjectKey`] says which callers this source may be asked as, and a caller absent from it is refused
rather than widened to the deployment's identity. Oracle keeps no subject allow-list. On `bigquery` who a caller BECOMES is the
workload-identity pool's, resolved by Google's token service from the assertion the ADBC transport
exchanges there.
It presents the asking assertion's OWN expiry - an earlier round minted `NothingExpires`, which was
honest while it presented a service account's name and became a check that always answers yes the
moment it started presenting credential material.

**The exchanging broker is gone.** `WorkloadIdentityBroker` was the first and only broker that
EXCHANGED (RFC 8693), with an `ImpersonateAsAccount` second hop and a private credential cache
(`docs/adr/0031`, `docs/adr/0032`). Its two HTTP implementors went with the BigQuery `wire`
transport; after that every `StsExchange` in the tree was a test fake and no composition root could
reach the broker, so `docs/adr/0018`'s eighth amendment deleted all 2,571 lines of it. **Nothing
caches a credential, and the one exchange a served build runs** is #1208's delegation port (next
paragraph), only for a source that declares it. `security.credential_cache` is deleted
(`github.com/telekom/sutura#1259`): a config that still writes it is refused as an unknown key, so no
settings surface reads as a cache that is merely off.

**The delegation exchange (#1208) is a port inside that broker, not a second broker.**
`sutura_domain::identity::DelegationExchange` is called by `DeclaredPrincipalBroker` for a source declared with
`federating` and a `Delegation`, or `authenticating`: the exchanged token replaces the inbound one in
`Presented::SubjectToken`, every refusal is decided before any exchange, and nothing stores the
result - each request exchanges again, so two subjects have no store to collide in. A cache added
later inherits the `PrincipalChain` key rule below. The `sutura_http_client::delegation` implementor decodes the issued JWT's
`aud`/`exp` without verifying its signature - a misconfiguration check, not a defence against the
IdP. Any exchange failure, an IdP refusing one subject included, is `503 identity_unavailable`,
except Keycloak's not-linked answer (`DelegationFailed::NotLinked`, matched on one fixed English
description, so a changed message degrades to `503`), which is `403 identity_not_linked`. A
`google_login` source is one `Delegation::linked` hop over `LinkedLogin`
(`sutura_http_client::delegation::BrokeredLogin`): an opaque token, expiry from
`accessTokenExpiration`, no refresh token kept, sent as `bigquery.auth.access_token`.
`sutura serve` builds it from a `bigquery` source's ordered `workload_identity.delegation` hops or
an Oracle source's ordered `delegation` hops (each `token_endpoint`, `client_id`,
`client_secret_file`, `audience`, `grant`), each parsed at boot by the adapter's own type, and
`Settings::refusals` refuses the block unless the inbound mode is `direct`. **Two limits:** a
`bigquery` deployment needs the ADBC driver to boot and no nix check has one, so the composition is
held in-process, by `build_broker`'s cells and by `serve::tests::delegation_served` (the real router
and leg-1 gate, a loopback IdP, and a recording transport behind the real adapter). The spawned
binary reaches it only in `tests/served/delegation_adbc.rs`'s two `#[ignore]`d cells, run by the
`e2e-datahub-adbc` CI job (locally `just e2e-datahub-adbc`), which skips the merge queue, forks and
Dependabot. They read what the IdP was offered, what the surface answered and which Google token
host the deployment dialled through a refusing proxy - never the token it carried, so a source handed
the caller's own token instead of the exchanged one is held in-process only. A `direct`
`workload_identity` source without one does not boot unless it writes
`inbound_token_at_pool: accepted` (`NotFitToServe::InboundTokenAtPoolUnacknowledged`,
`docs/adr/0014`'s thirteenth amendment); with that, the inbound token is presented and each boot
logs one `WARN`. The check reads configuration, never which audiences the pool's provider accepts.
Oracle requires its delegation declaration.

**What the deleted cache is still worth reading for** (`docs/adr/0031`'s second amendment): the key
must be the whole `PrincipalChain` and never a bare `Subject`. Review found the first version's own
doc claiming an acting agent "is always absent today" while `sutura-http`'s inbound gate already
built one from an `act` claim; a subject-only key would have served a delegated caller the direct
caller's credential.

A broker that could not be **reached** is not a refusal: that is `SurfaceFailure::Broker` and
`503 identity_unavailable`, which shares its status with a dead data system and not its code.

## Wired in serve, and what it is still not

- The BigQuery adapter **exchanges at the pool itself**, per request, before the driver loads
  (`docs/adr/20261102095553-bigquery-pool-exchange-in-process.md`): the asking subject's OWN verified
  assertion - or, for a source declaring `workload_identity.delegation`, the token the operator's
  identity provider exchanged it for - goes to Google's token service through the `PoolExchange`
  port, and the driver is handed only the access token that comes back
  (`crates/sutura-exec-bigquery/src/adbc/pool_cells.rs`). Google's token service verifies the
  assertion; this process checks the answer's shape and never decodes the token. **Limits:** the
  driver never refreshes that token, so a job outliving its `expires_in` fails mid-query; a
  `ThroughPool` transport built without an exchanger refuses every subject as uncovered, and no type
  forbids building it that way. Which of
  [`JobIdentity`]'s arms a leg carries is decided once, above, from what the broker presented, and a
  transport that cannot serve the arm it is handed refuses.
- **The exchange asks for no second hop**, so the chain is one link: STS federates the assertion
  and the token it returns is the pool principal itself. No
  `roles/iam.workloadIdentityUser` or `roles/iam.serviceAccountTokenCreator` is involved; the
  grants that matter are BigQuery roles and row access policies whose member is
  `principal://.../subject/<sub>`. **Limit:** nothing here sees a live IAM policy, so a caller with
  no grant fails at BigQuery on their FIRST QUESTION (`source_refused`), never at boot - a REST
  `403` access denial reads as `Unauthorized` in the pinned driver's `go/util.go`, held by its
  `TestErrToAdbcErrMapsRestForbidden` in the driver build's check phase on runnable targets.
  The adapter run below showed Google accepting the in-process exchange of fixture assertions;
  it does not show a served human caller.
- **`sutura serve` attaches `DeclaredPrincipalBroker`** (`crates/sutura-cli/src/serve/broker.rs`) to
  a served `bigquery` source with a declared `workload_identity`, so an impersonating source is no
  longer refused by name - it is opened. The `sutura` command (`mcp`/`query`) still refuses by name,
  because it attaches only `StaticCredentialBroker`; the two roots are separate binaries and the
  CLI's attaching half is not built. A forgotten attachment cannot silently read every row as the
  deployment: the port refuses a source the broker holds neither half for as
  `credential_unavailable`.
- A served impersonating source with no inbound gate is refused at start
  (`NotFitToServe::QuerySurfaceOverAnImpersonatingSource`, asked at the serve root), so
  `credential_unavailable` for want of a verified subject is not what `sutura serve` answers. A
  broker that cannot be reached gets `503` from `SurfaceFailure::Broker` - which is also what a
  refused delegation exchange answers, held behind the real router by `serve::tests::delegation_served`.
  None of that is an answer *under* an asker.
- **The earlier HTTP exchange run does not prove this adapter.** The hosted run on 2026-09-16 was of
  `wire::StsOverHttp`, `wire::IamCredentialsOverHttp` and `WorkloadIdentity::target_for` - all three
  deleted with the HTTP transport (`docs/adr/0018`, fifth and eighth amendments) - so it is a run of
  code this tree does not contain and may not be cited for anything the tree does now.

**What leg 2 rests on:** two cells in
`crates/sutura-exec-bigquery/tests/declared_principal.rs`,
`each_subject_executes_as_its_own_principal_at_the_declared_pool` and
`the_deployments_own_identity_is_neither_subjects_principal`, passed with
`an_inbound_token_presented_without_the_hop_is_refused_at_the_pool` on 2026-11-02 in
`github.com/telekom/sutura/actions/runs/41431036477`, at `95adb5fcb`, over the in-process exchange and
the delegation-hop fake. `docs/where-identity-is-proven.md` records that run and its limits: fixture
assertions minted from service-account keys, no served human caller, and no row read by the
standing cells. Its supplementary Google API probe observed disjoint row filters and a refusal
for an ungranted pool principal; that probe is not automated coverage.

**The principal switch ships only as `domain_delegation`, opt-in per source.** There the
transport sets `bigquery.impersonate.target_principal`, the `bigquery.readonly` scope, `subject` =
the verified address and `bigquery.query.through_jobs_query`, per job, with the caller's credential nowhere in the chain: the deployment vouches
(`JobIdentity::AsAddress`). Every other source refuses a principal switch (`NoPrincipalSwitch`).

**There is no subject allow-list on a federating source.** Every verified caller is presented their
own assertion; the pool's attribute conditions and BigQuery IAM decide who reaches data. An
anonymous request is refused at the broker, never run as the deployment.

**The limit on all of the above, stated where the claim is:** `check-guidance`'s leg-2 rule
(`xtask/src/guidance/leg_two.rs`) holds this page to the venue cell, over prose files
(`md`/`nix`/`yml`/`yaml`/`toml`/`sh`) and `.rs` doc comments (`///`, `//!`) only - **a `//` or
`/* */` comment or a string literal in Rust is not read** - and it matches literal wordings, so a
paraphrase escapes.


## Direct Google tokens

`google_tokeninfo` validates opaque tokens at a bounded Google endpoint; it does not verify a JWT
signature locally. `caller_google_token` admits only those verifiers and forwards the request's
own token, with a written acknowledgement and startup warning. This explicitly departs from MCP's
token-passthrough rule. Positive digest-only cache entries live until expiry, so revocation during
that lifetime is unobserved. Outbound trust and optional client identity are fixed at startup.
The fixed read-only scope map grants catalog, metric and raw SQL reads, keeps operator
and source gates, and never grants remote legs. The served Google-account and real-client venues
remain unmeasured. See
`docs/sign-in-with-google-directly.md` and the caller-modes record's seventh amendment.
