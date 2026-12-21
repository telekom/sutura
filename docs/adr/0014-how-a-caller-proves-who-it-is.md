---
title: How a caller proves who it is
description: The other half of the identity path - leg 1, from the caller to sutura - decided because a credential per leg decides only leg 2 and three things already in the plan depend on a claim shape nothing issues. Two inbound modes with no default - this deployment is the resource server, or it validates a proof that the request transited a component that already authenticated the caller - and the deployment token that exists today authenticates a deployment and is neither. In the direct mode the chain to a cloud source needs TWO exchanges rather than one, because our own audience check and a workforce pool provider's required audience cannot both be met by one token. Three client-registration mechanisms rather than one, client-assertion authentication as well as a client secret, an audience validated against our own resource identifier no matter what the client sends, and per-caller ceilings derived from scopes rather than from the question.
---

# How a caller proves who it is

Status: **accepted, and the mechanism is built. Four things this record describes are not, and one
sentence of it was wrong about what the code could support** - the ninth amendment built item 1
of *Not built* - see *What is built, and what of this
record is not* at the foot, and *The correction review forced* inside it. That section is the authority
on the state: every "not built" in the body below it is older than the code, and Decision 1's wording
about a *proof that the request transited* a component is corrected there rather than quietly rewritten
in place.

[A credential per leg](0008-a-credential-per-leg-for-the-calling-subject.md) decides **leg 2** - sutura to a
source, as the asking subject - in detail, and says at its head that both halves of the identity path are
cheap to decide now and expensive to retrofit. It then decides one half. This record is the other:
**leg 1, from the caller to sutura.**

It exists because the gap is not theoretical. Three things already in
the implementation plan, since deleted, consumed a claim shape that nothing currently issues:

| What depends on it                                                      | What it needs and cannot get                                                                                                                                                                            |
| ----------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `feat/agent-surface-scope` - advertisement filtered by scope            | A scope, on something. There is no issuer, so the filter has nothing to read                                                                                                                            |
| [A raw SQL tool, off by default](0013-a-raw-sql-tool-off-by-default.md) | "A caller without the scope does not see it advertised" is that record's load-bearing mechanism                                                                                                         |
| `feat/credential-port`                                                  | [The plan](0009-the-plan-from-one-source-to-many.md)'s Decision 1 leaves open who performs the exchange and what audience the inbound token carries - and says that answer decides the port's signature |

The third is the sharp one. `feat/credential-port` is in the stack with nothing ahead of it that answers the
question its own record says must be answered first. So this is not a feature waiting its turn; it is a
prerequisite that was never written down.

## What exists today, and why it is not this

`sutura-http` holds a bearer gate. **It authenticates the deployment, not the caller** - `AGENTS.md` says so
in the crate table, and this record does not change it. One shared token proving that a request came from
somewhere entitled to reach this service is a perimeter control. It cannot say which person is asking, so it
cannot select a scope, cannot key a budget, and cannot be the subject leg 2 executes as.

Both survive, and they answer different questions:

- the deployment token: *may this caller reach this service at all*
- leg 1: *who is asking, and what may they ask for*

A deployment that has only the first is a single-user deployment, which
[a credential per leg](0008-a-credential-per-leg-for-the-calling-subject.md) part 5a already describes as a
first-class shape rather than a degraded one. Multi-user needs both.

## Decision 1: two inbound modes, and neither of them is a default

A deployment either **is** the resource server or **sits behind a component that already authenticated
the caller**. Both are real, both are supported, and the difference is one fact rather than two code
paths - so it is a closed enum with a required key, in the shape `TlsTermination` already uses here:

```rust
/// How the identity of a caller reaches this deployment. Printed at startup, per deployment.
pub enum InboundIdentity {
    /// This deployment is the resource server. It validates the caller's token itself:
    /// signature, issuer, expiry, and an audience matching its own resource identifier.
    Direct { resource: ResourceIdentifier, authorization_server: IssuerUrl },
    /// A fronting component authenticated the caller. This deployment validates a
    /// short-lived proof that the request transited that component, and derives the
    /// subject from the token that arrives with it.
    BehindGateway { transit: TransitProof },
}
```

**`BehindGateway` does not mean "trust a header", and the type is what stops it meaning that.** A
component asserting an identity in a header is not authentication - anything that can reach the port
can write that header. What the variant carries is a **proof the request transited the component**,
validated on every request, and the subject is still derived by us from a token rather than read from a
string somebody set. The failure this prevents is the one that is invisible in a diff: a header named
`x-authenticated-user` that means "authenticated" because of where it is *expected* to come from.

**No default, so a deployment that says nothing does not start.** Both defaults are wrong: defaulting
to `Direct` makes a gateway deployment reject every caller, and defaulting to `BehindGateway` makes a
directly exposed deployment accept a forged proof. This is the same argument
[a credential per leg](0008-a-credential-per-leg-for-the-calling-subject.md) part 5b makes for a
source's identity posture, and the same one `Environment` already wins by being a parsed enum rather
than a string with a fallback.

### What each mode owns

|                                                        | `Direct` | `BehindGateway`                              |
| ------------------------------------------------------ | -------- | -------------------------------------------- |
| Key-set fetch, caching and rotation                    | **ours** | the component's                              |
| Algorithm pinning, and refusing `none`                 | **ours** | the component's                              |
| Audience validated against our own resource identifier | **ours** | n/a - the token was minted for the component |
| Validating a transit proof                             | n/a      | **ours**                                     |
| Deriving the subject and the principal chain           | **ours** | **ours**                                     |
| Performing the exchange for leg 2                      | **ours** | **ours**, unless the component performs it   |

The last two rows are the point: **the mode changes who authenticates the caller, and changes nothing
about who is responsible for the chain or for leg 2.** A gateway that authenticates is not a gateway
that impersonates.

### Three things `Direct` newly owns, and each has a standard way to get it wrong

- **Key rotation.** Cache the key set, honour its cache headers, refetch on an unknown key id - and
  **rate-limit that refetch.** Without the limit, a forged key id turns every request into an outbound
  call to the authorization server, which is a denial-of-service primitive pointed at our own
  dependency. This repository already treats availability as a security property rather than an
  operational one, so it belongs here rather than in a runbook.
- **Algorithm pinning.** Pin the accepted algorithms; never read the algorithm out of the token being
  validated; refuse `none`; refuse a symmetric algorithm where an asymmetric one is expected. Algorithm
  confusion is the classic direct-validation defect and it is silent when it works.
- **Nothing else validates the token.** Behind a gateway a bug in our validator is a second line of
  defence failing. Direct, it is the whole authentication story. **So this is the deliberate opposite of
  how the metrics registry is decided in the same change: hand-roll a text exposition format, never
  hand-roll signature verification.** The asymmetry is the point - one is a format, the other is
  cryptography.

## Decision 2: in the direct mode, sutura is an OAuth 2.1 resource server

The chain, and every step of it is a thing a client does rather than a thing we document:

1. An unauthenticated request is refused with a challenge naming where to look.
2. The client reads **protected-resource metadata** to learn which authorization server governs this resource,
   and what our resource identifier is.
3. The client reads that **authorization server's own metadata** to learn its endpoints.
4. The client **registers**, by one of three mechanisms below.
5. Authorization code flow **with PKCE**.
6. The client presents an access token **audience-bound to us**, which we validate ourselves.

**"Does the identity provider support OAuth" is not an acceptance criterion**, and stating that plainly is
half the value of this record. Every provider supports OAuth. What decides whether a client can actually
connect is which registration mechanism the provider offers, whether it will issue a token for a resource
identifier that is ours, and whether it supports the client authentication method the client has. Those are
three separate yes-or-no questions and a deployment can fail on any one of them with OAuth fully supported.

### 1. Three registration mechanisms, not one

A deployment must be able to register a client by **any** of:

- a **client-metadata-document** style, where the client is identified by a URL that serves its own metadata
- **dynamic registration**, where the client registers itself at an endpoint
- **manual, per-client** registration, where an operator creates the client out of band

Not a preference list - three supported paths. The reason is that client families differ and we do not control
them: at least one widely deployed family treats dynamic registration as legacy and will not use it, while
others implement nothing else. A deployment that supports one mechanism excludes client families for a reason
that has nothing to do with its security posture.

**The failure this prevents** is the one that costs a week: the provider is fine, the token is fine, and the
client cannot register, so the integration is declared broken at the wrong layer.

### 2. Client-assertion authentication, as well as a client secret

A confidential client must be able to authenticate with an **asymmetric JWT assertion** and not only with a
shared secret. A secret is a symmetric credential held by two parties, and rotating it is a coordinated
outage; an assertion is a signature over a key the client never sends. Supporting only the secret form makes
the better mechanism unavailable to a client that already has it.

### 3. The audience is validated against our own resource identifier, whatever the client sends

**This is the security decision in the record.** A token is accepted only if its audience matches the resource
identifier this deployment declares for itself. A client may also send a resource indicator to ask its
authorization server for a correctly scoped token - that is welcome, and it is an **optimisation**, because it
makes the token narrower before it ever reaches us. It is never the thing that makes the token safe.

The distinction matters because the two are easy to conflate and the failure is silent: a deployment that
trusts the client's indicator accepts a token minted for somebody else's resource, presented by a client that
asked nicely. The check is ours, it is unconditional, and it is not skippable when the indicator is absent.

**A token with no audience, or an audience we do not recognise, is refused as unauthenticated** - a transport
concern, before the domain sees a caller at all, which is the same placement
[a credential per leg](0008-a-credential-per-leg-for-the-calling-subject.md) part 6 already gives an expired
assertion.

### 4. Ceilings come from the token's scopes, never from the question

A per-caller limit lives on the request context and is **derived from the claims**, not read from anything the
caller sends with its question. A question carrying its own limit is a question that raises its own limit.

This is the same argument as the one that keeps a subject off the `Query`:
[a credential per leg](0008-a-credential-per-leg-for-the-calling-subject.md) rejects a subject field in the
strongest available terms - *a caller that states its own identity does not have one* - and a caller that
states its own ceiling does not have one either. `deny_unknown_fields` already makes the attempt a named parse
error.

What this composes with, rather than replaces, and the shapes differ per bound:
[the plan](0009-the-plan-from-one-source-to-many.md) Decision 3 makes the working-set ceiling
**query-wide, with no per-source override at all** - a source declaration that tries to set one is
refused at parse - while the **deadline** is the one that takes a per-source override. A scope-derived
ceiling is a third shape again: **per caller**. So a deployment can be generous globally and narrow for
one caller, which is what a ceiling is for, and it cannot be generous globally and narrow for one
source on the working set, which is deliberate.

## Decision 3: the exchange chain differs per mode, and BigQuery is where that shows

[A credential per leg](0008-a-credential-per-leg-for-the-calling-subject.md) works the BigQuery chain out
in detail and reaches it through a fronting component: *the gateway is registered as an OIDC provider on
a workforce pool.* In the `Direct` mode there is no such component to register, and that single change
surfaces a conflict the gateway was absorbing.

**Two requirements land on the same token and cannot both be met by it:**

| Requirement                                                                                                                                                                                                                                               | Demanded `aud`                |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------- |
| Decision 2 above: we validate the audience against **our own** resource identifier, unconditionally                                                                                                                                                       | sutura's resource identifier  |
| 0008's own verified trap: the ID token posted to the Security Token Service must carry the **workforce provider's configured client ID**, which is *not* the `audience` value sent to the exchange endpoint - the opposite convention from workload pools | the pool provider's client ID |

Both ways of forcing one token to satisfy both are wrong. Making our resource identifier *be* the pool
provider's client ID lets a cloud pool's configuration dictate this service's own identity, and couples
every deployment's inbound audience to one source's setup. Skipping our own audience check is precisely
what makes a token minted for somebody else's resource acceptable here.

**So the chain has two exchanges in `Direct` and one in `BehindGateway`:**

```
Direct
  inbound token, aud = sutura                    leg 1, we validate this
    -> delegation exchange at the caller's IdP   NEW: aud = pool provider client ID
    -> Security Token Service, RFC 8693          0008's chain starts here
    -> federated token, principal = the person
    -> BigQuery

BehindGateway
  the component's token already IS the pool provider's token
    -> Security Token Service, RFC 8693
    -> ... as above
```

That asymmetry is an argument for supporting both modes rather than only the direct one: a deployment
whose IdP cannot perform the first exchange can still reach BigQuery behind a component that can.

**The verification this is blocked on, and it can invalidate the adapter rather than delay it.** The
Security Token Service wants a subject token type of `urn:ietf:params:oauth:token-type:id_token`. A
delegation flow at an enterprise IdP characteristically returns an **access** token for the downstream
resource, not an ID token for an arbitrary audience. **So: can the deployment's IdP mint an ID token
whose audience is a third party's client ID?** If it cannot, the fallbacks are a pool provider
configured to accept that IdP's access token, a SAML provider on the pool, or conceding that this leg
requires the `BehindGateway` mode. This belongs in the plan with the same treatment the Postgres SASL
question already gets - *blocked on one verification, to do FIRST* - because the answer decides whether
an adapter is buildable, not when.

**Corrected, and this is the premise the rest of the two-exchange chain rests on, so read it before
planning from that paragraph.** *The Security Token Service wants `id_token`* is too broad, and the
built exchange contradicts it: `sts.rs` declares
`urn:ietf:params:oauth:token-type:jwt` as the subject token type, sends it, and a test asserts the
sent value. **A WORKLOAD pool accepts `jwt`, and that is what shipped.** The `id_token` question is
the WORKFORCE-pool one - the path described further up this record, where the principal is the person
rather than a service account - and it is still open, which is why the paragraph is kept rather than
deleted. What changes is its scope: it blocks the workforce chain, not the adapter, and the adapter is
built. Anyone planning the enterprise chain from this record was planning against the wrong token
type for the half that already works.

**Per source, one audience, from one decision.** 0008 already rejects one `mint` call per leg because it
puts the subject and the deadline in N places, and notes that RFC 8707 wants N audience-restricted
tokens from one decision anyway. This is that shape made concrete: PostgreSQL 18's SASL OAUTHBEARER
needs a token its own validator module accepts, which is a third audience again. Oracle is **decided, and it is not an
exchange target**: [a credential per leg](0008-a-credential-per-leg-for-the-calling-subject.md) verified
that the database side does support token authentication with an enterprise issuer or cloud IAM tokens,
found that no production-viable Rust crate exposes it, and therefore declares `SharedServiceUser` only
with impersonation DEFERRED. So Oracle needs no audience here at all until that deferral closes. An
earlier version of this paragraph said the verification was still pending; it had already landed, in a
commit later than this record's own.

**What sutura holds to perform an exchange, and it is the most sensitive value in the deployment.** A
client credential at the authorization server, and the asymmetric assertion form of Decision 2 is
strongly preferred over a shared secret - rotating a shared secret is a coordinated outage across two
parties. Either way, **whoever holds it can obtain tokens for any subject this deployment can
impersonate**, which makes it a higher-value target than the deployment token and than any single
source's credential. It is a `Secret`, it never reaches a log, an error or a `Debug`, and it deserves a
named rotation story rather than an implicit one.

**Caching exchanged tokens is where this gets dangerous.** A cache keyed on the subject and the audience
with a margin before expiry is the difference between one outbound round trip per question and three.
Keyed wrongly it hands one person's token to another - the same failure class as the dirty-connection
case 0008 part 8 already writes a test for, and the same reason `LegCredentials` carries one subject
field rather than a per-leg one. Three rules: never key across subjects, never let an entry outlive the
subject's own session, and treat a cache hit as a credential read rather than as a memoized computation.

**And the authorization server becomes a hard runtime dependency.** No exchange, no query. 0008's
refusal table already has the right instinct - a broker that cannot be reached is a `503` from the `Err`
side rather than a refusal, because nothing about the question was wrong - and the requirement that
follows is that it stay **distinguishable from a dead data system**. A caller told "unavailable, retry"
against an authorization-server outage will retry successfully; one told the same against a bound that
will fire again retries forever. Two very different causes must not collapse into one message.

## What this makes possible, and what it does not

**Possible:** scope-filtered advertisement; the raw tool's gate; a budget keyed on a principal; and the
audience question that
[the plan](0009-the-plan-from-one-source-to-many.md)'s Decision 1 leaves open, which is what unblocks the
credential port.

**Not delivered, and it must not be read as delivered:** leg 1 proves who is asking. It does **not** make a
source execute as that person - that is leg 2, and it needs a credential per leg plus a source that declares
it can impersonate. A deployment with leg 1 and no leg 2 knows who is asking and still reads every row as one
identity. Writing both into one configuration block without saying which does what is how a deployment
believes it has per-user access because it has authentication, and
[transport security for a source](0010-transport-security-for-a-source.md) records the same confusion for
mutual TLS.

## Consequences

- The first inbound dependency that must **verify** a signature enters the tree. `sutura-http` presents a
  chain today and verifies none, so this is a supply-chain change and belongs in the same review as the code
  that needs it.
- The transport grows a challenge, protected-resource metadata it serves about itself, and a validator. All of
  it is transport: it parses a wire shape and produces a domain value, and it decides nothing about what a
  question may ask.
- `Caller` becomes a domain value with claims behind it, and the principal chain from
  [the plan](0009-the-plan-from-one-source-to-many.md) - human, then agent, then task - is what it carries.
  Both tail positions are absent at first, and that is the point of building it early.
- **A single-user deployment is unaffected.** It has one identity, statically configured, and no per-request
  identity to establish. Nothing here becomes required for the shape that ships today.
- A new stack row, before `feat/credential-port`, and the audience sentence in
  [the plan](0009-the-plan-from-one-source-to-many.md)'s Decision 1 becomes a pointer here instead of an open
  question.

## What is not decided

- **Which authorization server.** A deployment's own, and this record deliberately names none: the three
  registration mechanisms exist precisely so the choice is the deployment's.
- **Whether an inbound client certificate sits beside this.**
  [Transport security for a source](0010-transport-security-for-a-source.md) leaves the same question open from
  the other side, and the answer is the same shape: a certificate proves which deployment is calling, leg 1
  proves which subject is asking, and they compose rather than substitute.
- **Token lifetime, refresh, and what a long-running agent task does when its token expires mid-question.** The
  deadline bound makes a question shorter than any sane token lifetime, so this is a question about a session
  rather than about a query - but it is unanswered.
- ~~**Where scopes are authored.**~~ **Answered by `feat/agent-surface-scope`: a scope names a capability, never a
  metric.** The leaning recorded here was right and the argument it was missing is that a catalog edit must not be
  able to change what a token means. A scope naming `revenue` puts the authorization server's vocabulary under the
  catalog's version: adding a metric silently grants it to every token holding a wildcard, and renaming one revokes
  a grant nobody edited - an authorization change made by a definition author, in a repository the authorization
  server does not read. `sutura_app::Capability::scope` is two fixed literals no catalog can move, pinned by value
  in a test because an authorization server is configured with them by hand. What is still open is whether a
  *deployment* may author additional scopes of its own; nothing reads one today.

## What is built, and what of this record is not

Added when leg 1 landed. **This section is the authority on the state of the code**, and where it
contradicts a sentence above it, it wins: the body was written before any of it existed and its "not
built" statements are older than the implementation.

### Built

| Decision                                                                           | Where                                                                      | The mechanism, not the intent                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ---------------------------------------------------------------------------------- | -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Two modes, no default                                                              | `sutura_config::inbound`                                                   | `InboundIdentity` is a closed enum. A `security.inbound` block with no `mode` is `SettingsError::InboundModeUndeclared` and the process does not start. **A deployment with no block at all is a single-player deployment and is unaffected**, which is the consequence this record already names                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `BehindGateway` is not a header                                                    | `TransitProof`                                                             | Its fields are an issuer, an audience, a key set, a pinned algorithm, a required class and a lifetime ceiling. There is no field for the name of a header holding a username, and the subject is derived from the claims of a token whose signature checked out. A test presents a header holding `admin@example.com` and it establishes nobody                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Algorithm pinning, `none` and symmetric refused                                    | `sutura_config::SigningAlgorithm` and `sutura_http::inbound::keys`         | **Unrepresentable rather than checked, in two places**: the enum has no `None` and no `HS*` variant, so a configuration naming either cannot produce a value; and a key set holding an `oct` key is refused at load, because otherwise the library would build an HMAC verifier from a secret the issuer published. Nothing reads the `alg` of the token being validated in order to choose one                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Key rotation with a **rate-limited** refetch, and revocation with an **age bound** | `sutura_http::inbound::keys::KeySetCache`                                  | Two triggers answering two questions. *Added*: a key has been added → refetch on an unknown key id, at most once per `MIN_REFETCH_INTERVAL`, measured from the last *attempt* so a failing source is limited too. *Removed* → re-read once per `MAX_KEY_SET_AGE`, on a timer and on the first request past the horizon. **Review found the second one missing and the reason it could not be the first:** a caller presenting a revoked key presents a `kid` the cache *has*, so a caller-driven refetch never triggers. A candidate that will not parse is logged and **not** adopted, which is the trade `crate::tls` already makes. `key_for` and `poll_once` both take the instant, which is what makes both windows assertable without a sleep. **The bound is per window whatever the concurrency, and a second review pass found that it was not:** the eligibility check sat in `key_for` under a *read* lock and the write lock was taken only to stamp, so two callers observing the same `last_attempt` both read the source - three reads measured where two were required. `KeySetCache::reserve` makes the check and the stamp one lock acquisition, with the source read still outside it, and it is the single gate both triggers and the timer pass through. The wording of this row did not have to change; the code had to catch up to it |
| The token's **class**                                                              | `sutura_config::RequiredTokenType` and `sutura_http::inbound::token`       | RFC 9068's `at+jwt`, default-on in `direct`, checked on `decoded.header` **after** the signature - so it is a rule applied to a document the issuer signed rather than to an unauthenticated header. **Review found this missing and it was the serious one:** without it, any JWT the issuer signed with this audience verifies, an OIDC ID token included wherever the resource identifier is also a client id, which is the ordinary arrangement. `at+jwt`, `AT+JWT` and `application/at+jwt` are one value (RFC 7515 §4.1.9); a token with **no** `typ` is refused, so the check cannot be satisfied by omission; `any` is the written opt-out and the startup log prints it at `WARN`. In `behind-gateway` the class is a **required** key, because a component's `typ` is a fact only the deployment knows                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Protected-resource discovery in `direct` mode                                      | `sutura_http::routes::protected_resource` and `sutura_http::inbound::gate` | One startup value owns the public RFC 9728 route and its document. The document publishes the exact audience as `resource` and the exact configured issuer in `authorization_servers`; the validator reads that same token requirement. A challenge includes the absolute metadata URL only when an origin-form request's raw `Host` and request target reproduce that exact resource, because RFC 9728 section 3.3 makes mismatched metadata unusable. Absolute-form targets are not matched: the HTTP URI parser canonicalises standard schemes, so a match there would compare against a normalised spelling rather than the configured identifier's exact bytes. The route is outside `/v1` and capability authorization, inside the probe limiter, and absent in `behind-gateway` and single-player deployments                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| A ceiling on a gateway assertion's lifetime                                        | `sutura_config::ProofLifetime`                                             | `iat` **required** and `exp - iat` capped at `transit_max_lifetime_seconds`; an `iat` dated forward past the leeway is refused too, or a component could buy a longer window by dating forward. **Review demonstrated the gap:** an assertion with no `iat` and an `exp` ten years out was accepted, twice, on a replay of the identical token - so this record's own word *short-lived* was one the code did not enforce. `iat` is checked by us and not by the library, whose `required_spec_claims` honours only `exp`, `nbf`, `aud`, `iss` and `sub`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| The audience, unconditionally                                                      | `sutura_http::inbound::token`                                              | One value - this deployment's own resource identifier - and `aud` is in `required_spec_claims`, so a token carrying **no** audience is refused rather than passing an audience check that had nothing to compare. `ResourceIdentifier` is stored exactly as written, because a URL parser's normalisation would make us accept a token minted for a different spelling                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| A subject with something behind it                                                 | `sutura_http::principal::of_verified`                                      | `Subject::Verified` has a constructor at last, and `act` becomes an ordered `ActorChain` - RFC 8693 nests backwards in time and the domain's chain runs the other way, so the conversion reverses it. Every audit record for such a call names the person                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| Wired                                                                              | `sutura-serve`                                                             | The key set is read before the listener opens, so an unreadable one is a refusal to start. `sutura_http::router` refuses to assemble when the settings declare an inbound identity and no gate was attached, which is what makes forgetting it a startup failure rather than an open door                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |

Two findings the record did not anticipate, both now refusals:

- **`direct` and `security.access_token` cannot coexist.** RFC 6750 puts an access token in
  `Authorization: Bearer` and an OAuth 2.1 client has no option to put it elsewhere, so a deployment
  that is its own resource server owns that header. `NotFitToServe::DeploymentTokenSharesTheHeader`
  refuses the pair. This record says the two controls both survive and answer different questions;
  they do, in the `behind-gateway` mode, whose proof arrives in a header of the component's own.
  The consequence is that the token requirement in production is satisfied by *either* credential -
  a validated, audience-bound, expiring token per caller is strictly more than one shared secret
  every caller holds - and without that change the two refusals are mutually unsatisfiable.
- **A pinned algorithm list spanning two key families verifies nothing**, because one token is
  verified by one key and the validator refuses a permitted list whose family disagrees with it. A
  mixed list is refused at startup rather than becoming a deployment that starts and authenticates
  nobody.

### Not built, and named rather than left to be discovered

1. **A JWKS endpoint.** Keys are read from a file - `security.inbound.key_set_file`. Everything a URL
   source would need is built and tested behind a one-method port; what is missing is the outbound
   HTTP client, which is a supply-chain change with its own review, and the consequence this record
   already states: the authorization server becomes a hard runtime dependency whose outage must stay
   *distinguishable from a dead data system*. A file is a real shape rather than a placeholder - a
   sidecar that rewrites a mounted key set is how a process with no egress rotates - and its honest
   limit is that a file has no cache header, so a key rotated *without* its id changing is one this
   deployment keeps using.
2. **Client registration and client authentication.** Decision 2's sub-sections 1 and 2 are decisions
   for the authorization server and the client. This deployment is a resource server and validates
   what arrives; nothing here excludes any of the three mechanisms and nothing here implements one.
3. **A ceiling derived from a scope.** Decision 4's claim shape exists - `Scopes`, parsed and bounded,
   on the verified caller - and a **per-caller ceiling** still reads nothing from it: there is no
   budget port in this workspace, and the raw tool's gate is
   [a raw SQL tool](0013-a-raw-sql-tool-off-by-default.md), which is not built either.

   **Scope-filtered advertisement is now built, by `feat/agent-surface-scope`, and it is narrower than
   the phrase suggests.** `sutura_app::Capability` declares this surface's two operations and the scope
   that licenses each; `sutura_app::Permitted` derives what a caller may do from the claim; both
   transports render that one declaration, and the HTTP surface refuses an ungranted operation with
   `403 insufficient_scope` naming the scope. Three limits belong with it:

   - **What it gates is which OPERATIONS a caller may invoke, not which rows an answer contains.**
     Leg 2 does not exist, so a narrowed caller gets the same numbers as anybody else. The word
     *authorization* is correct for the surface and wrong for the data.
   - **Filtering the advertisement is presentation; the control is the refusal at invocation.** A
     caller that names an unadvertised operation is refused whether or not it was ever shown one, and
     the two read the same set so they cannot disagree.
   - **Nothing narrows the agent surface today.** It speaks over standard input and output, where there
     is no header a token could arrive in. The narrowing is a required constructor argument there, so
     the decision the next section names arrives as a composition change rather than as a redesign.
4. **Binding a gateway assertion to a request, and any record of what has been seen.** Added by
   review, and it is the reason Decision 1's wording changed - see the correction below.

### The correction review forced, and it is to this record rather than only to the code

**Decision 1 said `BehindGateway` validates "a short-lived proof that the request transited that
component". The code delivered neither half, and the wording was the defect.**

- *Short-lived* was the component's word, not ours: nothing capped the lifetime, and an assertion with
  no `iat` and an `exp` ten years out was accepted. **Fixed**, by the ceiling in the table above.
- *That the request transited* is a claim a signature cannot support. A signature says the component
  **issued** the token. Nothing binds one to a method, a path or a body, and nothing records which
  assertions have been seen - so within the lifetime window an intercepted assertion replays, which
  review demonstrated by replaying the identical token. **Not fixed, and downgraded rather than left
  standing:** this record, `sutura_config::inbound` and `docs/serving.md` now call it a
  **gateway-issued identity assertion**, and they say that the hop between the component and this
  process is a **trusted transport boundary** - which is what `security.tls_termination` is for.

The stronger claim is still available and is not built. It needs the component to compute a binding
over the request and this deployment to verify it, or a store of seen assertions with the eviction and
the shared-state questions that come with one. Either is a change to what a deployment must run, not a
patch, and neither should be written into this record before it exists. **The rule this applies to
itself is `AGENTS.md`'s: a control described as stronger than it is spends trust a reviewer needed
elsewhere, so an overstated claim is itself the defect.**

And Decision 3 - the exchange chain - is untouched: leg 1 establishes who is asking and performs no
exchange. The verification it is blocked on is still open.

**`feat/credential-port` has since landed, and this record is why one field is missing from it.**
[A credential per leg](0008-a-credential-per-leg-for-the-calling-subject.md)'s port takes the request
context - who is asking - and **not** the caller's own assertion, because Decision 3 above decides
that the exchange differs per mode, needs two exchanges in `direct`, and is blocked on whether a
deployment's identity provider will mint a token of the required type for an audience we do not
control. That question decides the SHAPE of the value a broker would exchange, so the field arrives
with the broker that performs one. What did land from this record's side is the consequence its last
paragraph names: an authorization server is a hard runtime dependency, so its outage is
`503 identity_unavailable` - the same status as a dead data system and a different code, which is the
distinguishability this record asks for, now asserted by a test.

**Corrected: the field is no longer missing, and it arrived the way this paragraph said it would -
with the broker.** `sutura_domain::identity::RequestContext` carries the caller's own assertion
behind a second constructor and an accessor, and the first `CredentialBroker` that exchanges one
landed with it (`sts.rs`, since deleted - `docs/adr/0018`'s eighth amendment), its real outbound
exchange behind a default-off feature so the TLS stack stays a composition root's decision. The
field stayed; what reads it now is the broker that hands the assertion to the driver to federate. **What does not change is
what may be claimed from that.** This record is about leg 1 - establishing who is asking - and
whether a source executed AS the asking subject is answered per venue in
`docs/where-identity-is-proven.md`, which is the only place that may say so, this record included.

### One transport, and the other left honest

`sutura-http` is wired. `sutura-mcp` has its own `principal` module and it still answers
`Subject::TheDeploymentItself`, truthfully: it speaks over standard input and output, where there is
no header for a token to arrive in. Nothing in `sutura_http::inbound` is reachable from it - an
adapter never calls another adapter - so wiring that surface means first deciding how it is reached
at all, and then which crate the validator moves to. **That is an architecture decision, not a
refactor**, and it is the same decision that leaves `serve_stdio` without a binary.

## Amendment, 2026-09-01: `serve_stdio` has a binary, and this section's decision is unchanged

**Status of the amendment: accepted.** The sentence this amendment amends - "the same decision that
leaves `serve_stdio` without a binary" - stopped being true when the single-player binary linked the
agent surface as `sutura mcp <catalog-dir> <data-dir>` (#110). What the sentence was pointing at is
unaffected: the agent surface still answers `Subject::TheDeploymentItself`, nothing in
`sutura_http::inbound` is reachable from it, and wiring a caller identity to it still needs the two
decisions this section names. Only the "without a binary" half is spent, so the sentence is amended
rather than the section rewritten.

## Second amendment, 2026-09-12: the age bound excludes a failing refresh, and where the read runs

**Status of the amendment: accepted.** The *What is built* row above reads *"**Removed** → re-read
once per `MAX_KEY_SET_AGE`"* and states the rate limit is measured from the last attempt "so a
failing source is limited too". Both halves are true and together they read as a revocation bound
that holds unconditionally. It does not, and the row is amended rather than the section rewritten:

- **The bound covers a refresh that WORKS.** A read that fails and a document the cache refuses both
  keep the previous keys verifying, and the reservation stamps the *attempt* - which is exactly what
  the rate limit needs, and is not a record that anything confirmed the keys. So while refresh is
  unavailable, `MAX_KEY_SET_AGE` bounds nothing and the cached signing keys are retained for as long
  as it stays that way. **What that permits is continued trust in signing keys an earlier refresh
  established. It bypasses neither the signature check nor the token's own expiry.**
- **The measurement now exists and there is no ceiling on it, and no record owns that decision.**
  `KeySetCache::stale_for` is how long since a look last came back with a document this deployment
  could use - the last **success**, which `last_attempt` could never be. Nothing refuses on it:
  refusing is an availability-breaking policy, and a sidecar part-way through rewriting a mounted key
  set would take a deployment's whole authentication down with it. Which way that default points
  was to be decided with degradation per dependency under
  [#141](https://github.com/telekom/sutura/issues/141); that issue was closed by
  [#637](https://github.com/telekom/sutura/pull/637) without taking it, and as of this amendment no
  issue or record does. So the bound and its limit, stated together: **a removed key stops verifying
  within `MAX_KEY_SET_AGE` plus one read while refresh works, and after no bounded time while it does
  not.** The staleness is on a `WARN` for every look that could not confirm the keys, and refused on
  by nothing.
- **Where the read runs was also not what this record implied.** *"One small read per minute"* ran
  inline on the async worker thread that was serving requests, from the timer as much as from a
  caller, over a document read with no size bound at all. The read and the parse now go to the
  blocking pool through `sutura_runtime::spawn_carrying_span`, the file source refuses a document
  over `MAX_KEY_SET_BYTES`, and a look already in flight loses the reservation - which is what keeps
  a source slower than its own window from accumulating detached reads, and what makes two of them
  completing out of order unreachable rather than merely unlikely. The reservation is a value with
  a `Drop` (`InFlight`) and not a flag, because the look is awaited on the request task and a
  request that timed out or disconnected mid-look would otherwise have held the reservation for the
  life of the process. **A blocking task still cannot be aborted**, so a read whose awaiter left runs
  to its end on the pool and nothing installs its result; a look that never returns under an awaiter
  that stays - the timer's - holds refresh for as long as it hangs, visible as a staleness that only
  grows.

## Third amendment, 2026-09-16: `sutura-serve` is `sutura-cli`'s `serve` module now

**Status of the amendment: accepted.** The *What is built* table's `Wired` row names `sutura-serve`
as where the key set is read before the listener opens. `sutura-serve` folded into `sutura-cli`'s
`serve` module (`github.com/telekom/sutura#685` step 2); the mechanism the row describes is unmoved,
and the crate it runs in is `sutura-cli`.

## Fourth amendment, 2026-10-01: which document each inbound mode retains

**Status of the amendment: accepted.** This amendment settles the question Decision 3 left open:
which document each inbound mode retains to fill the leg's credential.

| Mode             | Leg 1 reads                                                    | What the source's STS exchange receives                                                                                    |
| ---------------- | -------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| `direct`         | the inbound token, aud = this deployment's resource identifier | the token the delegation exchange returns, aud = the pool provider's client ID; the inbound token never reaches the source |
| `behind_gateway` | the gateway-issued assertion                                   | that same assertion - no delegation exchange                                                                               |

**Where the port sits, and why "beside `StsExchange`" no longer applies.** `StsExchange` was deleted
by `docs/adr/0018`'s eighth amendment and the STS hop now runs inside the ADBC driver, from the
credential document. So `sutura_domain::identity::DelegationExchange` is called by
`DeclaredPrincipalBroker` for a source declared through `impersonating_delegated`, and what that
source presents - and the document serves - is the exchanged token. It also retires
`docs/adr/0023`'s *nothing in this tree exchanges a token at all now* for the tree; it stays true of
every served build, below.

**No cache, and the refusal-before-exchange order.** Nothing caches an exchanged token - one exchange
per source per request - and every refusal is decided before any exchange runs, so a plan refused at any source sends nothing to
the IdP. The presented lifetime is the earlier of the inbound and the exchanged token's.

**The client credential is the most sensitive value.** It is a `Secret`; only `client_secret_post` is
built, and the client-assertion form Decision 2 prefers is not. It never reaches a log, an error
or a `Debug`. What holding it buys is the identity provider's to decide, not sutura's: with only
standard token exchange granted, the secret plus a subject's inbound token yields that subject's
pool-audience token; a client also granted impersonation, a `requested_subject` exchange or a
service account carrying the pool audience makes the secret alone enough - Decision 3's *any
subject this deployment can impersonate*. sutura configures none of those and cannot see them.

**Rotation, Decision 3's named story, is not built.** `ExchangeClient` is fixed for the life of
the `OverHttp` that holds it: the TLS agent rotates and nothing reloads the secret, so rotating it
means restarting whatever composed the exchange - and today nothing does.

**The IdP is a hard runtime dependency.** An exchange failure is `DeclaredPrincipalsUnusable::
Delegation` -> `503 identity_unavailable`, distinguishable from a dead data system by its code while
sharing its status.

**Keycloak measurement.** On the nix Keycloak tier (Keycloak 26.7.4, standard token exchange) the
requester client must sit in the subject token's `aud` and the pool's client must be exposed by an
audience mapper, else `invalid_request: Requested audience not available`. The tier provisions both,
and `a_real_idp_exchanges_each_subjects_own_token_for_the_pool_audience` runs the real exchange under
`just keycloak-served-test` - each subject's token comes back with the pool audience and its own
`sub`. No hosted run of it is observed yet; `docs/where-identity-is-proven.md` records it `wired`.

**Not built, stated beside the claim.** `sutura serve` declares no settings for the IdP token endpoint
or client credential, so no served deployment reaches the port; no check that `direct` mode attaches a
delegation; the real HTTP implementation is behind the default-off `wire` feature using
`client_secret_post` only; no rotation of the client secret; the returned JWT is decoded, not
signature-verified; Entra is unmeasured;
and no pool has been shown accepting an exchanged token.

## Fifth amendment, 2026-10-03: `sutura serve` composes the delegation exchange

**Status of the amendment: accepted.** `sutura serve` now composes the delegation exchange for a
bigquery source declaring `sources.<alias>.workload_identity.delegation` (keys `token_endpoint`,
`client_id`, `client_secret_file`, `audience`), in `crates/sutura-cli/src/serve/broker.rs`, and
refuses it at startup unless `security.inbound.mode` is `direct`; an impersonating source is not
required to declare a delegation, and one without it presents the inbound token itself. No served
binary cell reaches the exchange - a bigquery deployment needs the ADBC driver to boot, which the
default test venue lacks - so it is held in-process by `build_broker`'s cells in
`crates/sutura-cli/src/serve/tests/bigquery.rs`. This supersedes the fourth amendment's
"`sutura serve` declares no settings for the IdP token endpoint or client credential, so no served
deployment reaches the port". The fourth amendment's other limits stand: `client_secret_post` only,
any failure is `503 identity_unavailable`, the exchanged `sub` is not compared with the inbound one,
the JWT is decoded not verified, no secret rotation, and no pool has been shown accepting an
exchanged token.

It also supersedes the fourth amendment's "it stays true of every served build, below": a served
build that declares a delegation on a `direct` deployment exchanges a token (`docs/adr/0023`'s
fifth amendment). And it supersedes "rotating it means restarting whatever composed the exchange -
and today nothing does": `sutura serve` composes it and reads the secret once at boot, so rotating
the client secret means restarting `sutura serve`.

## Sixth amendment, 2026-10-13: a gateway assertion may arrive in `Authorization: Bearer`

**Status of the amendment: accepted.** Some components replace the caller's token with their own
assertion in `Authorization: Bearer`. `security.inbound.transit_header` now accepts
`authorization`: `ProofHeader::parse` no longer refuses it, and the requirement's location is then
`TokenLocation::GatewayBearer`. The value is read after the `Bearer` scheme, as in `direct`, and
verified by the same validator - signature, `iss`, a required `aud`, `typ`, the lifetime ceiling and
`iat`. That location sends no `Bearer` challenge and publishes no RFC 9728 document, because the
component's issuer is not an authorization server a client can use.

This amends the first of the two findings the record did not anticipate ("they do, in the
`behind-gateway` mode, whose proof arrives in a header of the component's own"): the deployment
token and leg 1 both survive only with a `transit_header` of the component's own. With `authorization`,
`NotFitToServe::DeploymentTokenSharesTheHeader` refuses `security.access_token` beside it, for the
reason it refuses `direct`: one header, two credentials. The refusal is asked of the requirement's
location, not of the mode.

What leg 1 identifies there is unchanged: the subject is the assertion's `sub`. Behind a component
that authenticates the calling application - with its OAuth 2.0 client credentials, for example -
that subject is the application, and the audit record names it rather than a person.

## Seventh amendment, 2026-10-13: an audience other than the resource identifier, and a grant behind a gateway

**Status of the amendment: accepted.** Decision 2.3 said that `aud` must equal the resource
identifier. Some issuers mint for another value: Entra puts the API's application ID in `aud`, and a
gateway that routes by path mints its assertion for the route. The value `aud` must equal is now
`security.inbound.audience` in `direct` - an `https` URI or a client ID - and by default it is
still `resource`. `security.inbound.transit_audience` also accepts an absolute path. It is still
our own value, one value, compared byte for byte without condition. A value with a scheme other
than `https` is still refused, so are `http://` and `api://`. The RFC 9728 document, the challenge's
realm and the allowed host still read `resource`, so the published identifier stays `https`.

Decision 4 and "Where scopes are authored" said that a caller's scopes come from the token's
`scope` claim. Two more sources are now possible, and both are configuration. In `direct`,
`security.inbound.extra_scope_claims` also reads `scp` and `roles`, into one bounded set with
`scope`; with it set, a token must name its client in `azp`, and the client must differ from the
API's `audience`. Behind a gateway, `security.inbound.granted_scopes` is what an assertion with no `scope`
claim is granted. It is never added to a `scope` that an assertion states, an empty one included,
it cannot name `sutura:sql.run`, and start-up prints it at `WARN`. Neither source comes from the
question, so Decision 4's argument holds. The subject and the audit record still come from `sub`.

## Eighth amendment, 2026-10-15: behind a gateway, a rotated-out key verifies for a bounded grace

**Status of the amendment: accepted.** The *What is built* row on key rotation, and the second
amendment, say a removed key stops verifying within `MAX_KEY_SET_AGE` plus one read while refresh
works. That still holds in `direct`. In `behind-gateway` the key set a rotation replaced keeps
verifying for `transit_max_lifetime_seconds` plus the 30 s clock-skew leeway, so a key set file that
holds only the current key can rotate without refusing the assertions the old key signed. The bound
there is now 60 s plus one read plus that grace. `docs/adr/20261015095237` decides it and states
what it does not cover.

## Ninth amendment, 2026-10-17: the key set may be read from an `https` URL

**Status of the amendment: accepted.** *Not built* item 1 is built: `security.inbound.key_set_url`
names an issuer's `jwks_uri`, exactly one of it and `key_set_file` is accepted, and the fetcher is in
every build and reads nothing until the setting is written. It uses the shared outbound client, so
it follows no redirect, and it trusts `security.outbound.transport_anchors` or the built-in web
roots. The cache, both re-read triggers and the revocation bound are the file source's. The record's
condition that an authorization server outage stay distinguishable from a dead data system is met
this way: an unknown key id while the last look at the source failed is
`503 identity_unavailable`, never `503 unavailable` and never `401`, and the keys already held keep
verifying. That holds for the file source too, which is a breaking change: an unreadable file and an
unknown key id were `401 invalid_token` with a challenge. The `503` holds only while the last look at
the source failed to read it: a document it reads and refuses is `401`, and the previous keys stay;
an unknown key id inside the refetch window after a look that read the source is `401` too, even if
the source has gone down since, because no look runs. A cache header is not read, so the issuer can neither lengthen nor shorten
`MAX_KEY_SET_AGE`.

## Tenth amendment, 2026-10-17: a gateway assertion may be declared single use

**Status of the amendment: accepted.** "The correction review forced" leaves a replay inside the
lifetime window open. `docs/adr/20261015094920-single-use-gateway-assertion.md` decides the store
of seen assertions that section names: `security.inbound.transit_single_use: true` refuses a second
presentation of one assertion by its `jti`, in a bounded store per process. The key is off by
default, so the replay window and the trusted transport boundary stand as written until a
deployment declares it. A binding to the request is still not built.

## Eleventh amendment, 2026-10-18: what a key-set look logs

**Status of the amendment: accepted.** The second amendment says "The staleness is on a `WARN` for
every look that could not confirm the keys". The code logs it in two cases, and only those. A look
whose read fails and returns to its caller logs a `WARN` with `stale_for_ms`. A look that reads a
refused document differing from the last one read logs an `ERROR` with `stale_for_ms`; a later look
that reads the same bytes is `Unchanged` and logs nothing. A look whose caller left, or whose read
has not returned, logs nothing. Nothing refuses on `stale_for_ms`, as the second amendment says.

## Twelfth amendment, 2026-10-19: a failing key set source keeps verifying up to a declared ceiling

**Status of the amendment: accepted.** It supersedes the second amendment's *"the cached signing
keys are retained for as long as it stays that way"*, *"there is no ceiling on it, and no record owns that decision"*, *"Nothing
refuses on it"*, *"after no bounded time while it does not"* and *"refused on by nothing"*, and the
eleventh amendment's *"a later look that reads the same bytes is `Unchanged` and logs nothing"* and
*"Nothing refuses on `stale_for_ms`"*. `security.inbound.key_set_max_stale_seconds`, in both modes
and for both sources, is how long the held keys verify after a look last came back with a usable
document. It defaults to 3600 s, and a value outside 300 to 86400 s does not start. There is no off
switch. Past it, no held key verifies until a look succeeds, for a known or an unknown key id and
for a source that cannot be read or holds a document the cache refuses. The caller gets
`503 identity_unavailable` with no challenge, because a new token cannot help. A look that returns
to its caller without confirming the keys logs `stale_for_ms` beside `max_stale_ms`: a `WARN` when
its read fails, an `ERROR` when it reads a refused document, the same refused bytes read again
included. A look whose caller left, or whose read has not returned, still logs nothing. The bound is
now: a removed key stops verifying within `MAX_KEY_SET_AGE` plus one read while refresh works, and
within the declared ceiling while it does not. This is a breaking change: a deployment whose source
fails for an hour answered every caller before and answers none now. The limits: the ceiling
measures the last usable read, not whether the source is current, so a file that stops being updated
but stays readable never trips it. It is per process, and on the monotonic clock, which a suspended
host does not advance. A restart with a dead source still does not start.

## Thirteenth amendment, 2026-10-15: `direct` requires a delegation hop by default

**Status of the amendment: accepted.** The fifth amendment said that "an impersonating source is not
required to declare a delegation, and one without it presents the inbound token itself". That shape
needs a pool provider that accepts this deployment's own audience, which is what Decision 3 and the
fourth amendment's table rule out. It now does not boot by default: in `direct`, a
`workload_identity` source with no `workload_identity.delegation` hop is refused at startup with
`NotFitToServe::InboundTokenAtPoolUnacknowledged`, and the refusal lists each fix.

1. Declare the hop, so the pool receives a token for its own audience. This is the recommended fix.
2. Write `sources.<alias>.inbound_token_at_pool: accepted` on that source. That accepts a pool
   provider that accepts this deployment's audience. `accepted` is the only value; any other value
   is refused at parse. Each startup that serves it logs one `WARN` line that names the source.

The acknowledgement is refused where it acknowledges nothing (`InboundTokenAtPoolWithoutEffect`):
on a source that declares a hop, on a source without `workload_identity`, and on a deployment that
is not `direct`. `behind-gateway` is unchanged: the pool receives the gateway's assertion, as the
fourth amendment's table says. The check reads the configuration only. Which audiences a pool
provider accepts is that provider's configuration, and sutura does not read it.

## Fourteenth amendment, 2026-11-12: named verifier and source admission

A deployment may accept a named list of complete verifiers. Each MCP path admits only its declared
verifiers and advertises its sole direct authorization server. Duplicate ids, issuers and audiences,
ambiguous direct discovery and overlapping or reserved mounts refuse startup. The single-object
form retains its existing discovery contract.

Internal caller identity is `(configured verifier id, exact signed sub)`. Source principal and
address spelling remain protocol values. Each source explicitly admits its verifier ids when more
than one is configured; the shipped brokers check the entire requested source set before minting.
Caller-run sources admit direct verifiers only, and delegation selects exactly one. Reading grants
authenticate provenance for the worker's source check and caller digest for kept-task isolation.
The worker trusts the granting node's assertion of verifier provenance, rather than independently
verifying a human token. Custom brokers remain an in-process trust boundary.

The authenticated caller quota is shared across API, MCP and Flight after token verification.
The existing outer network quota remains, including its shared-address coupling. Neither these
controls nor the audit verifier fields establish source impersonation beyond a recorded venue.

## Fifteenth amendment, 2026-11-26: `direct` paired with a named `behind-gateway` entry

**Status of the amendment: accepted.** `github.com/telekom/sutura#2089`. A front end that forwards
the caller's own token sits in front of some deployments, adding its own assertion rather than
replacing the caller's token (the sixth amendment's shape, `Authorization: Bearer <gateway token>`,
is the other one: there the caller's own token never reaches this deployment at all). Until now
there was no declaration for *both*: the caller's own token and a gateway's assertion arriving on
the same request, and `github.com/telekom/sutura#1884` refuses two configured credential locations
on one request as ambiguous.

A `direct` verifier may now set `token_header` to a header name other than `Authorization` and
`requires_gateway` to another declared verifier's id. The caller's token moves to `token_header`,
freeing `Authorization` for that named verifier's gateway assertion, which must be a
`behind-gateway` entry reading `Authorization` itself. Internal caller identity, scopes and any
delegation hop are unchanged from plain `direct`: all three come from the user token, never from
the gateway assertion. Config refuses `requires_gateway` naming no declared verifier, naming a
verifier that is not `behind-gateway`, naming one that does not read `Authorization`, or a
`token_header` of `authorization` on the same entry - and refuses `token_header` or
`requires_gateway` declared without the other. The gateway assertion is checked in full (issuer,
JWKS, `typ`, lifetime) and its absence or failure refuses the whole request; a user token placed
in `Authorization` does not satisfy that check, since it is checked against the gateway sub-gate's
own issuer and key set, not the caller's. Nothing here cryptographically ties the two tokens
together beyond both arriving on the same HTTP request at the same instant - there is no shared
nonce or hash, and no claim that one names the other's subject. This is the one explicit exception
the `#1884` rule carves out, not a general loosening of it.
