fn problems() -> Vec<String> {
    let root = crate::repo::root().expect("repository root");
    super::problems(&root)
}

#[test]
fn supplemental_plan_result_uses_classify() {
    let found = problems();
    assert!(!found.iter().any(|line| line.contains("PLAN_RESULT")), "{found:?}");
}

#[test]
fn supplemental_bigquery_requirement_uses_classify() {
    let found = problems();
    assert!(!found.iter().any(|line| line.contains("BQ_REQUIRED")), "{found:?}");
}

#[test]
fn supplemental_datahub_requirement_uses_classify() {
    let found = problems();
    assert!(!found.iter().any(|line| line.contains("DATAHUB_REQUIRED")), "{found:?}");
}
