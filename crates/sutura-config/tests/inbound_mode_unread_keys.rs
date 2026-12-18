#![forbid(unsafe_code)]

//! A key the declared inbound mode does not read is refused naming the mode that does, instead of
//! loading and being ignored.

#[cfg(test)]
mod tests {
    use sutura_config::{Environment, Settings, Sources};

    const DIRECT: &str = "security:\n  identity: multi-user\n  inbound:\n    mode: direct\n    resource: https://sutura.example.com\n    \
                          authorization_server: https://issuer.example.com\n    key_set_file: /etc/sutura/jwks.json\n    \
                          algorithms: [RS256]\n";
    const GATEWAY: &str = "security:\n  identity: multi-user\n  inbound:\n    mode: behind-gateway\n    transit_header: x-transit-proof\n    \
                           transit_issuer: https://gateway.example.com\n    transit_audience: https://sutura.example.com\n    \
                           transit_token_type: at+jwt\n    key_set_file: /etc/sutura/jwks.json\n    algorithms: [ES256]\n";

    fn load(base: &str, extra: &str) -> Result<Settings, sutura_config::SettingsLoadError> {
        Settings::load(&Sources::defaults(Environment::Development).with_overlay(format!("{base}{extra}")))
    }

    fn refusal(base: &str, extra: &str) -> String {
        load(base, extra)
            .expect_err("a key the mode does not read is refused")
            .reason()
            .to_string()
    }

    #[test]
    fn both_modes_load_without_the_other_modes_keys() {
        load(DIRECT, "").expect("a direct declaration loads");
        load(GATEWAY, "").expect("a behind-gateway declaration loads");
    }

    #[test]
    fn a_direct_declaration_refuses_each_key_only_behind_a_gateway_reads() {
        for (written, key) in [
            ("    transit_header: x-transit-proof\n", "transit_header"),
            ("    transit_issuer: https://gateway.example.com\n", "transit_issuer"),
            ("    transit_audience: https://sutura.example.com\n", "transit_audience"),
            (
                "    transit_request_path_prefix: /hub/app/v1/\n",
                "transit_request_path_prefix",
            ),
            (
                "    transit_audience_absent_because: the gateway signs no aud claim\n",
                "transit_audience_absent_because",
            ),
            ("    transit_token_type: at+jwt\n", "transit_token_type"),
            ("    transit_max_lifetime_seconds: 60\n", "transit_max_lifetime_seconds"),
            ("    accept_long_transit_lifetime: true\n", "accept_long_transit_lifetime"),
        ] {
            let message = refusal(DIRECT, written);
            assert!(
                message.contains(&format!("`security.inbound.{key}`")) && message.contains("`behind-gateway`"),
                "{key}: {message}"
            );
        }
    }

    #[test]
    fn a_behind_gateway_declaration_refuses_each_key_only_direct_reads() {
        for (written, key) in [
            ("    resource: https://sutura.example.com\n", "resource"),
            (
                "    authorization_server: https://issuer.example.com\n",
                "authorization_server",
            ),
            ("    token_type: at+jwt\n", "token_type"),
            ("    accept_any_token_type: true\n", "accept_any_token_type"),
        ] {
            let message = refusal(GATEWAY, written);
            assert!(
                message.contains(&format!("`security.inbound.{key}`")) && message.contains("`direct`"),
                "{key}: {message}"
            );
        }
    }
}
