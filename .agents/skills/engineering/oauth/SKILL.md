---
name: oauth
description: OAuth 2.x and OIDC for this service - validating access tokens, authorizing on claims, and exchanging a token for a downstream identity without downgrading the subject.
---

# OAuth and OIDC here

**Read this page as design, not as description.** HTTP, and the `/mcp` mount on the same router,
verify the caller's own token when `security.inbound` is declared; without it a deployment
authenticates only itself, with one shared bearer - or with none, which the config refuses
except on a loopback bind outside production. The `sutura mcp` command serves an agent over a
process's own pipes, where there is no header a token could arrive in at all. Node-to-node Flight
legs (`sutura-flight`) are a third path this page does not describe: whatever mounts that service
establishes the caller first. What is below is the shape the inbound and downstream halves
have to take, and it is written down first because retrofitting either one is where governance
gets lost.

sutura is *intended to be* a **resource server** that also acts as a **client** on the way down: it
validates an incoming token, then obtains a downstream credential *as the calling subject*. Both
halves have to be right, and the second is where governance is won or lost.

Derived in part from Curity's OAuth developer skills (Apache-2.0) - see `VENDOR.md`.

## Validating an incoming access token

`sutura-http` validates one: `TokenValidator::verify` is on the request path the router builds, so
this section describes built behaviour rather than a design. Configuration is structured YAML
in `RawInbound` (`crates/sutura-config/src/raw.rs`), not environment variables:

| Field | Meaning |
| --- | --- |
| `key_set_file` | the authorization server's key set (a file path) |
| `key_set_url` | the same key set fetched from an `https` URL; exactly one of this and `key_set_file` is written |
| `authorization_server` | expected `iss` |
| `resource` | this service's identifier, expected in `aud` |
| `algorithms` | the accepted signing algorithms (required, never defaulted) |
| `transit_issuer` | `behind-gateway`: the issuer that must have signed the transit proof |
| `transit_audience` | `behind-gateway`: the audience the transit proof must carry |

Rules, all of them:

- Verify the signature against the key selected by the token's `kid`.
- **Accept only `algorithms`.** Let the library decide and it will honour the token's own
  `alg` - that is the `alg: none` and RS/HS confusion class.
- Check `exp` and `nbf` against current UTC.
- Check `iss` equals `authorization_server` exactly.
- Check `aud` **contains** `resource`. A token minted for another API must not work here;
  this is the check people omit, and it is the one that makes tokens transferable.
- Cache the JWKS in memory keyed by `kid`, fetch on miss, and make it thread-safe. Do not
  fetch per request, and do not refetch on every unknown `kid` without a bound - that is a
  denial-of-service lever handed to the caller.

Keep validation out of business logic. On failure return `401` with a `WWW-Authenticate`
header, `error="invalid_token"`, and a description that does **not** echo token contents. Log
at `warn` with the library's technical reason; log the reason, never the token.

## Authorizing on claims

Two layers, and both are needed:

1. **Coarse - scope.** Missing required scope is `403` with `WWW-Authenticate`,
   `error="insufficient_scope"`, and the required `scope`.
2. **Fine - claims.** Authorize each operation against the subject's claims. Reads are
   *filtered* to what the subject may see, not checked after the fact. A `403` for business
   authorization carries a plain body and **no** `WWW-Authenticate` header - that header means
   "your token is wrong", which here it is not.

Build a claims principal once, at the edge, and pass it inward. Authorization that re-reads
the raw token deep in a call stack is authorization nobody can audit.

## The downstream leg - where this service is different

The intent is that every query runs as the calling principal. Concretely:

**The port is built; the downstream leg is built and unproven, on BigQuery, ClickHouse and Oracle.**
`sutura_domain::identity::CredentialBroker` is the credential port, with production implementors in
`sutura-config` (`StaticCredentialBroker`, `DeclaredPrincipalBroker`). On ClickHouse the declared
map names the user each statement runs as (`EXECUTE AS`). On Oracle each question's session opens
with the caller's own verified token, for the database to run it as the user it maps that token to; no run has shown a database do so, and Oracle is supported as `shared-service-user` only, for now. On BigQuery the caller's own
verified assertion is federated through the declared pool, and the federated token is that
subject's own pool principal. That federation IS an RFC 8693 token exchange, at Google's STS -
performed by sutura's `GoogleSts`, which hands the driver only the access token, with no
service-account impersonation after it; no RFC 8707 `resource` is sent, and the driver never
refreshes the token. An anonymous caller is refused, never run as the deployment. The adapter venue observed it on fixture assertions, not on a served human caller. The bullets
below are the design every other leg is still held to.

- A broker mints a credential per request, from the request's own context. There is no service
  account fallback: a leg that cannot run as the subject is refused instead.
  **Downgrading to a service identity is the failure, not the recovery** - it silently converts
  "this user may not see these rows" into "here are the rows".
- Use RFC 8693 token exchange for the downstream token, and RFC 8707 `resource` indicators so
  the exchanged token is audience-restricted to the leg it is for. An unrestricted downstream
  token is a bearer token for everything that trusts the issuer.
- Exchange per request, cache narrowly if at all, and key any cache by subject **first**.
  Under row-level security a query-keyed cache is a cross-user leak.
- Record the whole principal chain in the audit sink before returning - including refusals.
  A refusal nobody can see is indistinguishable from a request that never happened.

## Reviewing a change here

The table applies to the change that *introduces* any of the above, and the first two rows are
already enforced: `sutura-http`'s token validator pins the algorithm list and sets the audience.
Row 5 holds by type - a refusal is an `Ok` outcome carrying a `RefusalReason`, not an error. Row 3
is the BigQuery leg above, built and unproven; the rest are still design, which is where a "no" is
the honest answer.

| Question | If the answer is no |
| --- | --- |
| Is `aud` checked against this service? | tokens for other APIs are accepted |
| Is the algorithm pinned by config, not by the token? | forgery via `alg` |
| Does every leg run as the subject? | a cross-user data leak, reported as success |
| Is the downstream token audience-restricted? | it is reusable wherever the issuer is trusted |
| Are refusals typed results rather than errors? | they will be caught and turned into a retry |
| Is anything cached keyed by query rather than subject? | a cross-user leak under RLS |

## Never

- Never log, trace, or include a token, assertion, or credential in an error. Credential-shaped
  types are newtypes with a hand-written `Debug`; keep new ones that way and unit-test that the
  secret is absent from `{:?}`.
- Never accept a token without `aud` verification "because the issuer is trusted".
- Never implement JWT verification by hand. Use the pinned library; check its version and
  advisories via `cargo-deny`.
