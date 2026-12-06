#[test]
fn every_planned_shape_answers_at_the_bigquery_engine() {
    let model = super::super::qualified_corpus_fixture();
    let expected =
        sutura_domain::model::QualifiedTable::parse("analytics.sales.daily_usage").expect("a qualified fixture path");
    super::super::fixture_table_with(model.table(), |actual| assert_eq!(actual, Ok(expected)));
    super::runs_native_statement_corpus::<Warehouse>(super::super::bigquery::DIALECT);
}
