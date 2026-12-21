//! The aggregate names every red leg it read, not only the first.

use super::run_aggregator;

#[test]
fn every_failed_leg_is_named_and_the_first_names_the_cause() {
    let (ok, text) = run_aggregator(&[
        ("CAUS_RESULT", "failure"),
        ("CAUS_REQUIRED", "true"),
        ("PGD_RESULT", "failure"),
        ("PGD_REQUIRED", "true"),
        ("QA_RESULT", "cancelled"),
    ]);
    assert!(!ok, "{text}");
    let at = |needle: &str| text.find(needle).unwrap_or_else(|| panic!("{needle} is not named in {text}"));
    let causality = at("causality must run but reported 'failure'");
    let postgres = at("postgres-linked-driver must run but reported 'failure'");
    let qa = at("QA reported 'cancelled'");
    assert!(causality < postgres && postgres < qa, "{text}");
    let naming_causality = text.lines().filter(|line| line.contains("causality")).count();
    assert_eq!(naming_causality, 1, "one leg is named once: {text}");
}
