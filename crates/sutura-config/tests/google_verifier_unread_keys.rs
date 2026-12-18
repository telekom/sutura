#![forbid(unsafe_code)]

//! A `google_tokeninfo` verifier refuses the gateway-pairing and request-path keys it does not read,
//! naming the key, instead of loading with the requirement unenforced.

#[cfg(test)]
mod tests {
    use sutura_config::{Environment, Settings, Sources};

    const GATEWAY: &str = "security:\n  identity: multi-user\n  inbound:\n    - id: gw\n      path: /gw/mcp\n      mode: behind-gateway\n      \
                           transit_header: authorization\n      transit_issuer: https://gateway.example.com\n      \
                           transit_audience: https://sutura.example.com/gw/mcp\n      transit_token_type: at+jwt\n      \
                           key_set_file: /etc/sutura/gateway-keys.json\n      algorithms: [ES256]\n";
    const GOOGLE: &str = "    - id: google\n      path: /google/mcp\n      mode: direct\n      verifier: google_tokeninfo\n      \
                          resource: https://sutura.example.com/google/mcp\n      authorization_server: https://accounts.google.com\n      \
                          client_id: dedicated.apps.googleusercontent.com\n      hosted_domains: [example.com]\n      \
                          required_scopes: [https://www.googleapis.com/auth/bigquery.readonly]\n";

    fn load(extra: &str) -> Result<Settings, sutura_config::SettingsLoadError> {
        Settings::load(&Sources::defaults(Environment::Development).with_overlay(format!("{GATEWAY}{GOOGLE}{extra}")))
    }

    fn rendered(error: &dyn std::error::Error) -> String {
        let mut message = error.to_string();
        let mut next = error.source();
        while let Some(cause) = next {
            message.push_str(&cause.to_string());
            next = cause.source();
        }
        message
    }

    #[test]
    fn a_google_verifier_beside_a_gateway_loads_without_the_pairing_keys() {
        load("").expect("a google verifier and a gateway entry on their own paths load");
    }

    #[test]
    fn a_google_verifier_refuses_each_pairing_and_request_path_key_it_does_not_read() {
        for (written, key) in [
            ("      token_header: x-caller-token\n", "token_header"),
            ("      requires_gateway: gw\n", "requires_gateway"),
            ("      transit_request_path_prefix: /gw/\n", "transit_request_path_prefix"),
            (
                "      transit_audience_absent_because: the gateway binds by request path\n",
                "transit_audience_absent_because",
            ),
        ] {
            let error = load(written).expect_err("a key the google verifier does not read is refused");
            let message = rendered(&error);
            assert!(
                message.contains(&format!("google_tokeninfo refuses `{key}`")),
                "{key}: {message}"
            );
        }
    }
}
