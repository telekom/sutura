#![forbid(unsafe_code)]

//! A Keycloak subject's token as an end-user security context, against the compose-only Oracle venue.
//!
//! **Declared, not run.** The cell is `#[ignore]`d, and neither `oracle-acceptance` filter
//! (`nix/oracle-native.just`, `flake.nix`) selects the module `keycloak_end_user`. No venue
//! configures an identity provider for an issuer, and none mints the token that the cell reads from
//! `SUTURA_ORACLE_KEYCLOAK_TOKEN` (#2317). The 23.26.4 image accepts `identity_provider_type =
//! OAUTH2` (`nix/oracle-tier-tcps.sh` checks it on every start of the tier). That shows only that
//! the parameter takes the value.
//!
//! The cell loads no data. Data grants add to the declared user's own privileges, so a green run
//! would show only that the database did not refuse the token. A sibling cell that shows a token of
//! a foreign issuer refused is not written. No run verifies Keycloak, Microsoft Entra ID or OCI IAM
//! login against Oracle.
//!
//! `docs/integrations/data-systems/oracle.md` says when the cell is closed.

#[cfg(test)]
mod keycloak_end_user {
    use std::path::Path;
    use std::time::Duration;

    use sutura_conformance::corpus;
    use sutura_dev::provisioned;
    use sutura_domain::identity::{Presented, Secret};
    use sutura_domain::plan::Executable;
    use sutura_domain::warehouse::{ResultBudget, Warehouse as _};
    use sutura_exec_oracle::{Channel, Dial, OracleWarehouse};

    /// The corpus table is already loaded in the declared user's schema. The asker's token is a
    /// Keycloak access token. The leg must answer the committed corpus rows.
    #[test]
    #[ignore = "declared, not run: no venue configures an issuer or mints the token (#2317)"]
    fn a_keycloak_subjects_token_is_not_refused_as_an_end_user_context() {
        let endpoint = provisioned::here(Path::new(env!("CARGO_MANIFEST_DIR")), "oracle")
            .endpoint()
            .cloned()
            .expect("the tier requires an Oracle endpoint");
        let user = std::env::var("SUTURA_DEV_USER").expect("the tier sets SUTURA_DEV_USER");
        let password = std::env::var("SUTURA_DEV_PASSWORD").expect("the tier sets SUTURA_DEV_PASSWORD");
        let token = std::env::var("SUTURA_ORACLE_KEYCLOAK_TOKEN")
            .expect("SUTURA_ORACLE_KEYCLOAK_TOKEN is set; no venue mints it yet (#2317)");
        let anchors =
            std::fs::read_to_string(std::env::var("SUTURA_ORACLE_TIER_CA").expect("the tier sets SUTURA_ORACLE_TIER_CA"))
                .expect("the tier's certificate authority is readable");
        let dial = Dial::new(
            endpoint.host(),
            endpoint.port(),
            "FREEPDB1",
            Channel::Verified { anchors_pem: &anchors },
        )
        .within(Duration::from_secs(30));
        let budget = ResultBudget::of_bytes(core::num::NonZeroUsize::new(1024 * 1024).expect("a mebibyte is positive"));
        let warehouse = OracleWarehouse::attaching(corpus::source(), dial, &user, &password, budget)
            .expect("the database offers end-user security contexts");
        let case = corpus::leg_case();
        let presented = Presented::SubjectToken {
            material: Secret::new(token),
        };
        let answered = warehouse
            .execute(Executable::Leg(case.leg()), &presented, corpus::deadline())
            .expect("the database did not refuse the Keycloak subject's token")
            .to_rows()
            .expect("the answer decodes to rows");
        assert_eq!(answered, *case.expected());
    }
}
