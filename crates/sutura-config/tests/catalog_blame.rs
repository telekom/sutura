#![forbid(unsafe_code)]

//! A refusal about one catalog names that catalog, not the first one declared.

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use sutura_config::{Environment, Settings, Sources};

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

    /// One rdbms catalog named `name`, reading its prose from each catalog in `descriptions_from`.
    fn rdbms(name: &str, descriptions_from: &[&str]) -> String {
        let mut entry = format!(
            "  - name: {name}
    kind: rdbms
    version: dict-1
    environment: prod
    source_alias: warehouse
    connection:
      host: 127.0.0.1
      port: 5432
      database: dictionary
      user: reader
      password_file: /run/secrets/dictionary
      transport_mode: plaintext
"
        );
        if !descriptions_from.is_empty() {
            let references: Vec<String> = descriptions_from
                .iter()
                .map(|catalog| format!("{{catalog: {catalog}}}"))
                .collect();
            writeln!(entry, "    descriptions_from: [{}]", references.join(", ")).expect("a string takes a write");
        }
        entry
    }

    fn refused(entries: &[String]) -> String {
        let overlay = format!("{HEAD}{}", entries.concat());
        let refused = Settings::load(&Sources::defaults(Environment::Development).with_overlay(overlay))
            .expect_err("the declaration is refused");
        format!("{:?}", refused.reason())
    }

    #[test]
    fn a_description_reference_to_nothing_blames_the_catalog_that_wrote_it() {
        let refused = refused(&[rdbms("plain", &[]), rdbms("writer", &["missing"])]);
        assert!(
            refused.contains("SourceName(\"writer\")") && !refused.contains("plain"),
            "{refused}"
        );
    }

    #[test]
    fn a_nested_bad_reference_blames_the_catalog_that_holds_it_not_the_one_that_started_the_walk() {
        let refused = refused(&[rdbms("start", &["middle"]), rdbms("middle", &["missing"])]);
        assert!(
            refused.contains("SourceName(\"middle\")") && !refused.contains("start"),
            "{refused}"
        );
    }

    #[test]
    fn a_reference_cycle_blames_the_catalog_that_closes_it() {
        let refused = refused(&[rdbms("plain", &[]), rdbms("one", &["two"]), rdbms("two", &["one"])]);
        assert!(refused.contains("SourceName(\"two\")"), "{refused}");
        assert!(
            !refused.contains("plain") && !refused.contains("SourceName(\"one\")"),
            "{refused}"
        );
    }
}
