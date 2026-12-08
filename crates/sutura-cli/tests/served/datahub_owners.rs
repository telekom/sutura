#[cfg(test)]
mod tests {
    use sutura_catalog_datahub::test_support::FakeServer;

    use crate::harness::{TOKEN, start_configured, v1};

    use crate::datahub::tests::{DataDir, owner_profile, pages_with_ownership, settings};

    #[test]
    fn datahub_owner_settings_bound_fetches_and_count_withheld_users() {
        for (policy, configured_policy, withheld, profile_count) in [
            ("default", None, 0, 0),
            ("full", Some("full"), 0, 4),
            ("groups", Some("groups"), 2, 2),
            ("off", Some("off"), 0, 0),
        ] {
            let case = match policy {
                "default" => "datahub-owners-default",
                "full" => "datahub-owners-full",
                "groups" => "datahub-owners-groups",
                _ => "datahub-owners-off",
            };
            let data = DataDir::prepared(case);
            let answers_for_load = || {
                let mut answers = match policy {
                    "default" => pages_with_ownership(&serde_json::json!([
                        {"owner":"urn:li:dataset:opaque","type":"DATAOWNER"}
                    ])),
                    "groups" => pages_with_ownership(&serde_json::json!([
                        {"owner":"urn:li:corpuser:first","type":"DATAOWNER"},
                        {"owner":"urn:li:corpuser:second","type":"STEWARD"},
                        {"owner":"urn:li:corpGroup:billing","type":"STEWARD"}
                    ])),
                    _ => pages_with_ownership(&serde_json::json!([
                        {"owner":"urn:li:corpGroup:billing","type":"DATAOWNER"},
                        {"owner":"urn:li:corpuser:team/billing@example.com","type":"STEWARD"},
                        {"owner":"urn:li:corpuser:user@example.com","type":"TECHNICAL_OWNER"}
                    ])),
                };
                if policy == "full" {
                    answers.insert(
                        1,
                        owner_profile("corpuser", "urn:li:corpuser:team/billing@example.com", "Billing team"),
                    );
                    answers.insert(2, owner_profile("corpGroup", "urn:li:corpGroup:billing", "Billing group"));
                } else if policy == "groups" {
                    answers.insert(1, owner_profile("corpGroup", "urn:li:corpGroup:billing", "Billing group"));
                }
                answers
            };
            // The composition root loads the catalog twice. Repeat the complete page/profile sequence.
            let mut answers = answers_for_load();
            answers.extend(answers_for_load());
            let server = FakeServer::start(answers);
            let owners_setting = configured_policy.map_or_else(String::new, |value| format!("    owners: {value}\n"));
            let yaml = settings(&server, &data).replace(
                "    metric_property:",
                &format!("    metadata_only: true\n{owners_setting}    metric_property:"),
            );
            let yaml = yaml.split("sources:\n").next().expect("catalog settings are present");
            let deployment = start_configured(case, yaml);
            let status = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG_STATUS), Some(TOKEN));
            assert_eq!(status.status, 200, "{}", status.body);
            let body = status.json();
            assert_eq!(
                body["counts"]["owner_withheld"].as_u64().unwrap_or_default(),
                withheld,
                "{body}"
            );
            let requests = server.finish();
            let dataset_requests = requests
                .iter()
                .filter(|request| request.request_line().starts_with("GET /openapi/v3/entity/dataset?"))
                .collect::<Vec<_>>();
            assert_eq!(dataset_requests.len(), 2, "two catalog loads: {requests:?}");
            assert!(
                dataset_requests
                    .iter()
                    .all(|request| { request.request_line().contains("aspects=ownership") == (policy != "off") })
            );
            let profiles = requests
                .iter()
                .filter(|request| request.request_line().starts_with("POST /openapi/v3/entity/"))
                .collect::<Vec<_>>();
            assert_eq!(profiles.len(), profile_count, "{requests:?}");
            if policy == "groups" {
                assert!(profiles.iter().all(|request| {
                    request
                        .request_line()
                        .starts_with("POST /openapi/v3/entity/corpGroup/batchGet ")
                        && request.body().contains("urn:li:corpGroup:billing")
                        && !request.body().contains("corpUserInfo")
                }));
            }
            let listing = deployment.get(&v1(sutura_http::constants::base_paths::CATALOG), Some(TOKEN));
            assert_eq!(listing.status, 200, "{}", listing.body);
            match policy {
                "default" => assert!(!listing.body.contains("opaque"), "{}", listing.body),
                "full" => {
                    assert!(
                        listing.body.contains("team/billing@example.com (Billing team) (STEWARD)"),
                        "{}",
                        listing.body
                    );
                    assert!(
                        listing.body.contains("billing (Billing group) (DATAOWNER)"),
                        "{}",
                        listing.body
                    );
                    assert!(
                        listing.body.contains("user@example.com (TECHNICAL_OWNER)"),
                        "{}",
                        listing.body
                    );
                }
                "groups" => {
                    assert!(listing.body.contains("billing (Billing group) (STEWARD)"), "{}", listing.body);
                    assert!(!listing.body.contains("first (DATAOWNER)"), "{}", listing.body);
                    assert!(!listing.body.contains("second (STEWARD)"), "{}", listing.body);
                }
                _ => {
                    assert!(
                        !listing.body.contains("urn:li:corpuser:team/billing@example.com"),
                        "{}",
                        listing.body
                    );
                    assert!(!listing.body.contains("urn:li:corpGroup:billing"), "{}", listing.body);
                }
            }
            drop(deployment);
        }
    }
}
