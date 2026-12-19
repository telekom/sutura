//! Two spellings of one physical column may not declare different text policies.

use std::collections::BTreeMap;

use crate::catalog::{Column, Definitions, Description, Model, TextPolicy};
use crate::model::{ColumnName, ModelName, QualifiedTable, SourceName};
use crate::pinned::NotValidated;
use crate::warehouse::schema::{PinnedSchemas, TypeDialect};

fn spelled(name: &str, table: &str, column: &str, policy: TextPolicy) -> Model {
    Model::new(
        ModelName::parse(name).expect("a test model is a model"),
        data(),
        QualifiedTable::parse(table).expect("a test table is a table"),
        vec![
            Column::from_metadata(
                ColumnName::parse(column).expect("a test column is a column"),
                Some("TEXT"),
                None,
                None,
            )
            .expect("a declared column")
            .with_text_policy(policy),
        ],
        Description::default(),
    )
}

fn data() -> SourceName {
    SourceName::parse("data").expect("a test source is a source")
}

fn definitions(models: Vec<Model>) -> Definitions {
    Definitions::assemble(models, vec![], vec![]).expect("a test bundle holds together")
}

fn pin(models: Vec<Model>) -> Result<PinnedSchemas, NotValidated> {
    PinnedSchemas::pin(&definitions(models), &BTreeMap::from([(data(), TypeDialect::Postgres)]))
}

#[test]
fn differently_spelled_aliases_of_one_physical_column_may_not_carry_different_text_policies() {
    let bounded: TextPolicy = serde_json::from_value(serde_json::json!({"max_text_bytes": 128})).expect("a bounded policy");
    for (table, column) in [
        ("public.events", "body"),
        ("EVENTS", "BODY"),
        ("Public.Events", "Body"),
        ("db.public.events", "body"),
    ] {
        let refused = pin(vec![
            spelled("events_a", "events", "body", bounded.clone()),
            spelled("events_b", table, column, TextPolicy::empty()),
        ]);
        assert!(matches!(refused, Err(NotValidated::TextPolicy { .. })), "{table}.{column}");
    }
    pin(vec![
        spelled("events_a", "one.events", "body", bounded),
        spelled("events_b", "two.events", "body", TextPolicy::empty()),
        spelled("events_c", "one.events", "title", TextPolicy::empty()),
    ])
    .expect("different datasets and different columns do not contradict");
}
