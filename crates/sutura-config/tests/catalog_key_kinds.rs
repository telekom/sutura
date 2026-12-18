#![forbid(unsafe_code)]

//! Which `catalogs[]` keys each kind reads, and what a reader's `token_file` may be: a key a kind
//! never reads is refused rather than dropped, and a token path names one file on every host.

#[cfg(test)]
mod tests {
    use sutura_config::{Environment, Settings, SettingsLoadError, Sources};

    const HEAD: &str = "
security:
  identity: single-user
  single_user_because: a test
sources:
  warehouse:
    kind: files
    data_dir: /srv/data
    posture: shared-service-user
catalogs:
";

    const DIRECTORIES: &str = "    dir: /catalog\n    data_dir: /data\n";
    const READER: &str = "    endpoint: https://svc.example\n    token_file: /run/secrets/token\n";
    const RDBMS: &str = "    environment: prod\n    source_alias: warehouse\n    connection:\n      host: 127.0.0.1\n      \
                         port: 5432\n      database: dictionary\n      user: reader\n      \
                         password_file: /run/secrets/dictionary\n      transport_mode: plaintext\n";
    const ONTOLOGY: &str = "    foundry:\n      ontology: sales\n";
    const ENTROPY: &str = "    endpoint: https://svc.example\n    metric_property: m\n    api_key_file: /run/secrets/key\n";

    /// A catalog of `kind` with the keys it needs and nothing else, indented under its list item.
    fn complete(kind: &str) -> String {
        let body = match kind {
            "markdown" | "okf" | "datacontract" => DIRECTORIES.to_owned(),
            "openmetadata" | "cube" | "openapi" => format!("{DIRECTORIES}{READER}"),
            "datahub" => format!("{DIRECTORIES}{READER}    metric_property: m\n"),
            "rdbms" => RDBMS.to_owned(),
            "foundry" => format!("{READER}{ONTOLOGY}"),
            "entropy" => ENTROPY.to_owned(),
            other => panic!("no fixture for {other}"),
        };
        format!("  - name: catalog\n    kind: {kind}\n    version: test-1\n{body}")
    }

    fn load(catalog: &str) -> Result<Settings, SettingsLoadError> {
        Settings::load(&Sources::defaults(Environment::Development).with_overlay(format!("{HEAD}{catalog}")))
    }

    fn refusal(catalog: &str) -> String {
        format!("{:?}", load(catalog).expect_err("the entry is refused").reason())
    }

    /// The refusal's own sentence, the one an operator reads.
    fn sentence(catalog: &str) -> String {
        let refused = load(catalog).expect_err("the entry is refused");
        std::error::Error::source(refused.reason()).map_or_default(ToString::to_string)
    }

    const NON_DIALING: [&str; 4] = ["markdown", "okf", "datacontract", "rdbms"];
    const NO_METRIC_PROPERTY: [&str; 8] = [
        "markdown",
        "okf",
        "datacontract",
        "rdbms",
        "openmetadata",
        "cube",
        "openapi",
        "foundry",
    ];

    #[test]
    fn a_reader_key_on_a_kind_that_opens_no_service_is_refused_naming_key_and_kind() {
        for kind in ["openmetadata", "cube", "openapi", "datahub", "foundry", "entropy"] {
            let loaded = load(&format!(
                "{}    deadline_seconds: 30\n    max_response_bytes: 1048576\n",
                complete(kind)
            ));
            assert!(loaded.is_ok(), "{kind}: {:?}", loaded.err());
        }
        for kind in NON_DIALING {
            for (key, value) in [
                ("endpoint", "https://svc.example"),
                ("token_file", "/run/secrets/token"),
                ("deadline_seconds", "30"),
                ("max_response_bytes", "1048576"),
            ] {
                let refused = refusal(&format!("{}    {key}: {value}\n", complete(kind)));
                let expected = format!("KeyNotReadByKind {{ name: SourceName(\"catalog\"), key: \"{key}\", kind: \"{kind}\" }}");
                assert!(refused.contains(&expected), "{kind} {key}: {refused}");
                let said = sentence(&format!("{}    {key}: {value}\n", complete(kind)));
                assert_eq!(
                    said,
                    format!("`catalogs.catalog.{key}` is not read when `kind` is `{kind}` - remove it")
                );
            }
        }
    }

    #[test]
    fn audience_is_refused_on_a_kind_that_does_not_read_it_naming_the_three_that_do() {
        for kind in ["markdown", "openmetadata", "foundry"] {
            let said = sentence(&format!("{}    audience: open\n", complete(kind)));
            assert_eq!(
                said,
                "`catalogs.catalog.audience` is read only when `kind` is `datahub`, `rdbms` or `entropy`"
            );
        }
        for kind in ["datahub", "rdbms", "entropy"] {
            let loaded = load(&format!("{}    audience: open\n", complete(kind)));
            assert!(loaded.is_ok(), "{kind}: {:?}", loaded.err());
        }
    }

    #[test]
    fn metric_property_is_refused_on_every_kind_that_holds_no_metric_document() {
        for kind in NO_METRIC_PROPERTY {
            let refused = refusal(&format!("{}    metric_property: m\n", complete(kind)));
            let expected =
                format!("KeyNotReadByKind {{ name: SourceName(\"catalog\"), key: \"metric_property\", kind: \"{kind}\" }}");
            assert!(refused.contains(&expected), "{kind}: {refused}");
        }
    }

    #[test]
    fn owners_is_refused_on_every_kind_but_datahub() {
        for kind in NO_METRIC_PROPERTY.into_iter().chain(["entropy"]) {
            let refused = refusal(&format!("{}    owners: off\n", complete(kind)));
            assert!(
                refused.contains("ScopeFilterOnOtherKind") && refused.contains("key: \"owners\""),
                "{kind}: {refused}"
            );
        }
        let loaded = load(&format!("{}    owners: off\n", complete("datahub")));
        assert!(loaded.is_ok(), "{:?}", loaded.err());
    }

    #[test]
    fn a_blank_token_file_is_refused_as_missing_on_every_reader() {
        for (kind, expected) in [
            ("datahub", r#"MissingForDatahub { field: "token_file" }"#),
            (
                "openmetadata",
                r#"MissingForReader { kind: "openmetadata", field: "token_file" }"#,
            ),
            ("cube", r#"MissingForReader { kind: "cube", field: "token_file" }"#),
            ("openapi", r#"MissingForReader { kind: "openapi", field: "token_file" }"#),
            ("foundry", "BlankTokenFile"),
        ] {
            let blank = complete(kind).replace("token_file: /run/secrets/token", "token_file: \"   \"");
            let refused = refusal(&blank);
            assert!(refused.contains(expected), "{kind}: {refused}");
        }
    }

    #[test]
    fn a_blank_foundry_token_file_beside_a_client_credentials_grant_is_refused_not_ignored() {
        let grant = "      client_credentials:\n        client_id: catalog-reader\n        \
                     client_secret_file: /run/secrets/client-secret\n        scopes: [\"api:ontologies-read\"]\n";
        let grant_only = complete("foundry").replace("    token_file: /run/secrets/token\n", "");
        let loaded = load(&format!("{grant_only}{grant}"));
        assert!(loaded.is_ok(), "{:?}", loaded.err());
        for blank in ["\"\"", "\"   \""] {
            let refused = refusal(&format!("{grant_only}{grant}    token_file: {blank}\n"));
            assert!(refused.contains("BlankTokenFile"), "{blank}: {refused}");
        }
    }

    #[test]
    fn a_relative_token_file_is_refused_on_every_reader() {
        for kind in ["datahub", "openmetadata", "cube", "openapi", "foundry"] {
            let relative = complete(kind).replace("token_file: /run/secrets/token", "token_file: secrets/token");
            let refused = refusal(&relative);
            assert!(
                refused.contains("RelativeTokenFile") && refused.contains("secrets/token"),
                "{kind}: {refused}"
            );
        }
    }
}
