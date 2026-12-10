//! The real [`crate::AspectReader`]: three paged reads over `DataHub`'s versioned `OpenAPI` v3
//! entity surface, assembled into one [`Snapshot`].
//!
//! Behind the crate's default-off `http` feature - see `Cargo.toml`'s own comment on why - so a
//! build that does not ask for this reader links no outbound TLS stack.
//!
//! # What is measured, and what is not - stated here because it decides how this module is written
//!
//! **The `metric` entity's wire shape is confirmed against a live instance.**
//! `tests/provisioned.rs`'s *Revision, 2026-09-04* round-tripped the recorded fixture's own document
//! through a real `DataHub` 1.7.0 (not re-measured against the later 1.9.1 pin) and compared what
//! came back against the fixture byte-for-byte, so
//! [`harvest_metric`] maps exactly the envelope that suite measured: `entities[]`, each carrying
//! `metricInfo.value` and `structuredProperties.value.properties[]`.
//!
//! **The `semanticModel` entity's relationship shape IS measured against a live instance, the
//! `dataset` entity's is NOT.** Real `DataHub` 1.7.0 carries a joined relationship NOT as a
//! top-level `semanticModelRelationship` aspect (which GMS drops on write) but nested inside the
//! `semanticModel` entity's own `semanticModelInfo.value.relationships[]` array - measured on this
//! repository's docker tier (2026-09-16, pinned 1.7.0; not re-measured against the later 1.9.1
//! pin) by upserting the recorded corpus's `orders_to_customer`
//! relationship under `semanticModelInfo` and reading it back. So
//! [`HttpAspectReader::read_relationships`] maps the aspect it fetches to the array
//! [`harvest_relationship`] walks, and the fake `happy_path_answers` page serves the same nested
//! shape - one content over two transports. The `dataset` entity's field
//! list is still from `docs/adr/0016`'s "Field by field" table, read from the platform's own `.pdl`
//! schema rather than from a served response. The two facts have different consequences: a wrong
//! guess about `metric`'s envelope would be a regression against a proven round trip, and a wrong
//! guess about `dataset` would be a FIRST claim this crate has made about it. Both mapping functions
//! refuse an unexpected shape as a typed [`HttpReaderError::UnexpectedShape`] naming the entity and
//! the field, rather than reading past a missing or mistyped key with a default - a guess that
//! happened to be wrong would otherwise certify a bundle silently missing a model or a relationship.
//! The `dataset` half is read live through this reader only by `tests/provisioned/golden.rs`
//! (evidence only of a run of it, over the golden catalog's models, with the table their urn names and
//! no nullability); `tests/provisioned/wire_pages.rs`'s dataset-page cell asserts what the platform
//! serves through the test's own copy of this mapping, not through this reader, and it is evidence
//! only of a run of it.
//!
//! # What every read is bounded by
//!
//! [`ReadBounds`] carries a request timeout and a response-size cap, both **settings with defaults,
//! not constants** - [`DEFAULT_TIMEOUT_SECONDS`] and [`DEFAULT_MAX_RESPONSE_BYTES`] are the values a
//! composition root's settings default to, following `sutura-config`'s own convention of a default
//! function per optional key, not a value baked into this type. [`read`](AspectReader::read) follows
//! each entity type's pages (datasets, relationships, then metrics) and shares ONE deadline across
//! every request - opened once, and what is left after one request is what the next gets - the same
//! shape `sutura_domain::warehouse::deadline::Deadline` holds for a job's execution, and for the
//! same reason: a budget opened per request lets independent timeouts sum to several times what a
//! deployment declared. **The response-size cap is per page**, and one page is read at a time. A
//! page over the cap is not an immediate refusal: the requested count is halved and the SAME page
//! retried, repeating down to a floor of one entity, before a [`HttpReaderError::TooLarge`]
//! refusal names that floor's page size, the cap and the deadline -
//! `github.com/telekom/sutura#2143`. The halved size STICKS for the rest of that entity type's
//! scroll - every later page starts at it too, rather than re-paying the oversized request on
//! every page - which trades one smaller page size for a read that would otherwise re-transfer an
//! oversized page repeatedly and fail the shared deadline outright on a deployment whose typical
//! entity is large but whose single largest is still under the cap.
//! **Stated limit: nothing bounds the bytes across pages.** What a read keeps is bounded by
//! [`PageLimits`]' entity bound, and the bytes it transfers by the deadline.
//!
//! # Auth
//!
//! A personal access token as a [`Secret`], sent as `Authorization: Bearer <token>` on every
//! request. The token is a constructor argument here; a composition root reads it from a settings-
//! declared file at boot (`token_file`, the naming convention `password_file` already holds),
//! never inline in a settings document.
//!
//! # Paging
//!
//! Each entity type is read page by page at [`PageLimits`]' page size (`count`, 1000 by default),
//! following `scrollId` until a page carries none. The list is whole or the read is refused
//! ([`HttpReaderError::Paging`]): a scroll id the service repeats, more than
//! [`PageLimits::max_consecutive_empty`] consecutive pages with no entity that still report more,
//! more than the entity bound (`PageLimits::DEFAULT`'s 100,000) for one entity type, and a last page
//! that leaves the list short of a reported `total` are each refused, never read as complete. Empty
//! intermediate pages are allowed up to [`MAX_CONSECUTIVE_EMPTY`] in a row - the allowance this
//! reader's own [`PageLimits`] raises to, unlike `sutura-catalog-openmetadata`'s reader which keeps
//! the zero default: `DataHub`'s aspect-filtered scroll (`aspects=schemaMetadata`) returns empty
//! pages for entities that lack the requested aspect and still advances the cursor over them
//! (unmeasured: the scan order), so the first pages of a dataset scroll often carry no entities even
//! when the catalog holds thousands. The scroll id is the service's own text, so it is
//! percent-encoded into the query.
//! **Stated limits: the allowance is a constant that [`HttpAspectReader::with_page_limits`] changes
//! in code and no settings key does, and a list that ends early on a service that reports no
//! `total` is not caught. Because the allowance counts only a *consecutive* run of empty pages, it
//! does not bound how many pages a read may take in total - that is bounded only by the shared
//! read deadline. Unmeasured: whether a real v3 last page carries a `scrollId` of its own** - the
//! provisioned tier measured a corpus below `count` and found none. A last page that does is followed
//! by one more request, and the read completes only if that answers an empty page with none.
//!
//! # TLS and the endpoint
//!
//! [`Endpoint`] and its [`Endpoint::parse`] now live in `sutura-http-client`, shared with
//! `sutura-catalog-openmetadata`'s identical reader since issue #970's review found the two
//! byte-for-byte the same (`cargo xtask check-jscpd`). [`HttpAspectReader::new`] takes one rather
//! than a `String` - a caller cannot dial an endpoint this module has not validated. What
//! [`Endpoint::parse`] accepts, exactly:
//! `scheme://host[:port]`, scheme `http` or `https` (case-folded), on a `ureq::http::Uri` (`ureq`'s own re-export of the `http` crate's
//! parser, the SAME type `ureq` itself parses a request URL into before dialling), an OPTIONAL nonzero valid `:port`, an
//! OPTIONAL trailing `/`, and NOTHING else: a path, query or fragment is [`InvalidEndpoint::PathBeyondRoot`] (fragment
//! checked on the RAW text, because `http::Uri` silently discards a `#`), a bad port is [`InvalidEndpoint::NotAnHttpUrl`],
//! and a `user[:pass]@` prefix is [`InvalidEndpoint::CredentialsInUrl`]. `https://` is accepted for any host; `http://` only
//! for an IP loopback LITERAL - [`sutura_domain::source::host_is_loopback`], the ONE predicate
//! `sutura_config::sources::transport` also calls for Postgres's `transport_mode: plaintext` (issue 124's fail-closed rule,
//! `github.com/telekom/sutura#653`): a hostname is not an address, so `localhost` does not count either, and only something
//! that parses as `IpAddr` and answers `is_loopback()` does - the same function both crates call, so a divergence between
//! them is a compile error, not a review's job to notice.
//!
//! **This section has been wrong twice, and both corrections are worth keeping visible rather than
//! silently fixed - the second because the first one's OWN reasoning had a gap in it.**
//!
//! The first draft removed `https_only(true)` (`BigQuery`'s own pin) entirely, arguing from this
//! record's own measurement tier reaching its `DataHub` over loopback plaintext "by construction" -
//! true, but an argument for LOOPBACK plaintext, not for plaintext to any host a deployment might
//! type. With no parse at all, a bearer was dialled in clear text to
//! `http://datahub.example.internal` exactly as readily as to `http://127.0.0.1`, refused only by a
//! connection timeout. The first fix was [`Endpoint`], parsed by splitting the string by hand.
//!
//! **The hand-split parse was itself the second gap, and a second review measured it.** For
//! `http://[::1]:1@localhost:<port>`, the hand-rolled host extraction took the text before the
//! LAST `:` in the authority - `::1` for the bracketed case - so the endpoint parsed as loopback
//! while the REAL host, `localhost` (everything after the userinfo's `@`), is exactly the name
//! [`Endpoint::parse`] is supposed to refuse in plaintext. A reader built from that string dialled
//! `localhost` with the bearer prepared. Parsing with `ureq::http::Uri` - the SAME parser `ureq` itself uses -
//! closes this the way it should have been closed the first time: `Authority::host` already
//! resolves past userinfo correctly, and `Endpoint::parse` additionally refuses any `user[:pass]@`
//! prefix outright rather than trusting that resolution to stay correct.
//!
//! `ureq`'s compiled-in default root set (for an `https://` endpoint), `max_redirects(0)` and the
//! environment's proxy for `https://` to a remote host only ([`sutura_http_client::agent`]) are the
//! other pins; a deployment MAY replace the
//! compiled-in roots with its own CA via `security.outbound.transport_anchors` (`#125`), folded in
//! `sutura_http_client::tls` - anchors only, no client identity.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use sutura_domain::catalog::{StructuredPropertyPolicy, ViewFacetPolicy};
use sutura_domain::identity::Secret;
pub use sutura_http_client::{
    Budget, DEFAULT_MAX_ENTITIES, DEFAULT_MAX_RESPONSE_BYTES, DEFAULT_PAGE_SIZE, DEFAULT_TIMEOUT_SECONDS, Endpoint,
    EndpointMessage, InvalidEndpoint, InvalidPageLimits, InvalidReadBounds, MAX_CONSECUTIVE_EMPTY, OutboundAgent, PageLimits,
    PageReport, Pager, PagingRefusal, ReadBounds,
};

use crate::document::{DatasetAspect, MetricAspect, RelationshipAspect, Snapshot};
use crate::{AspectReader, DataHubError, ElementPath, Platform, RawUrn, Skip, SkipReason, SkippedSnapshot};

/// Why one of the three entity reads did not produce the aspects it names.
///
/// Reaches [`crate::DataHubCatalog`] boxed inside [`DataHubError::Read`] - the port's own coarse
/// variant - so this stays inspectable by a caller that knows to downcast, the `ErasedCause` shape
/// `.agents/skills/sutura/secure-by-design/SKILL.md` argues for at a boundary.
#[derive(Debug, thiserror::Error)]
pub enum HttpReaderError {
    /// The shared budget was gone before this entity's page could be requested.
    #[error("this read's {budget_seconds}-second budget was spent before the {entity} page could be requested")]
    DeadlineSpent { entity: &'static str, budget_seconds: u64 },
    /// The entity's page was not reached.
    #[error("the {entity} page was not reached")]
    Unreachable {
        entity: &'static str,
        #[source]
        cause: Box<ureq::Error>,
    },
    /// The entity's page was reached and its answer could not be read.
    #[error("the {entity} page's answer could not be read")]
    Unreadable {
        entity: &'static str,
        #[source]
        cause: Box<ureq::Error>,
    },
    /// `DataHub` refused the request. `Display` renders the status and never `detail`, because a
    /// cause-chain walk that flattens every link with `Display` must not carry endpoint-owned text.
    #[error("DataHub refused the {entity} page with {status}")]
    Refused {
        entity: &'static str,
        status: u16,
        detail: EndpointMessage,
    },
    /// The page was larger than the cap this reader will read, even after halving the requested
    /// page size down to one entity - there is no smaller request left to retry with.
    #[error(
        "the {entity} page was larger than the {max_response_bytes}-byte max_response_bytes cap \
         this reader will read, even at a page size of {page_size}, within the shared \
         {deadline_seconds}-second deadline_seconds"
    )]
    TooLarge {
        entity: &'static str,
        max_response_bytes: u64,
        page_size: usize,
        deadline_seconds: u64,
    },
    /// The page was not a JSON document.
    #[error("the {entity} page was not a JSON document")]
    NotADocument {
        entity: &'static str,
        #[source]
        cause: serde_json::Error,
    },
    /// One entity's aspect did not carry a field this reader expects, or carried it in a shape it
    /// does not recognise.
    ///
    /// **Refused rather than guessed** - see the module header on which of the three entity shapes
    /// this applies to. `field` is a dotted path (`"schemaMetadata.value.fields[].fieldPath"`) so a
    /// refusal names exactly where the document stopped matching this reader's expectation.
    /// `urn` and `platform` name the entity that owns the refused field - `None` when the defect is
    /// at the page level (no single record to blame yet) or when the very field that would have
    /// carried the entity's own urn is what is missing, never a sentinel string a caller could
    /// mistake for a real urn. `endpoint` is set only for a `semanticModel` relationship's `from`/
    /// `to`/column refusal, and names the RELATED dataset urn the broken field was about - distinct
    /// from `urn`, the semanticModel's own, so a message never reads as if a dataset's urn were the
    /// semanticModel's.
    #[error(
        "the {entity} entity's {field} was not present, or not the shape this reader expects (urn {}, platform {}{})",
        urn.as_ref().map_or("<missing urn>", RawUrn::as_str),
        platform.as_ref().map_or("<unknown>", Platform::as_str),
        endpoint.as_ref().map_or_else(String::new, |urn| format!(", endpoint dataset {urn}"))
    )]
    UnexpectedShape {
        entity: &'static str,
        field: &'static str,
        urn: Option<RawUrn>,
        platform: Option<Platform>,
        endpoint: Option<RawUrn>,
    },
    /// A relationship endpoint names a dataset urn this read did not return, so it joins no model:
    /// an endpoint resolves only through the exact urn its model was read from.
    #[error("the relationship's {field} names dataset {urn}, which this read did not return")]
    EndpointNotADatasetRead { field: &'static str, urn: String },
    /// The page's own field mapped into this crate's canonical aspect shape and that decode failed -
    /// a defect in this reader's mapping rather than in the page, since every field reaching
    /// `serde_json::from_value` here was already read out of the page by name above.
    #[error("the {entity} entity mapped to a document this crate's own shape refused")]
    NotTheCanonicalShape {
        entity: &'static str,
        #[source]
        cause: serde_json::Error,
    },
    /// The pages could not be followed to a whole list: a cursor repeated, a page made no progress,
    /// the entity bound was passed, or the list ended short of its reported total.
    #[error("the {entity} pages were refused")]
    Paging {
        entity: &'static str,
        #[source]
        cause: PagingRefusal,
    },
    #[error("DataHub returned an invalid search response")]
    SearchResponse,
    #[error("DataHub search cannot map the {facet} facet to a configured index field")]
    UnsupportedSearchFacet { facet: &'static str },
}

/// A `DataHub` GMS, reached over HTTP.
///
/// Not generic over its credential the way `sutura-exec-bigquery`'s transport is: there is exactly
/// one credential shape here, a personal access token, so a type parameter would buy nothing a
/// second constructor would not.
#[derive(Debug, Clone)]
pub struct HttpAspectReader {
    /// Validated by [`Endpoint::parse`] - `https://` to any host, `http://` only to an IP loopback
    /// literal. No trailing slash.
    endpoint: Endpoint,
    /// The qualified name of the structured property THIS DEPLOYMENT registered for the certified
    /// metric document - `docs/adr/0016` decision 7's *not ours to say*, so there is no default.
    property: String,
    data_contract_property: Option<sutura_domain::catalog::StructuredPropertyName>,
    token: Secret,
    bounds: ReadBounds,
    limits: PageLimits,
    agent: sutura_tls::Rotating<ureq::Agent>,
    /// `github.com/telekom/sutura#2144`. A server-side Lucene `query=` value narrowing the
    /// `dataset` entity list only - built by [`build_dataset_query`] from the declared
    /// platforms/environments/domains/tags. `None` (the default) fetches every dataset, same as
    /// before this field existed. Never applied to the `semanticModel`/`metric` reads, which are
    /// unrelated entity types.
    dataset_query: Option<String>,
    /// Client-side URN scope applied to dataset entities before aspect validation. These are not
    /// pushed into Lucene because its prefix semantics were not verified.
    dataset_filters: crate::scope::ScopeFilters,
    dataset_platform_scope: DatasetPlatformScope,
    owner_policy: (bool, bool),
    facets: facets::Switches,
    links: lineage::LinkPolicy,
    structured_properties: Option<StructuredPropertyPolicy>,
    view_facet_policy: ViewFacetPolicy,
}

pub(crate) mod search;

impl HttpAspectReader {
    /// Fetches display names for a bounded set of owner URNs. Missing profiles keep the URN label.
    pub(crate) fn read_owner_profiles(
        &self,
        budget: Budget,
        urns: &[String],
        aspect: OwnerProfileAspect,
    ) -> Result<OwnerProfileNames, HttpReaderError> {
        owner_profiles::read(self, budget, urns, aspect)
    }

    pub(crate) fn read_glossary_term_names(&self, budget: Budget, urns: &[String]) -> Result<OwnerProfileNames, HttpReaderError> {
        owner_profiles::read(self, budget, urns, OwnerProfileAspect::GlossaryTerm)
    }

    /// Opens a reader. `endpoint` (only [`Endpoint::parse`]), `property`, `token` (read from a
    /// settings-declared file at boot) and `bounds` (only [`ReadBounds::parse`]) are all checked first.
    ///
    /// **`anchors` is `security.outbound.transport_anchors` (`#125`), resolved once at boot**: `None`
    /// leaves `ureq`'s compiled-in `RootCerts::WebPki` (every deployment before `security.outbound`),
    /// `Some` replaces it with `RootCerts::Specific` from exactly the declared certificates - never a
    /// union of the two (see `sutura_http_client::tls`). This constructor never presents a client
    /// identity - [`Self::rotating_agent`] is the one that does, over the same declaration
    /// (`security.outbound.client_certificate`/`client_key`, `github.com/telekom/sutura#911`).
    #[must_use]
    pub fn new(
        endpoint: Endpoint,
        property: String,
        token: Secret,
        bounds: ReadBounds,
        anchors: Option<sutura_tls::LoadedAnchors>,
    ) -> Self {
        Self::rotating(endpoint, property, token, bounds, sutura_http_client::fixed(bounds, anchors))
    }

    /// The rotation-lane constructor: holds the rotating agent handle a composition root built (via
    /// [`Self::rotating_agent`]) and drove to re-read on [`sutura_tls::POLL_INTERVAL`]. The reader is
    /// per-request, so the agent `current()` resolves to on the next `read` is the latest that loaded -
    /// a replaced bundle (`security.outbound.transport_anchors`, `github.com/telekom/sutura#125`) is
    /// adopted by the next read, no drain (per `docs/adr/0010`).
    #[must_use]
    pub const fn rotating(
        endpoint: Endpoint,
        property: String,
        token: Secret,
        bounds: ReadBounds,
        agent: sutura_tls::Rotating<ureq::Agent>,
    ) -> Self {
        Self {
            endpoint,
            property,
            data_contract_property: None,
            token,
            bounds,
            limits: PageLimits::DEFAULT.with_max_consecutive_empty(MAX_CONSECUTIVE_EMPTY),
            agent,
            dataset_query: None,
            dataset_filters: crate::scope::ScopeFilters::empty(),
            dataset_platform_scope: DatasetPlatformScope::new(),
            owner_policy: (true, true),
            facets: facets::Switches::ALL,
            links: lineage::LinkPolicy::ALL,
            structured_properties: None,
            view_facet_policy: ViewFacetPolicy::ALL,
        }
    }

    /// Replaces the page size, the entity bound and the consecutive-empty-page allowance, which
    /// default to [`PageLimits::DEFAULT`] raised to [`MAX_CONSECUTIVE_EMPTY`].
    #[must_use]
    pub const fn with_page_limits(mut self, limits: PageLimits) -> Self {
        self.limits = limits;
        self
    }

    /// `#2144`. Sets the server-side Lucene `query=` value for the `dataset` entity list -
    /// typically [`build_dataset_query`]'s result. `None` fetches every dataset, as before this
    /// existed.
    #[must_use]
    pub fn with_dataset_query(mut self, query: Option<String>) -> Self {
        self.dataset_query = query;
        self
    }

    /// Checks discovery filters on returned entities before reading their schema aspects.
    #[must_use]
    pub fn with_dataset_scope(mut self, filters: crate::scope::ScopeFilters, platforms: DatasetPlatformScope) -> Self {
        self.dataset_filters = filters;
        self.dataset_platform_scope = platforms;
        self
    }

    #[must_use]
    pub const fn with_owner_types(mut self, users: bool, groups: bool) -> Self {
        self.owner_policy = (users, groups);
        self
    }

    /// Whether `upstreamLineage` and `siblings` are read at all. Both are on until a deployment
    /// switches one off.
    #[must_use]
    pub const fn with_links(mut self, lineage: bool, siblings: bool) -> Self {
        self.links = lineage::LinkPolicy { lineage, siblings };
        self
    }

    /// Reads each dataset's `structuredProperties` under `policy`. `None` (the default) leaves the aspect unread.
    #[must_use]
    pub fn with_structured_properties(mut self, policy: Option<StructuredPropertyPolicy>) -> Self {
        self.structured_properties = policy;
        self
    }

    /// Builds the reader's rotating agent handle for a declared `security.outbound` set, and (when
    /// one is declared) the [`sutura_tls::Rotator`] the composition root drives on
    /// [`sutura_tls::POLL_INTERVAL`]. `None` (no declaration) returns a fixed handle over `ureq`'s
    /// compiled-in roots, presenting no identity, and no poll handle. Rebuilt over
    /// `RootCerts::Specific` from each freshly loaded bundle and, when
    /// [`sutura_tls::Declared::identity`] is declared, the freshly loaded identity too - never a
    /// union, never a second external read.
    ///
    /// # Errors
    ///
    /// The declared bundle or client identity cannot be loaded at boot.
    pub fn rotating_agent(
        bounds: ReadBounds,
        declared: Option<sutura_tls::Declared>,
    ) -> Result<OutboundAgent, sutura_tls::LoadError> {
        sutura_http_client::rotating_agent(bounds, declared)
    }

    pub(super) fn fetch_profiles(
        &self,
        budget: Budget,
        entity: &'static str,
        aspect: &'static str,
        urns: &[&String],
    ) -> Result<Vec<Value>, HttpReaderError> {
        let left = budget.remaining().ok_or(HttpReaderError::DeadlineSpent {
            entity,
            budget_seconds: self.bounds.timeout().as_secs(),
        })?;
        let url = format!("{}/openapi/v3/entity/{entity}/batchGet", self.endpoint.as_str());
        let body = urns
            .iter()
            .map(|urn| {
                let mut item = serde_json::Map::new();
                item.insert(String::from("urn"), Value::String((*urn).clone()));
                item.insert(String::from(aspect), Value::Object(serde_json::Map::new()));
                Value::Object(item)
            })
            .collect::<Vec<_>>();
        let body = serde_json::to_vec(&body).map_err(|cause| HttpReaderError::NotTheCanonicalShape { entity, cause })?;
        let cap = self.bounds.max_response_bytes();
        if body.len() as u64 > cap {
            return Err(HttpReaderError::TooLarge {
                entity,
                max_response_bytes: cap,
                page_size: urns.len(),
                deadline_seconds: self.bounds.timeout().as_secs(),
            });
        }
        let mut response = self
            .agent
            .current()
            .post(&url)
            .header("authorization", &self.bearer())
            .header("content-type", "application/json")
            .config()
            .timeout_global(Some(Budget::socket(left)))
            .build()
            .send(body)
            .map_err(|cause| HttpReaderError::Unreachable {
                entity,
                cause: Box::new(cause),
            })?;
        let status = response.status();
        let text = response
            .body_mut()
            .with_config()
            .limit(cap.saturating_add(cap.max(1024)))
            .read_to_string()
            .map_err(|cause| HttpReaderError::Unreadable {
                entity,
                cause: Box::new(cause),
            })?;
        if text.len() as u64 > cap {
            return Err(HttpReaderError::TooLarge {
                entity,
                max_response_bytes: cap,
                page_size: urns.len(),
                deadline_seconds: self.bounds.timeout().as_secs(),
            });
        }
        if !status.is_success() {
            return Err(HttpReaderError::Refused {
                entity,
                status: status.as_u16(),
                detail: EndpointMessage::bounded(&text),
            });
        }
        let value: Value = serde_json::from_str(&text).map_err(|cause| HttpReaderError::NotADocument { entity, cause })?;
        value.as_array().cloned().ok_or(HttpReaderError::UnexpectedShape {
            entity,
            field: "batchGet response",
            urn: None,
            platform: None,
            endpoint: None,
        })
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "a bearer has to reach the wire as text; the exposure here builds the one header \
                  value the client parses, which is the whole reason the token exists - the same \
                  shape sutura_exec_bigquery::adbc::identity::credential_options holds for its own \
                  once-only exposure at a boundary"
    )]
    fn bearer(&self) -> String {
        format!("Bearer {}", self.token.expose_secret())
    }

    /// Requests one entity type's page, checked as far as *the service answered and it fits the
    /// cap*. Everything past that - the envelope, the aspects inside it - is the caller's job.
    ///
    /// `pager` names the page size (`count`) and the `scrollId`. The scroll id is the service's own
    /// text, so it is percent-encoded into the query rather than spliced into the URL.
    fn fetch(
        &self,
        budget: Budget,
        entity: &'static str,
        aspects: &[&str],
        pager: &Pager,
        count: usize,
    ) -> Result<Value, HttpReaderError> {
        let left = budget.remaining().ok_or(HttpReaderError::DeadlineSpent {
            entity,
            budget_seconds: self.bounds.timeout().as_secs(),
        })?;
        let query = aspects
            .iter()
            .map(|aspect| format!("aspects={aspect}"))
            .collect::<Vec<_>>()
            .join("&");
        let url = format!("{}/openapi/v3/entity/{entity}?{query}&count={count}", self.endpoint.as_str());
        let mut request = self.agent.current().get(&url);
        if let Some(scroll_id) = pager.cursor() {
            request = request.query("scrollId", scroll_id);
        }
        // `#2144`: only the `dataset` entity list is narrowed server-side - the `semanticModel`
        // and `metric` reads never carry a scope filter, so this field only ever applies here.
        if entity == "dataset"
            && let Some(query) = &self.dataset_query
        {
            request = request.query("query", query);
        }
        let mut response = request
            .config()
            .timeout_global(Some(Budget::socket(left)))
            .build()
            .header("authorization", self.bearer())
            .call()
            .map_err(|cause| HttpReaderError::Unreachable {
                entity,
                cause: Box::new(cause),
            })?;
        let status = response.status();
        // `ureq`'s own `limit` is a generous BACKSTOP, set well above the deployment's declared
        // cap rather than at it - measured rather than assumed: a body landing exactly on a limit
        // set to `cap + 1` still failed the read on this version of `ureq`, so this module does
        // not rely on that library's own boundary behaviour for a precise refusal. What enforces
        // the deployment's own cap PRECISELY is the explicit length check below; `ureq`'s limit
        // exists only so a truly unbounded reply cannot be read into memory at all.
        let cap = self.bounds.max_response_bytes();
        let hard_ceiling = cap.saturating_add(cap.max(1024));
        let text = response
            .body_mut()
            .with_config()
            .limit(hard_ceiling)
            .read_to_string()
            .map_err(|cause| HttpReaderError::Unreadable {
                entity,
                cause: Box::new(cause),
            })?;
        if text.len() as u64 > cap {
            return Err(HttpReaderError::TooLarge {
                entity,
                max_response_bytes: cap,
                page_size: count,
                deadline_seconds: self.bounds.timeout().as_secs(),
            });
        }
        if !status.is_success() {
            return Err(HttpReaderError::Refused {
                entity,
                status: status.as_u16(),
                detail: EndpointMessage::bounded(&text),
            });
        }
        serde_json::from_str(&text).map_err(|cause| HttpReaderError::NotADocument { entity, cause })
    }

    /// What a page's own fields say about the rest of the list: its `scrollId`, absent or null or
    /// empty on the last page, and the `total` a surface may report for the whole list.
    fn report<'page>(page: &'page Value, returned: usize, entity: &'static str) -> Result<PageReport<'page>, HttpReaderError> {
        let next = match page.get("scrollId") {
            None | Some(Value::Null) => None,
            Some(Value::String(scroll_id)) => Some(scroll_id.as_str()).filter(|scroll_id| !scroll_id.is_empty()),
            Some(_) => {
                // A page-level defect, not a single record's - there is no entity to blame yet.
                return Err(HttpReaderError::UnexpectedShape {
                    entity,
                    field: "scrollId",
                    urn: None,
                    platform: None,
                    endpoint: None,
                });
            }
        };
        let total = page.get("total").and_then(Value::as_u64);
        Ok(PageReport::new(returned, next, total))
    }

    fn entities<'page>(page: &'page Value, entity: &'static str) -> Result<&'page [Value], HttpReaderError> {
        page.get("entities")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            // A page-level defect, not a single record's - there is no entity to blame yet.
            .ok_or_else(|| HttpReaderError::UnexpectedShape {
                entity,
                field: "entities",
                urn: None,
                platform: None,
                endpoint: None,
            })
    }

    /// Requests one page, halving `count` in place on a [`HttpReaderError::TooLarge`] refusal
    /// until it fits the cap or reaches one entity - `github.com/telekom/sutura#2143`. `count`
    /// is the caller's own running page size, carried in from the page before: once a page halves,
    /// every later page in the same scroll starts AT the halved size rather than re-paying the
    /// oversized request every time. A deployment whose single largest entity alone exceeds
    /// `max_response_bytes` gets the typed refusal at the floor of one, naming the page size, the
    /// cap and the deadline, rather than a silent truncation.
    fn fetch_within_cap(
        &self,
        budget: Budget,
        entity: &'static str,
        aspects: &[&str],
        pager: &Pager,
        count: &mut usize,
    ) -> Result<Value, HttpReaderError> {
        debug_assert!(*count >= 1, "a page size of zero has nothing left to halve");
        // A `usize` halves to 1 in at most `usize::BITS` steps, so that many attempts is a true
        // upper bound, not a guess - the loop below still exits on the first fit or refusal and
        // almost never spends more than a handful. `result` starts holding the first attempt so
        // the bound is reachable without an `unreachable!` after it: at `count == 1` the match
        // below can never take the halving arm again, so the last iteration always returns.
        let mut result = self.fetch(budget, entity, aspects, pager, *count);
        for _attempt in 1..usize::BITS {
            let before = *count;
            match result {
                Err(HttpReaderError::TooLarge { .. }) if *count > 1 => {
                    *count = count.div_ceil(2);
                    debug_assert!(*count < before, "halving must strictly shrink the page size");
                    result = self.fetch(budget, entity, aspects, pager, *count);
                }
                _ => return result,
            }
        }
        result
    }

    /// Follows one entity type's `scrollId` to the last page, handing each page's entities to
    /// `take`. The list is whole or the read is refused - see [`Pager`]. `count` starts at the
    /// reader's configured page size and only ever shrinks across the scroll: a page that halves
    /// to fit the cap makes every later page in this same read start at that smaller size too.
    fn read_pages(
        &self,
        budget: Budget,
        entity: &'static str,
        aspects: &[&str],
        mut take: impl FnMut(&[Value]) -> Result<(), HttpReaderError>,
    ) -> Result<(), HttpReaderError> {
        let mut pager = Pager::new(self.limits);
        let mut count = pager.page_size();
        loop {
            let page = self.fetch_within_cap(budget, entity, aspects, &pager, &mut count)?;
            let entities = Self::entities(&page, entity)?;
            take(entities)?;
            let report = Self::report(&page, entities.len(), entity)?;
            if !pager
                .advance(report)
                .map_err(|cause| HttpReaderError::Paging { entity, cause })?
            {
                return Ok(());
            }
        }
    }

    /// The profiles of the users and groups a page of datasets owns, each read only when the owner
    /// policy asks for that kind.
    fn read_owner_profiles_of(&self, budget: Budget, owner_urns: &[String]) -> OwnerProfileNames {
        let mut profiles = BTreeMap::new();
        if self.owner_policy.0 {
            let urns = owner_urns
                .iter()
                .filter(|urn| urn.starts_with("urn:li:corpuser:"))
                .cloned()
                .collect::<Vec<_>>();
            profiles.extend(
                self.read_owner_profiles(budget, &urns, OwnerProfileAspect::User)
                    .unwrap_or_default(),
            );
        }
        if self.owner_policy.1 {
            let urns = owner_urns
                .iter()
                .filter(|urn| urn.starts_with("urn:li:corpGroup:"))
                .cloned()
                .collect::<Vec<_>>();
            profiles.extend(
                self.read_owner_profiles(budget, &urns, OwnerProfileAspect::Group)
                    .unwrap_or_default(),
            );
        }
        profiles
    }

    /// The `dataset` entity type: schema, descriptions, tags and glossary terms for discovery.
    ///
    /// **Unmeasured against a live instance** - see the module header. `Model.table` is the
    /// entity's whole URN name segment ([`harvest::split_dataset_urn`]), and the catalog names the
    /// model from it and the platform. `read` records every urn read, and a relationship endpoint
    /// resolves only through one of those exact urns ([`harvest::one_endpoint`]).
    fn read_datasets(
        &self,
        budget: Budget,
        read: &mut BTreeSet<String>,
        strict: bool,
        skips: &mut Vec<Skip>,
    ) -> Result<Vec<DatasetAspect>, HttpReaderError> {
        const ENTITY: &str = "dataset";
        let mut datasets = Vec::new();
        let mut aspects = vec![
            "schemaMetadata",
            "datasetProperties",
            "globalTags",
            "editableDatasetProperties",
            "editableSchemaMetadata",
            "glossaryTerms",
        ];
        if self.owner_policy.0 || self.owner_policy.1 {
            aspects.push("ownership");
        }
        if self.facets.domains {
            aspects.push("domains");
        }
        if self.facets.incidents {
            aspects.push("incidentsSummary");
        }
        if self.links.lineage {
            aspects.push("upstreamLineage");
        }
        if self.links.siblings {
            aspects.push("siblings");
        }
        if self.structured_properties.is_some() {
            aspects.push("structuredProperties");
        }
        aspects.extend(["subTypes", "viewProperties"]);
        if self.view_facet_policy.containers() {
            aspects.push("container");
        }
        if self.dataset_platform_scope.values().any(|instances| !instances.is_empty()) {
            aspects.push("dataPlatformInstance");
        }
        let scoped = self.dataset_filters != crate::scope::ScopeFilters::empty() || !self.dataset_platform_scope.is_empty();
        let mut profile_urns = BTreeSet::new();
        let mut term_urns = BTreeSet::new();
        let mut term_names = BTreeMap::new();
        let mut domain_names = facets::DomainNames::default();
        let mut property_urns = BTreeSet::new();
        let mut property_definitions = structured_properties::Definitions::new();
        let mut containers = view_facets::Containers::default();
        self.read_pages(budget, ENTITY, &aspects, |entities| {
            domain_names.resolve(
                self,
                budget,
                entities.iter().filter(|entity| {
                    !scoped || harvest::scoped_out(entity, &self.dataset_filters, &self.dataset_platform_scope).is_none()
                }),
            );
            if self.view_facet_policy.containers() {
                containers.resolve(
                    self,
                    budget,
                    entities
                        .iter()
                        .filter(|entity| {
                            !scoped || harvest::scoped_out(entity, &self.dataset_filters, &self.dataset_platform_scope).is_none()
                        })
                        .filter_map(view_facets::container_urn),
                );
            }
            let terms = entities
                .iter()
                .filter(|entity| {
                    !scoped || harvest::scoped_out(entity, &self.dataset_filters, &self.dataset_platform_scope).is_none()
                })
                .flat_map(harvest::glossary_term_urns)
                .filter(|urn| {
                    if term_urns.contains(urn) || term_urns.len() >= owner_profiles::MAX_OWNER_URNS {
                        return false;
                    }
                    term_urns.insert(urn.clone())
                })
                .collect::<Vec<_>>();
            term_names.extend(self.read_glossary_term_names(budget, &terms).unwrap_or_default());
            if let Some(policy) = &self.structured_properties {
                let wanted = structured_properties::new_urns(entities, policy, &mut property_urns);
                property_definitions.extend(structured_properties::read_definitions(self, budget, &wanted));
            }
            let owner_urns = entities
                .iter()
                .filter(|entity| {
                    !scoped || harvest::scoped_out(entity, &self.dataset_filters, &self.dataset_platform_scope).is_none()
                })
                .flat_map(|entity| harvest::owner_urns(entity, self.owner_policy.0, self.owner_policy.1))
                .filter(|urn| profile_urns.len() < owner_profiles::MAX_OWNER_URNS && profile_urns.insert(urn.clone()))
                .collect::<Vec<_>>();
            let profiles = self.read_owner_profiles_of(budget, &owner_urns);
            for entity in entities {
                if scoped && let Some(skip) = harvest::scoped_out(entity, &self.dataset_filters, &self.dataset_platform_scope) {
                    if let crate::SkippedEntity::Dataset(urn) = skip.entity() {
                        // Keep the relationship join; the assembler already cascades scope exclusions.
                        read.insert(urn.as_str().to_owned());
                    }
                    skips.push(skip);
                    continue;
                }
                if let Some(mut dataset) = harvest_dataset_named(entity, read, strict, skips, &term_names)? {
                    harvest::apply_owners(
                        entity,
                        &mut dataset,
                        self.owner_policy.0,
                        self.owner_policy.1,
                        &profiles,
                        skips,
                    );
                    let mut dataset = facets::apply(self, entity, dataset, &domain_names);
                    let (upstreams, siblings) = lineage::read(entity, &dataset, self.links, strict, skips)?;
                    dataset = dataset.with_lineage(upstreams, siblings);
                    if let Some(policy) = &self.structured_properties {
                        dataset = structured_properties::attach(
                            dataset,
                            entity,
                            policy,
                            &property_definitions,
                            self.data_contract_property.as_ref(),
                        );
                    }
                    dataset = dataset.with_view_facets(view_facets::harvest(entity, &self.view_facet_policy, &containers));
                    datasets.push(dataset);
                }
            }
            Ok(())
        })?;
        Ok(datasets)
    }

    /// The `semanticModel` entity type's `semanticModelInfo` aspect, whose `relationships[]` array
    /// this reader walks. Real `DataHub` carries a joined relationship INSIDE
    /// `semanticModelInfo.value.relationships[]`, not as a top-level aspect - measured against the
    /// docker tier (2026-09-16); a top-level `semanticModelRelationship` write is accepted and then
    /// dropped by GMS, so the nested shape is the only one the two transports share.
    ///
    /// `fromColumns`/`toColumns` arrive as arrays; this crate's own [`RelationshipAspect`] carries
    /// one column per side, so a relationship declaring more than one is refused by name
    /// ([`HttpReaderError::UnexpectedShape`]) rather than reduced to a guess - `docs/adr/0016`'s
    /// "Field by field" table already names this as a place `DataHub` is WIDER than this adapter.
    /// A `semanticModel` entity with `semanticModelInfo` but no `relationships` contributes none,
    /// the same way a dataset with no annotation contributes an empty description.
    fn read_relationships(
        &self,
        budget: Budget,
        read: &BTreeSet<String>,
        strict: bool,
        skips: &mut Vec<Skip>,
    ) -> Result<Vec<RelationshipAspect>, HttpReaderError> {
        const ENTITY: &str = "semanticModel";
        let mut relationships = Vec::new();
        self.read_pages(budget, ENTITY, &["semanticModelInfo"], |entities| {
            for entity in entities {
                const VALUE_FIELD: &str = "semanticModelInfo.value";
                // The `semanticModel` entity's own urn - distinct from any dataset urn it relates,
                // read straight off the entity rather than threaded in, since it is already here.
                let entity_urn = entity.get("urn").and_then(Value::as_str);
                let Some(info) = entity.get("semanticModelInfo").and_then(|aspect| aspect.get("value")) else {
                    if strict {
                        return Err(HttpReaderError::UnexpectedShape {
                            entity: ENTITY,
                            field: VALUE_FIELD,
                            urn: entity_urn.map(RawUrn::new),
                            platform: None,
                            endpoint: None,
                        });
                    }
                    let (urn, skip_entity) = urn_or_unparsed(entity);
                    skips.push(Skip::new(
                        urn.unwrap_or_else(|| skip_entity.to_string()),
                        skip_entity,
                        None,
                        Some(ElementPath::new(VALUE_FIELD)),
                        SkipReason::MalformedEntity {
                            entity: ENTITY,
                            field: VALUE_FIELD,
                        },
                    ));
                    continue;
                };
                let list = info
                    .get("relationships")
                    .and_then(Value::as_array)
                    .map_or_default(Vec::as_slice);
                for relationship in list {
                    if let Some(aspect) = harvest_relationship(relationship, read, strict, skips, entity_urn)? {
                        relationships.push(aspect);
                    }
                }
            }
            Ok(())
        })?;
        Ok(relationships)
    }

    /// The `metric` entity type: `metricInfo` for the promotion candidate's raw half,
    /// `structuredProperties` for the deployment-defined certified half.
    ///
    /// **Measured against a live instance** - see the module header; this maps exactly the envelope
    /// `tests/provisioned.rs`'s `harvest` compared byte-for-byte against the recorded fixture.
    fn read_metrics(&self, budget: Budget, strict: bool, skips: &mut Vec<Skip>) -> Result<Vec<MetricAspect>, HttpReaderError> {
        const ENTITY: &str = "metric";
        let mut metrics = Vec::new();
        self.read_pages(budget, ENTITY, &["metricInfo", "structuredProperties"], |entities| {
            for entity in entities {
                if let Some(metric) = harvest_metric(entity, &self.property, strict, skips)? {
                    metrics.push(metric);
                }
            }
            Ok(())
        })?;
        Ok(metrics)
    }

    /// Shared body of [`AspectReader::read`] and [`AspectReader::read_with_skips`]: `strict` picks
    /// which of the two this reader is asked for, and every entity-level defect below the whole
    /// snapshot is localised the same way either way - refused by name when `strict`, collected
    /// into `skips` and the rest of the read continued otherwise.
    fn read_strict(&self, strict: bool) -> SkippedSnapshot {
        let budget = Budget::opened(self.bounds.timeout());
        let mut skips = Vec::new();
        let snapshot = (|| -> Result<Snapshot, HttpReaderError> {
            let mut read = BTreeSet::new();
            let datasets = self.read_datasets(budget, &mut read, strict, &mut skips)?;
            let relationships = self.read_relationships(budget, &read, strict, &mut skips)?;
            let metrics = self.read_metrics(budget, strict, &mut skips)?;
            Ok(Snapshot::new(datasets, relationships, metrics))
        })();
        snapshot
            .map(|snapshot| (snapshot, skips))
            .map_err(|cause| DataHubError::Read { cause: Box::new(cause) })
    }
}

pub use query::{DatasetPlatformScope, DatasetQueryTooLong, build_dataset_query, restrict_dataset_query};

#[derive(Clone, Copy)]
pub(crate) enum OwnerProfileAspect {
    User,
    Group,
    GlossaryTerm,
    Domain,
}

type OwnerProfileNames = std::collections::BTreeMap<String, String>;

mod owner_profiles;
mod structured_properties;
mod view_facets;

mod query;

impl AspectReader for HttpAspectReader {
    fn read(&self) -> Result<Snapshot, DataHubError> {
        self.read_strict(true).map(|(snapshot, _)| snapshot)
    }

    fn read_with_skips(&self, strict: bool) -> SkippedSnapshot {
        self.read_strict(strict)
    }
}

mod facets;
mod harvest;
mod lineage;
use harvest::{harvest_dataset_named, harvest_metric, harvest_relationship, urn_or_unparsed};

#[cfg(test)]
mod tests;
