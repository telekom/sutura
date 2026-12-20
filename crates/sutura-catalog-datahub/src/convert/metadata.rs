//! Conversion of source-less dataset display metadata.

use std::collections::BTreeMap;

use sutura_domain::catalog::Description;
use sutura_domain::model::{MetadataColumn, MetadataColumnName, MetadataName, ModelName, ModelTable, TableName};

use crate::document;
use crate::{DataHubError, ElementPath, Skip, SkipReason};

pub(super) fn convert_metadata_table(
    name: &ModelName,
    subject: &str,
    dataset: &document::DatasetAspect,
    strict: bool,
    skips: &mut Vec<Skip>,
) -> Result<Option<ModelTable>, DataHubError> {
    // The model is deliberately unbound. Retain the exact source name for browsing, while the
    // safe alias exists only for APIs whose shape still asks for a table leaf.
    let alias = TableName::parse(name.as_str()).map_err(|cause| DataHubError::Identifier {
        kind: "table name",
        value: name.to_string(),
        on: "a metadata-only dataset".to_owned(),
        cause,
    })?;
    let dataset_name = match MetadataName::parse(dataset.table()) {
        Ok(dataset_name) => dataset_name,
        Err(cause) => {
            if strict {
                return Err(DataHubError::MetadataName {
                    on: subject.to_owned(),
                    cause,
                });
            }
            skips.push(Skip::dataset(subject.to_owned(), dataset, None, SkipReason::InvalidTablePath));
            return Ok(None);
        }
    };
    // Decode only after the source decision. Keep sourceful field identifiers exactly as the
    // catalog supplied them; for discovery, decode display paths while keeping annotations
    // attached to the original raw key.
    let decoded: Vec<_> = dataset
        .columns()
        .iter()
        .map(|raw| {
            let display = crate::avro_field_path::decode(raw).unwrap_or_else(|_| raw.clone());
            (raw, display)
        })
        .collect();
    let mut decoded_counts = BTreeMap::<String, usize>::new();
    for (_, display) in &decoded {
        *decoded_counts.entry(display.clone()).or_default() += 1;
    }
    let displayed: Vec<_> = decoded
        .into_iter()
        .map(|(raw, display)| {
            let display = if decoded_counts.get(&display).copied().unwrap_or_default() > 1 && crate::avro_field_path::is_key(raw)
            {
                format!("key.{display}")
            } else {
                display
            };
            (raw, display)
        })
        .collect();
    let mut counts = BTreeMap::<String, usize>::new();
    for (_, display) in &displayed {
        *counts.entry(display.clone()).or_default() += 1;
    }
    let mut metadata_columns = Vec::with_capacity(displayed.len());
    for (raw, display) in displayed {
        let display = if counts.get(&display).copied().unwrap_or_default() > 1 {
            raw.as_str()
        } else {
            display.as_str()
        };
        let field_name = match MetadataColumnName::parse(display) {
            Ok(name) => name,
            Err(cause) if strict => {
                return Err(DataHubError::MetadataName {
                    on: subject.to_owned(),
                    cause,
                });
            }
            Err(_cause) => {
                skips.push(Skip::dataset(
                    subject.to_owned(),
                    dataset,
                    Some(ElementPath::new(raw.clone())),
                    SkipReason::InvalidColumn { column: raw.clone() },
                ));
                continue;
            }
        };
        let field_metadata = dataset.column_metadata(raw);
        let description = field_metadata
            .and_then(document::ColumnMetadata::description)
            .and_then(|text| {
                Description::parse(super::prose::fold_line_endings(text)).map_or_else(
                    |_| {
                        skips.push(Skip::dataset(
                            format!("{subject}.{raw}"),
                            dataset,
                            Some(ElementPath::new(raw.clone())),
                            SkipReason::InvalidColumnDescription {
                                column: ElementPath::new(raw.clone()),
                            },
                        ));
                        None
                    },
                    |description| Some(description.as_str().to_owned()),
                )
            });
        let tags = field_metadata
            .into_iter()
            .flat_map(|metadata| metadata.tags().iter().cloned())
            .collect();
        let terms = field_metadata.map_or_else(Vec::new, |metadata| metadata.terms().to_vec());
        metadata_columns.push(
            MetadataColumn::new(field_name, description, tags)
                .with_data_type(
                    field_metadata
                        .and_then(document::ColumnMetadata::data_type)
                        .map(str::to_owned),
                )
                .with_terms(terms)
                .with_nullable(field_metadata.and_then(document::ColumnMetadata::nullable))
                .with_primary_key(dataset.primary_key().contains(raw)),
        );
    }
    Ok(Some(ModelTable::MetadataOnly {
        name: alias,
        dataset_name,
        metadata_columns,
    }))
}
