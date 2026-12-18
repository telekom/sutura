#![forbid(unsafe_code)]

//! Values a settings file writes that name nothing, and the position a refusal reports.

#[cfg(test)]
mod tests {
    use sutura_config::{Environment, InvalidInboundValue, RequestPathPrefix, Settings, Sources};

    const DATAHUB: &str = "security:\n  identity: single-user\n  single_user_because: a test\n\
                           catalogs:\n  - name: catalog\n    kind: datahub\n    dir: /catalog\n    data_dir: /data\n    \
                           version: test-1\n    endpoint: https://datahub.example\n    token_file: /nowhere/token\n    \
                           metric_property: m\n";

    fn refusal(filter: &str) -> String {
        let overlay = format!("{DATAHUB}    {filter}\n");
        let sources = Sources::defaults(Environment::Development).with_overlay(overlay);
        format!("{:?}", Settings::load(&sources).expect_err("the filter is refused"))
    }

    #[test]
    fn a_domain_or_tag_urn_naming_nothing_is_refused_in_every_filter_key() {
        for (key, prefix, variant) in [
            ("domains", "urn:li:domain:", "InvalidDomainFilter"),
            ("exclude_domains", "urn:li:domain:", "InvalidDomainFilter"),
            ("tags", "urn:li:tag:", "InvalidTagFilter"),
            ("exclude_tags", "urn:li:tag:", "InvalidTagFilter"),
        ] {
            for written in [prefix.to_owned(), format!("{prefix}   ")] {
                let refused = refusal(&format!("{key}:\n      - \"{written}\""));
                assert!(
                    refused.contains(variant) && refused.contains("NoIdentifier"),
                    "{key} {written:?}: {refused}"
                );
            }
        }
    }

    #[test]
    fn an_invisible_character_in_a_domain_or_tag_urn_is_refused_in_every_filter_key() {
        for (key, prefix, variant) in [
            ("domains", "urn:li:domain:", "InvalidDomainFilter"),
            ("exclude_domains", "urn:li:domain:", "InvalidDomainFilter"),
            ("tags", "urn:li:tag:", "InvalidTagFilter"),
            ("exclude_tags", "urn:li:tag:", "InvalidTagFilter"),
        ] {
            for written in [
                format!("{prefix}\u{200B}"),
                format!("{prefix}sales\u{200B}"),
                format!("{prefix}sa\u{FEFF}les"),
                format!("{prefix}sales\u{202E}"),
                format!("{prefix}sa\u{200D}les"),
                format!("{prefix}sales\u{E0041}"),
            ] {
                let refused = refusal(&format!("{key}:\n      - \"{written}\""));
                assert!(
                    refused.contains(variant) && refused.contains("UnsafeCharacter"),
                    "{key} {written:?}: {refused}"
                );
            }
        }
    }

    #[test]
    fn a_request_path_prefix_reports_the_position_in_the_whole_value() {
        for (written, position) in [("/hub/b@d/v1/", 6), ("/hub/app/v 1/", 10), ("/a%/", 2), ("/\u{e9}/", 1)] {
            let refused = RequestPathPrefix::parse(written).expect_err("a character outside the set is refused");
            assert!(
                matches!(refused, InvalidInboundValue::NotPermitted { position: found, .. } if found == position),
                "{written}: {refused:?}"
            );
        }
    }
}
