#![forbid(unsafe_code)]

//! A `foundry` or `node` source endpoint carrying userinfo is refused at load, before the startup log
//! prints the resolved settings.

#[cfg(test)]
mod tests {
    use sutura_config::{Environment, InvalidSourceRegistry, Settings, SettingsError, Sources};

    const FOUNDRY: &str = "security:\n  identity: single-user\n  single_user_because: one operator\nsources:\n  warehouse:\n    \
                           kind: foundry\n    endpoint: ENDPOINT\n    ontology: sales\n    token_file: /run/sutura/foundry-token\n    \
                           posture: shared-service-user\n";
    const NODE: &str = "security:\n  identity: multi-user\n  inbound:\n    mode: direct\n    resource: https://sutura.example.com\n    \
                        authorization_server: https://issuer.example.com\n    key_set_file: /etc/sutura/jwks.json\n    \
                        algorithms: [RS256]\nsources:\n  sales:\n    kind: node\n    endpoint: ENDPOINT\n    \
                        posture: impersonation-at-source\n    delegation:\n      - token_endpoint: https://idp.example.com/token\n        \
                        client_id: sutura\n        client_secret_file: /run/secrets/idp-client\n        audience: https://node-b.example.com\n";

    fn load(template: &str, endpoint: &str) -> Result<Settings, sutura_config::SettingsLoadError> {
        Settings::load(&Sources::defaults(Environment::Development).with_overlay(template.replace("ENDPOINT", endpoint)))
    }

    #[test]
    fn a_source_endpoint_with_userinfo_is_refused_at_load_without_being_quoted() {
        for template in [FOUNDRY, NODE] {
            for endpoint in ["https://svc:s3cret@host.example.com", "https://svc/x:s3cret@host.example.com"] {
                let error = load(template, endpoint).expect_err("an endpoint with userinfo is refused");
                let SettingsError::Sources { ref cause } = *error.reason() else {
                    panic!("expected a sources refusal, got {error:?}");
                };
                assert!(
                    matches!(*cause, InvalidSourceRegistry::CredentialsInUrl { key: "endpoint", .. }),
                    "{cause:?}"
                );
                let rendered = format!("{error} {error:?}");
                assert!(!rendered.contains("s3cret"), "{rendered}");
            }
        }
    }

    #[test]
    fn a_source_endpoint_without_userinfo_loads() {
        load(FOUNDRY, "https://foundry.example.com").expect("a foundry endpoint without userinfo loads");
        load(NODE, "https://node-b.example.com").expect("a node endpoint without userinfo loads");
    }
}
