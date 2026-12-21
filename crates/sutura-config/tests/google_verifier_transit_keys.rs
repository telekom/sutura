#![forbid(unsafe_code)]

//! A `google_tokeninfo` verifier refuses each `transit_*` key, naming that key.

#[cfg(test)]
mod tests {
    use sutura_config::{Environment, Settings, Sources};

    const GOOGLE: &str = "security:\n  identity: multi-user\n  inbound:\n    - id: google\n      path: /google/mcp\n      mode: direct\n      \
                          verifier: google_tokeninfo\n      resource: https://sutura.example.com/google/mcp\n      \
                          authorization_server: https://accounts.google.com\n      client_id: dedicated.apps.googleusercontent.com\n      \
                          hosted_domains: [example.com]\n      required_scopes: [https://www.googleapis.com/auth/bigquery.readonly]\n";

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
    fn a_google_verifier_refuses_each_transit_key_naming_it() {
        for (written, key) in [
            ("      transit_header: x-transit-proof\n", "transit_header"),
            ("      transit_issuer: https://gateway.example.com\n", "transit_issuer"),
            ("      transit_audience: https://sutura.example.com\n", "transit_audience"),
            ("      transit_token_type: at+jwt\n", "transit_token_type"),
            ("      transit_max_lifetime_seconds: 60\n", "transit_max_lifetime_seconds"),
            ("      accept_long_transit_lifetime: true\n", "accept_long_transit_lifetime"),
            ("      transit_single_use: true\n", "transit_single_use"),
        ] {
            let error = Settings::load(&Sources::defaults(Environment::Development).with_overlay(format!("{GOOGLE}{written}")))
                .expect_err("a transit key the google verifier does not read is refused");
            let message = rendered(&error);
            assert!(
                message.contains(&format!("google_tokeninfo refuses `{key}`")),
                "{key}: {message}"
            );
        }
    }
}
