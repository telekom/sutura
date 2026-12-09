---
title: Inbound identity
description: How sutura verifies who asks - a token from your identity provider, or an assertion from a gateway.
---

# Inbound identity

Inbound identity tells sutura who asks. sutura checks a signed token from your identity provider
and gets a verified subject, its scopes and its groups. sutura uses the subject for the audit
record and for the scope check. A source with `posture: impersonation-at-source` also runs the
query as the caller: on BigQuery as the caller's own principal in a workload identity pool, and on
ClickHouse as the user that the caller's verified subject names. On Oracle, sutura accepts this
posture and opens a session with the caller's own token, but no run has shown an Oracle database
executing a query as the caller, so Oracle is supported as `shared-service-user` only, for now. No
other data system supports this posture.

The settings are under `security.inbound`. There are two modes, and there is no default:

| Mode             | Use it when                                                                        |
| ---------------- | ---------------------------------------------------------------------------------- |
| `direct`         | Callers send their own access token to sutura in `Authorization: Bearer`           |
| `behind-gateway` | A gateway authenticates the caller and sends sutura a signed assertion in a header |

Without a `security.inbound` block, sutura has no caller identity. Then `security.access_token`
authenticates the deployment, and every question runs with the access of the deployment.

## Settings for `direct`

| Key                         | Type        | Default                              | Meaning                                                                                                                       |
| --------------------------- | ----------- | ------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------- |
| `mode`                      | string      | required                             | `direct`                                                                                                                      |
| `resource`                  | `https` URI | required                             | The identifier that sutura publishes. `aud` must equal it exactly, unless `audience` is set                                   |
| `audience`                  | string      | none                                 | The value that `aud` must equal exactly instead: an `https` URI, or a client ID of letters, digits, `-`, `.` and `_`          |
| `extra_scope_claims`        | list        | none                                 | More claims that grant scopes, beside `scope`: `scp`, `roles`, or both                                                        |
| `authorization_server`      | `https` URI | required                             | The value that `iss` must equal exactly                                                                                       |
| `key_set_file`              | path        | required unless `key_set_url` is set | A JWK set, or one PEM public key or certificate, of the identity provider. Set this or `key_set_url`                          |
| `key_set_url`               | `https` URL | none                                 | The `jwks_uri` of the identity provider, instead of `key_set_file`                                                            |
| `key_set_max_stale_seconds` | integer     | `3600`                               | How long the keys verify after the last look that read a usable key set, 300 to 86400                                         |
| `max_token_bytes`           | integer     | `8192`                               | Maximum token bytes, excluding the header name and scheme; 1 to 12288                                                         |
| `algorithms`                | list        | required                             | The accepted algorithms, of one key family: `RS256`, `RS384`, `RS512`, `PS256`, `PS384`, `PS512`, `ES256`, `ES384` or `EdDSA` |
| `token_type`                | string      | `at+jwt`                             | The required `typ` header. `any` turns the check off                                                                          |
| `accept_any_token_type`     | boolean     | `false`                              | Must be `true` beside `token_type: any`                                                                                       |
| `address_claim`             | string      | `email`                              | The claim that holds the caller's address for a `domain_delegation` source. See [The caller's address](#the-callers-address)  |
| `accept_address_claim`      | boolean     | `false`                              | Must be `true` beside an `address_claim` other than `email`                                                                   |

`direct` cannot be used with `security.access_token`, because both use `Authorization: Bearer`.

## Settings for `behind-gateway`

| Key                               | Type        | Default                                     | Meaning                                                                                                                             |
| --------------------------------- | ----------- | ------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `mode`                            | string      | required                                    | `behind-gateway`                                                                                                                    |
| `transit_header`                  | string      | required                                    | The header that holds the assertion                                                                                                 |
| `transit_issuer`                  | `https` URI | required                                    | The issuer that must sign the assertion                                                                                             |
| `transit_audience`                | string      | see below                                   | The `aud` of the assertion: an `https` URI or a path that starts with one `/`                                                       |
| `transit_request_path_prefix`     | string      | see below                                   | The alternative to `transit_audience`: the `requestPath` of the assertion must start with this or equal it without the trailing `/` |
| `transit_audience_absent_because` | string      | required with `transit_request_path_prefix` | The written reason `transit_audience` is absent                                                                                     |
| `granted_scopes`                  | list        | none                                        | The scopes of an assertion that has no `scope` claim                                                                                |
| `key_set_file`                    | path        | required unless `key_set_url` is set        | A JWK set, or one PEM public key or certificate, of the gateway                                                                     |
| `key_set_url`                     | `https` URL | none                                        | The JWK set URL of the gateway, instead of `key_set_file`                                                                           |
| `key_set_max_stale_seconds`       | integer     | `3600`                                      | As for `direct`                                                                                                                     |
| `max_token_bytes`                 | integer     | `8192`                                      | Maximum token bytes, excluding the header name and scheme; 1 to 12288                                                               |
| `algorithms`                      | list        | required                                    | The accepted algorithms, as for `direct`                                                                                            |
| `transit_token_type`              | string      | required                                    | The `typ` that the gateway sets, or `any`                                                                                           |
| `transit_max_lifetime_seconds`    | integer     | `120`                                       | The longest accepted `exp - iat`, 1 to 3600                                                                                         |
| `accept_long_transit_lifetime`    | boolean     | `false`                                     | Must be `true` for a lifetime above 300                                                                                             |
| `transit_single_use`              | boolean     | `false`                                     | Admit each assertion once, by its `jti`                                                                                             |
| `address_claim`                   | string      | `email`                                     | As for `direct`                                                                                                                     |
| `accept_address_claim`            | boolean     | `false`                                     | As for `direct`                                                                                                                     |

Some gateways authenticate the calling application, for example with its OAuth 2.0 client
credentials, and replace its token with their own assertion in `Authorization: Bearer`. For such a
gateway, set `transit_header: authorization`. sutura then reads the assertion after the `Bearer`
scheme, and `security.access_token` cannot be set, because both use `Authorization: Bearer`. Behind
such a gateway, the subject is the application that the gateway's assertion names.

The gateway and sutura must be on a trusted network path. An assertion is not bound to one
request, so keep its lifetime short. With `transit_single_use: false`, sutura accepts one assertion
again and again until its `exp` plus 30 seconds: at most `transit_max_lifetime_seconds` plus 30
seconds after its `iat`, 150 seconds at the default. See
[Single use](../serving-behind-a-gateway.md#single-use).

Exactly one of `transit_audience` or `transit_request_path_prefix` must be set; sutura refuses to
start with both or with neither. A gateway that signs no `aud` claim and instead binds the
assertion to the provider through a `requestPath` claim uses `transit_request_path_prefix` (a
path that starts and ends with exactly one `/`) and must also give
`transit_audience_absent_because`, the written reason `transit_audience` is absent. sutura then
refuses an assertion whose `requestPath` is missing, or neither starts with the configured
prefix nor equals it without its trailing `/` (the bare base path), and refuses one that carries an `aud` claim at all - this mode never compares one, so admitting it
would be an unchecked second binding.

This binding is only as strong as the gateway's own path routing: sutura never sees the request the
caller made to the gateway, only the `requestPath` the gateway wrote into the assertion. Every
provider sharing the issuer can mint an assertion naming any prefix, so [the key set](#the-key-set)
still has to hold only this gateway's own keys. `transit_audience` is also what the host allowlist
derives a host entry from (see [`server.allowed_hosts`](../serving-behind-a-gateway.md)); a
deployment using `transit_request_path_prefix` instead must set that allowlist explicitly.

## Token size

`security.inbound.max_token_bytes` applies to both modes, to `/v1` and to the HTTP
`/mcp` mount. The default is 8192 bytes and the fixed ceiling is 12288. Zero and
values above the ceiling refuse startup. The check runs before JWT decoding or key lookup.
An oversized token receives `401`, an `invalid_token` challenge, and a detail naming the
configured limit and actual token byte count. The log records the same counts, never the token.
This size failure is the exception to the gateway mode's usual absence of a Bearer challenge.

The ceiling is below the current HTTP/2 header-list limit of 16384 bytes; other headers consume
that same allowance. HTTP/1 uses the implementation's 417792-byte buffer bound. Neither bound
guarantees a request reaches the token check. Ingress routers and proxies have their own limits,
which may reject a request earlier; raising this setting does not raise those limits.

Prefer a smaller token: remove unnecessary group lists and other unused claims at the issuer.
Operations use `scope`, plus `scp` or `roles` when `extra_scope_claims` declares them.
Groups serve configured `security.audience_mapping` and source billing group selection; keep
the memberships those mappings need.

## The key set

sutura reads `key_set_file` before it opens the listener, and it does not start if the file is not
a usable key set. It reads the file again 60 seconds after its last read, and when a token names an
unknown `kid`, at most once every 30 seconds. To rotate keys, replace the file, and wait 60 seconds
after the file holds the new key before the gateway signs with it. Behind a gateway, a key that leaves
the file verifies for `transit_max_lifetime_seconds` plus 30 seconds more, unless the new key keeps
its `kid` - see [Rotating the keys](../serving-behind-a-gateway.md#rotating-the-keys).

`key_set_url` reads a JWK set from that URL the same way, at the same times. Set `key_set_file` or
`key_set_url`, not both. The URL must be `https`, with no query or fragment. sutura does not follow a
redirect, accepts only a `200` of at most 64 KiB, and gives up on one read after 10 seconds. It
trusts `security.outbound.transport_anchors` when that is set, and the built-in web roots when not.
If the last look at the file or the URL failed to read it and a token names an unknown `kid`, the
answer is `503 identity_unavailable` with no challenge, and the keys sutura already has keep
verifying. A document sutura reads and refuses is `401`. An unknown `kid` less than 30 seconds after
a look that read the source is `401` too, because sutura does not look again so soon.

The keys verify for at most `key_set_max_stale_seconds` after the last look that read a usable key
set. After that, every token gets `503 identity_unavailable` with no challenge, whatever its `kid`,
until a look reads a usable key set again. This is the same for a source that cannot be read and
for a document sutura refuses. Each look that finishes without a usable key set logs `stale_for_ms`
and `max_stale_ms`, so you can alert before the limit.

The file is a JWK set, or one PEM key: a single `PUBLIC KEY` block, or a certificate followed by its
chain. A file that starts with `-----BEGIN ` is read as PEM. Only the first certificate is a key,
and its validity period is not checked. The key id of a PEM key is its RFC 7638 SHA-256 thumbprint,
so a token must carry that thumbprint as its `kid`. A file with a private key, or with a second
public key, does not load.

## Related settings

| Key                            | Default | Meaning                                                                                                                    |
| ------------------------------ | ------- | -------------------------------------------------------------------------------------------------------------------------- |
| `security.identity`            | none    | `single-user` or `multi-user`. Required when a source is declared                                                          |
| `security.single_user_because` | none    | Your reason for `single-user`. Required with it                                                                            |
| `security.audience_mapping`    | empty   | Maps a `groups` claim value to the catalog audiences that it can see                                                       |
| `server.agent_surface.enabled` | `false` | Mounts `/mcp`. Needs `security.inbound`, except on a guarded `single-user` deployment ([Serving over HTTP](../serving.md)) |
| `server.allowed_hosts`         | empty   | More `Host` names to answer, beyond loopback and the host of `resource`                                                    |

## Scopes

The `scope` claim of a verified token decides what the caller may do:

| Scope                 | Allows               |
| --------------------- | -------------------- |
| `sutura:catalog.read` | Read the catalog     |
| `sutura:metrics.ask`  | Ask a question       |
| `sutura:sql.run`      | Use the raw SQL tool |

A verified caller without one of these scopes gets `403 insufficient_scope`. A scope that names
none of these grants nothing.

In `direct`, `extra_scope_claims` also reads `scp` and `roles`. Each is a space-delimited string or
a list of strings. sutura adds their scopes to the scopes of `scope`. When the setting is not set,
sutura reads only `scope`.

Behind a gateway, `granted_scopes` gives scopes to an assertion that has no `scope` claim. All
subjects that the gateway signs an assertion for without `scope` get these scopes, so sutura writes
them to the start-up log at `WARN`. An assertion with a `scope` claim, also an empty one, gets only
the scopes of that claim. `granted_scopes` cannot hold `sutura:sql.run`.

## Workload Authorization Grant for MCP clients

Use an external OAuth authorization server to pilot agent-to-agent calls to sutura's MCP surface.
The [Workload Authorization Grant draft][wag] lets an agent authenticate as itself without
per-agent client registration. The [experimental MCP extension][mcp-wif] defines this exchange
for MCP clients. Both are works in progress. This path uses MCP over HTTP. Support for the
separate Agent2Agent (A2A) protocol would require its own transport decision.

1. The operator registers the workload identity provider at the authorization server. The server
   pins the trusted issuer and keys, checks the grant's type, audience and lifetime, and applies
   tenant and workload policy, including replay protection appropriate to the deployment.
2. The agent obtains a signed grant from its workload identity provider and presents it to the
   authorization server's token endpoint with the canonical MCP URI as `resource`. The grant's
   audience identifies the authorization server. The issued access token's audience identifies
   the MCP resource.
3. The agent sends the resulting access token to sutura as `Authorization: Bearer`. Enable
   `server.agent_surface.enabled` and configure `security.inbound` in `direct` mode with the
   authorization server's issuer and keys and the MCP resource URI. For this pilot, require
   the default `at+jwt` token type and use an authorization server that can issue compatible
   JWT access tokens with the intended sutura scopes.

The authorization server must issue a stable, distinct access-token `sub` for each workload in
its trust domain. If one issuer serves multiple tenants, it must prevent subject collisions across
them. sutura attributes the request to the access-token issuer and subject. The WAG assertion
belongs at the token endpoint, where the workload identity provider's keys are trusted. Keep
the MCP verifier's token type and audience checks pinned to the access token so that an assertion
presented to MCP is refused.

Start with a catalog-only grant (`sutura:catalog.read`). Tool scopes authorize operations. The
configured source posture still determines whose access governs query results. WAG represents
the workload acting for itself. Human delegation and downstream execution as the workload need
separate authorization and evidence.

Before claiming interoperability, run a served MCP pilot with a real WAG-capable client and
authorization server. Check that the issued token can list and call `describe_catalog`, that the
same token cannot call `ask_metric`, and that MCP refuses a direct grant and an access token for a
different resource. Verify that two workloads have distinct request identities and that a grant
from an untrusted tenant is refused at the authorization server. Any claim about query execution
as the workload also needs a source-side principal check.

[wag]: https://datatracker.ietf.org/doc/draft-carleton-workload-authz-grant/
[mcp-wif]: https://github.com/modelcontextprotocol/ext-auth/blob/main/specification/experimental/workload-identity-federation.mdx

## The caller's address

A BigQuery source with `domain_delegation` runs each query as the Google account with the caller's
address. By default sutura reads the address from `email`, and only when `email_verified` is `true`.

Some issuers never send `email_verified`, or send the Google address in another claim. For them, set
`address_claim` to the claim that holds the address, for example `upn`, or `sub` behind a gateway
that names the user in `sub`. sutura then reads that claim without `email_verified`, so the claim
must be one that the issuer verifies and that users cannot change. sutura does not start unless
`accept_address_claim: true` is set beside it, and it logs one `WARN` at each start.

The claim must occur once in the token and hold one address: one `@`, printable ASCII, no spaces,
at most 254 bytes. sutura does not change the case of the address. A token without such a value has
no address, and a `domain_delegation` source refuses that caller with `credential_unavailable`.
Writing `address_claim: email` is the default, and it still requires `email_verified: true`.

To limit which addresses a source runs as, whatever claim they come from, set
`domain_delegation.address_domains` on the source. See
[BigQuery](data-systems/bigquery.md#settings).

## Microsoft Entra ID

An Entra access token has `typ: JWT` and the application ID of your API in `aud`. Set:

- `authorization_server`: `https://login.microsoftonline.com/<tenant>/v2.0`.
- `key_set_file`: a copy of `https://login.microsoftonline.com/<tenant>/discovery/v2.0/keys`. Entra
  rotates its keys, so refresh the file on a schedule.
- `token_type: any` and `accept_any_token_type: true`.
- `audience`: the application ID of the API.
- `extra_scope_claims: [scp, roles]`: `scp` holds the delegated scopes of a user, and `roles` holds
  the app roles assigned to the caller, an application or a user.

In the app registration of the API, set `accessTokenAcceptedVersion` to `2`. A version 1 token has
a different issuer, and sutura refuses it. Register the API separately from every client: with
`extra_scope_claims` set, a token must name its client in `azp`, and the client must differ from the
API.

An Entra access token has no `email_verified`, so a `domain_delegation` source refuses every caller
by default. Entra sends `upn` in a version 2 access token only when the app registration of the API
adds it as an optional claim. Then set `address_claim: upn` and `accept_address_claim: true`, and
set `domain_delegation.address_domains` to the domains of your tenant. Microsoft documents `upn` as
a value for display only, so the acknowledgement is yours: sutura cannot verify it. Do not use
`preferred_username`, which Microsoft documents as mutable.

## ClickHouse token checker

A [ClickHouse source with token sign-in](data-systems/clickhouse.md#token-sign-in) needs a token
checker that you run. Keycloak cannot answer the request of ClickHouse itself: ClickHouse sends
`GET` with `Authorization: Basic`, the userinfo endpoint of Keycloak expects `Authorization: Bearer`,
and its introspection endpoint expects `POST` with client authentication.

Run a small checker in front of Keycloak. For each request, the checker:

1. Reads the user and the token from `Authorization: Basic`.
2. Verifies the signature of the token with the JWKS of the issuer.
3. Verifies the `iss` and `exp` claims, and that `aud` is the ClickHouse audience: the `audience`
   of the last hop in `delegation`.
4. Makes sure that the `sub` of the token is the Basic user.
5. Sends `200` if all checks pass, or `401` if one fails.

Keycloak puts the ID of the user in `sub`, so each ClickHouse user is named by that ID.

## Example

This is `conf/base.yaml` of the [multi player](../examples/multi-player.md) example. Keycloak is the
identity provider:

```yaml
--8<-- "examples/multi-player/conf/base.yaml"
```

[Serving over HTTP](../serving.md) has the complete serving settings: tokens, TLS and rate limits.

## Several identity providers

`security.inbound` also accepts a list. Every entry requires a stable `id` and a literal MCP
`path`, beside its mode's existing token and key settings. For example:

```yaml
security:
  inbound:
    - id: warehouse
      path: /warehouse/mcp
      mode: direct
      resource: https://sutura.example.com/warehouse/mcp
      authorization_server: https://first.example.com
      key_set_file: /etc/sutura/first-jwks.json
      algorithms: [ES256]
    - id: inventory
      path: /inventory/mcp
      mode: direct
      resource: https://sutura.example.com/inventory/mcp
      authorization_server: https://second.example.com
      key_set_file: /etc/sutura/second-jwks.json
      algorithms: [ES256]
```

A gateway entry uses its existing `behind-gateway` settings. Ids, issuers and audiences must
be distinct. Two direct verifiers cannot share a path; a direct and a gateway verifier can.
MCP first restricts verification to that path. The unverified issuer only selects one verifier,
which still checks signature, audience, token type and lifetime. A request presenting credentials
in two configured locations is refused. The versioned API and Flight select across all entries;
when several direct verifiers are possible, their generic challenge chooses no authorization server.

Each direct path publishes `/.well-known/oauth-protected-resource` followed by its MCP path.
Its resource URL must have that exact path. A challenge advertises that document only when the
request reproduces the configured resource URL. A gateway-only path publishes no document.
The legacy single object keeps its existing discovery URL and defaults to id `primary`, path `/mcp`.

With several verifiers, every source must declare `admitted_by: [warehouse]`, or another explicit
list of configured ids. An empty list admits nobody. With one verifier, omission admits that
verifier. Both shipped credential brokers check the whole requested source set before constructing
or exchanging credentials; a denied source refuses the operation. Caller-run sources admit direct
verifiers only; a delegation source admits exactly one. Custom in-process broker implementations
remain a trust boundary.

Caller state uses `(verifier id, exact signed sub)`, including spend windows, compute contexts and
the authenticated rate quota shared by API, MCP and Flight. The outer network abuse quota remains:
callers behind one address still share it. Catalog knowledge and scopes are computed from each
request's verified grants. Backend principals and addresses keep their original spelling; internal
caller isolation does not imply different database accounts. A reading grant authenticates verifier
provenance and caller digest; workers trust the granting node's attestation and check their own
source admission declaration. This does not establish a served human impersonation venue.
