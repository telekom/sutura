use std::sync::Arc;

use arrow_array::{ArrayRef, Int64Array, RecordBatch};
use arrow_ipc::writer::StreamWriter;
use arrow_schema::{DataType, Field, Schema};
use sutura_domain::identity::Secret;
use sutura_domain::model::SourceName;
use sutura_domain::source::SourcePosture;
use sutura_domain::warehouse::arrow::ResultBudget;

use super::{FoundryTransport, FoundryWarehouse, OntologyIdentifier, SqlRequest};

#[derive(Debug, thiserror::Error)]
#[error("the test transport is not callable")]
struct TestError;

#[derive(Debug)]
struct TestTransport;

impl FoundryTransport for TestTransport {
    type Error = TestError;

    fn execute(
        &self,
        _request: &SqlRequest,
        _token: &Secret,
        _deadline: sutura_domain::warehouse::deadline::Deadline,
    ) -> Result<Vec<u8>, Self::Error> {
        Err(TestError)
    }

    fn source_refused(&self, _error: &Self::Error) -> bool {
        false
    }

    fn deadline_exceeded(&self, _error: &Self::Error) -> bool {
        false
    }
}

#[test]
fn a_statement_without_parameters_is_left_untouched() {
    let (sql, parameters) = super::named_parameters("SELECT * FROM orders WHERE created_at = ?", &[]);
    assert_eq!(sql, "SELECT * FROM orders WHERE created_at = ?");
    assert!(parameters.is_none());
}

#[test]
fn placeholders_become_a_declared_named_mapping() {
    let date = |raw: &str| sutura_domain::calendar::Date::parse(raw).expect("a test date is a date");
    let (sql, parameters) = super::named_parameters(
        "SELECT * FROM orders WHERE created_at = ? AND status = ?",
        &[
            sutura_domain::warehouse::ParamValue::Date(date("2026-06-01")),
            sutura_domain::warehouse::ParamValue::Text(String::from("shipped")),
        ],
    );
    assert_eq!(
        sql,
        "DECLARE @p0 DATE = '1970-01-01', @p1 STRING = ''; SELECT * FROM orders WHERE created_at = @p0 AND status = @p1"
    );
    let parameters = parameters.expect("two parameters bind a mapping");
    let wire = serde_json::to_value(&parameters).expect("the mapping is serializable");
    assert_eq!(wire["type"], "namedParameterMapping");
    assert_eq!(wire["mapping"]["p0"]["type"], "date");
    assert_eq!(wire["mapping"]["p0"]["value"], "2026-06-01");
    assert_eq!(wire["mapping"]["p1"]["type"], "string");
    assert_eq!(wire["mapping"]["p1"]["value"], "shipped");
}

#[test]
fn ontology_identifier_matches_the_catalog_identifier_grammar() {
    OntologyIdentifier::parse("sales_ontology.v1").expect("a valid ontology identifier");
    for invalid in ["", "/ontology", " ontology", "a?b", "a\\b"] {
        assert!(OntologyIdentifier::parse(invalid).is_err(), "{invalid:?} must be refused");
    }
}

fn arrow_bytes() -> Vec<u8> {
    let schema = Arc::new(Schema::new(vec![Field::new("count", DataType::Int64, false)]));
    let values: ArrayRef = Arc::new(Int64Array::from(vec![7_i64]));
    let batch = RecordBatch::try_new(Arc::clone(&schema), vec![values]).expect("the test batch is rectangular");
    let mut bytes = Vec::new();
    {
        let mut writer = StreamWriter::try_new(&mut bytes, &schema).expect("the IPC writer opens");
        writer.write(&batch).expect("the IPC batch writes");
        writer.finish().expect("the IPC stream finishes");
    }
    bytes
}

fn warehouse(budget: usize) -> FoundryWarehouse<TestTransport> {
    FoundryWarehouse::new(
        SourceName::parse("warehouse").expect("the test source is a name"),
        SourcePosture::SharedServiceUser {
            declared: sutura_domain::source::SharedIdentityDeclared::of(
                sutura_domain::source::AcknowledgementReason::parse("a deployment service account").expect("reason"),
            ),
        },
        OntologyIdentifier::parse("sales_ontology").expect("the ontology is valid"),
        Secret::new("test-token"),
        TestTransport,
        ResultBudget::of_bytes(core::num::NonZeroUsize::new(budget).expect("the test budget is non-zero")),
    )
}

#[test]
fn arrow_ipc_is_decoded_through_the_domain_schema_guard() {
    let warehouse = warehouse(1024 * 1024);
    let result = warehouse
        .decode(arrow_bytes(), super::FOUNDRY_MAX_ROW_LIMIT - 1, super::boot_deadline())
        .expect("the Arrow stream is readable");
    assert_eq!(result.rows(), 1);
    assert_eq!(result.schema().fields().len(), 1);
}

#[test]
fn ipc_buffers_over_budget_are_refused_before_batch_materialisation() {
    let warehouse = warehouse(1);
    let error = warehouse
        .decode(arrow_bytes(), 1, super::boot_deadline())
        .expect_err("eight bytes exceed one");
    assert!(matches!(
        &error,
        super::FoundryError::Arrow {
            cause: arrow_schema::ArrowError::MemoryError(_)
        }
    ));
    assert!(sutura_domain::warehouse::Warehouse::result_did_not_fit(&warehouse, &error));
}
