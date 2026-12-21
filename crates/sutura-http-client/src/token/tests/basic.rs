//! The client-credentials grant with the client sent in HTTP Basic form.

use sutura_domain::identity::Secret;

use super::{budget, granted};
use crate::ReadBounds;
use crate::delegation::{ExchangeClient, TokenEndpoint};
use crate::test_support::FakeServer;
use crate::token::{ClientAuth, ClientCredentials, Scopes, TokenSource};

fn basic_grant_at(server: &FakeServer, scopes: Scopes) -> TokenSource {
    let bounds = ReadBounds::parse(5, 1024).expect("test bounds are nonzero");
    let endpoint = TokenEndpoint::parse(&format!("{}/oauth2/token", server.endpoint())).expect("a loopback endpoint parses");
    let client = ExchangeClient::new("sutura:catalog", Secret::new("s3cr+t/value")).expect("a printable identifier");
    TokenSource::ClientCredentials(ClientCredentials::at(
        endpoint,
        client,
        scopes,
        ClientAuth::Basic,
        crate::fixed(bounds, None),
    ))
}

#[test]
fn basic_auth_sends_the_form_encoded_client_in_the_header_and_only_the_grant_in_the_body() {
    let server = FakeServer::start(vec![granted("minted-token", 3600)]);
    let bearer = basic_grant_at(&server, Scopes::default())
        .bearer(budget())
        .expect("the grant answers");
    let requests = server.finish();
    assert_eq!(bearer.header(), "Bearer minted-token");
    let [request] = requests.as_slice() else {
        panic!("expected exactly one request, got {requests:?}");
    };
    // base64 of `sutura%3Acatalog:s3cr%2Bt%2Fvalue`, encoded outside this crate.
    assert_eq!(
        request.authorization(),
        Some("Basic c3V0dXJhJTNBY2F0YWxvZzpzM2NyJTJCdCUyRnZhbHVl")
    );
    assert_eq!(request.body(), "grant_type=client_credentials");
}

#[test]
fn a_basic_grant_sends_its_scopes_form_encoded_in_the_body() {
    let server = FakeServer::start(vec![granted("minted-token", 3600)]);
    let scopes = Scopes::parse(["mcp:read", "catalog"]).expect("two scope tokens");
    drop(basic_grant_at(&server, scopes).bearer(budget()).expect("the grant answers"));
    let requests = server.finish();
    assert_eq!(requests[0].body(), "grant_type=client_credentials&scope=mcp%3Aread+catalog");
}
