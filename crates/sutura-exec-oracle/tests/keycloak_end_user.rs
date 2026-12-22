#![forbid(unsafe_code)]

//! A Keycloak subject's token as an end-user security context, against the compose-only Oracle venue.
//!
//! **Declared, not run.** The cell is `#[ignore]`d and `nix/oracle-native.just`'s `oracle-acceptance`
//! selects only the modules `acceptance::` and `oracle_provisioned::`, so no venue runs it. It needs
//! an image that accepts `identity_provider_type = OAUTH2`, which `nix/oracle-tier-tcps.sh` checks on
//! every start of the tier, and a database whose identity provider settings trust the issuer of the
//! token. No venue provisions either. Nothing proves that Keycloak, Microsoft Entra ID or OCI IAM
//! login works against Oracle.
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

    /// The corpus table is the declared user's, readable under the token's data grants, and the
    /// asker's token is a Keycloak access token whose audience and user name claim the database's
    /// identity provider settings name. The leg must answer the committed corpus rows.
    #[test]
    #[ignore = "declared, not run: needs an Oracle image that accepts the OAUTH2 identity provider type"]
    fn a_keycloak_subjects_token_is_accepted_as_an_end_user_context() {
        let endpoint = provisioned::here(Path::new(env!("CARGO_MANIFEST_DIR")), "oracle")
            .endpoint()
            .cloned()
            .expect("the tier requires an Oracle endpoint");
        let user = std::env::var("SUTURA_DEV_USER").expect("the tier sets SUTURA_DEV_USER");
        let password = std::env::var("SUTURA_DEV_PASSWORD").expect("the tier sets SUTURA_DEV_PASSWORD");
        let token = std::env::var("SUTURA_ORACLE_KEYCLOAK_TOKEN").expect("the tier sets a Keycloak access token");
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
            .expect("the database accepts the Keycloak subject's token")
            .to_rows()
            .expect("the answer decodes to rows");
        assert_eq!(answered, *case.expected());
    }
}
