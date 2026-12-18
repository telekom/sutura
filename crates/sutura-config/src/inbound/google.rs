//! Direct verification of opaque Google access tokens; no JWT key source is implied.

use super::{ClientId, GrantedScopes, InvalidInboundValue, IssuerUrl, MaxTokenBytes, ResourceIdentifier, TokenAudience};
use crate::google_endpoints::{GoogleApiEndpoint, InvalidGoogleEndpoint};
use crate::raw::RawInbound;
use crate::sources::address_domains::{AddressDomains, InvalidAddressDomains};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidGoogleVerifier {
    #[error("google_tokeninfo requires `{key}`")]
    Required { key: &'static str },
    #[error("google_tokeninfo refuses `{key}`; it does not validate JWTs or gateway assertions")]
    Inapplicable { key: &'static str },
    #[error("google_tokeninfo is direct only and requires https://accounts.google.com as authorization_server")]
    ModeOrIssuer,
    #[error(transparent)]
    Value(#[from] InvalidInboundValue),
    #[error(transparent)]
    Endpoint(#[from] InvalidGoogleEndpoint),
    #[error(transparent)]
    Domains(#[from] InvalidAddressDomains),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleTokenInfo {
    resource: ResourceIdentifier,
    issuer: IssuerUrl,
    client: TokenAudience,
    hosted_domains: Option<AddressDomains>,
    required_scopes: GrantedScopes,
    endpoint: GoogleApiEndpoint,
}

impl GoogleTokenInfo {
    /// Reads one `verifier: google_tokeninfo` entry.
    ///
    /// The destructure of [`RawInbound`] names every field, so the compiler forces a field added
    /// there to be named in the pattern. It does not force the key to be read or refused: a binding
    /// such as `new_key: _x` compiles, so that classification is held by review. `id`, `path` and
    /// `verifier` are read by the caller.
    pub(crate) fn parse(raw: &RawInbound, default_endpoint: &GoogleApiEndpoint) -> Result<Self, InvalidGoogleVerifier> {
        let RawInbound {
            id: _read_by_the_caller_id,
            verifier: _read_by_the_caller_verifier,
            path: _read_by_the_caller_path,
            client_id,
            hosted_domains,
            required_scopes,
            tokeninfo_endpoint,
            max_token_bytes,
            mode,
            resource,
            authorization_server,
            transit_header,
            transit_issuer,
            transit_audience,
            transit_request_path_prefix,
            transit_audience_absent_because,
            audience,
            extra_scope_claims,
            granted_scopes,
            key_set_file,
            key_set_url,
            key_set_max_stale_seconds,
            algorithms,
            token_type,
            accept_any_token_type,
            transit_token_type,
            transit_max_lifetime_seconds,
            accept_long_transit_lifetime,
            transit_single_use,
            address_claim,
            accept_address_claim,
            token_header,
            requires_gateway,
        } = raw;
        if mode.as_deref() != Some("direct") || authorization_server.as_deref() != Some("https://accounts.google.com") {
            return Err(InvalidGoogleVerifier::ModeOrIssuer);
        }
        for (present, key) in [
            (key_set_file.is_some(), "key_set_file"),
            (key_set_url.is_some(), "key_set_url"),
            (!algorithms.is_empty(), "algorithms"),
            (key_set_max_stale_seconds.is_some(), "key_set_max_stale_seconds"),
            (token_type.is_some() || *accept_any_token_type, "token_type"),
            (audience.is_some(), "audience"),
            (extra_scope_claims.is_some(), "extra_scope_claims"),
            (transit_header.is_some(), "transit_header"),
            (transit_issuer.is_some(), "transit_issuer"),
            (transit_audience.is_some(), "transit_audience"),
            (transit_request_path_prefix.is_some(), "transit_request_path_prefix"),
            (transit_audience_absent_because.is_some(), "transit_audience_absent_because"),
            (transit_token_type.is_some(), "transit_token_type"),
            (transit_max_lifetime_seconds.is_some(), "transit_max_lifetime_seconds"),
            (*accept_long_transit_lifetime, "accept_long_transit_lifetime"),
            (*transit_single_use, "transit_single_use"),
            (granted_scopes.is_some(), "granted_scopes"),
            (address_claim.is_some() || *accept_address_claim, "address_claim"),
            (token_header.is_some(), "token_header"),
            (requires_gateway.is_some(), "requires_gateway"),
        ] {
            if present {
                return Err(InvalidGoogleVerifier::Inapplicable { key });
            }
        }
        let resource = ResourceIdentifier::parse(required(resource.as_deref(), "resource")?)?
            .limiting_token_bytes(max_token_bytes.map_or(Ok(MaxTokenBytes::DEFAULT), MaxTokenBytes::parse)?);
        let client = required(client_id.as_deref(), "client_id")?;
        let _checked = ClientId::parse("security.inbound.client_id", client)?;
        let required_scopes = required_scopes
            .as_deref()
            .ok_or(InvalidGoogleVerifier::Required { key: "required_scopes" })?;
        Ok(Self {
            resource,
            issuer: IssuerUrl::parse("https://accounts.google.com")?,
            client: TokenAudience::parse(client)?,
            hosted_domains: hosted_domains.as_deref().map(AddressDomains::parse).transpose()?,
            required_scopes: GrantedScopes::parse(required_scopes)?,
            endpoint: tokeninfo_endpoint
                .as_deref()
                .map(|endpoint| GoogleApiEndpoint::parse("tokeninfo", endpoint))
                .transpose()?
                .unwrap_or_else(|| default_endpoint.clone()),
        })
    }
    #[must_use]
    pub const fn max_token_bytes(&self) -> MaxTokenBytes {
        self.resource.max_token_bytes()
    }
    #[must_use]
    pub const fn resource(&self) -> &ResourceIdentifier {
        &self.resource
    }
    #[must_use]
    pub const fn issuer(&self) -> &IssuerUrl {
        &self.issuer
    }
    #[must_use]
    pub const fn client(&self) -> &TokenAudience {
        &self.client
    }
    #[must_use]
    pub const fn required_scopes(&self) -> &GrantedScopes {
        &self.required_scopes
    }
    #[must_use]
    pub const fn endpoint(&self) -> &GoogleApiEndpoint {
        &self.endpoint
    }
    #[must_use]
    pub const fn hosted_domains(&self) -> Option<&AddressDomains> {
        self.hosted_domains.as_ref()
    }
}

fn required<'a>(value: Option<&'a str>, key: &'static str) -> Result<&'a str, InvalidGoogleVerifier> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or(InvalidGoogleVerifier::Required { key })
}
