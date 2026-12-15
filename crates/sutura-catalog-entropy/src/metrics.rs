use std::collections::BTreeMap;

use serde::Deserialize;
use sutura_domain::catalog::metric_document::decode;
use sutura_domain::catalog::{Audience, Description, Metric};
use sutura_domain::model::{ColumnName, IdentifierDialect, MetricName, ModelName};

use crate::catalog::CatalogError;
use crate::document::Contract;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: MetricName,
    definition: serde_json::Value,
}

pub(crate) fn certified(
    contract: &Contract,
    property: &str,
    audience: &Audience,
    models: &BTreeMap<String, IdentifierDialect>,
) -> Result<Vec<Metric>, CatalogError> {
    let mut properties = contract
        .custom_properties()
        .iter()
        .filter(|entry| entry.property() == property);
    let Some(value) = properties.next() else {
        return Ok(Vec::new());
    };
    if properties.next().is_some() {
        return Err(CatalogError::MetricDocument);
    }
    let entries: Vec<Entry> = serde_json::from_value(value.value().clone()).map_err(|_cause| CatalogError::MetricDocument)?;
    entries
        .into_iter()
        .map(|entry| from_definition(entry.name, &entry.definition, audience, models))
        .collect()
}

/// A certified metric from its definition document, under every check a contract-authored one gets.
pub(crate) fn from_definition(
    name: MetricName,
    definition: &serde_json::Value,
    audience: &Audience,
    models: &BTreeMap<String, IdentifierDialect>,
) -> Result<Metric, CatalogError> {
    let model = definition
        .get("model")
        .and_then(serde_json::Value::as_str)
        .ok_or(CatalogError::MetricDocument)?;
    let dialect = models.get(model).copied().ok_or(CatalogError::MetricModel)?;
    let content = serde_json::to_string(definition).map_err(|_cause| CatalogError::MetricDocument)?;
    let content = decode(&content, dialect, models, &BTreeMap::new()).map_err(|_cause| CatalogError::MetricDocument)?;
    let time_column =
        ColumnName::parse_for_dialect(content.time_column(), dialect).map_err(|_cause| CatalogError::MetricDocument)?;
    let dimensions = content
        .dimensions()
        .iter()
        .cloned()
        .map(|dimension| dimension.into_domain().map_err(|_cause| CatalogError::MetricDocument))
        .collect::<Result<Vec<_>, _>>()?;
    Metric::new(
        name,
        ModelName::parse(content.model()).map_err(|_cause| CatalogError::MetricDocument)?,
        content.measure().clone(),
        content.required_filters().to_vec(),
        time_column,
        content.grains().iter().copied().collect(),
        dimensions,
        content
            .anchor()
            .cloned()
            .map(sutura_domain::catalog::metric_document::SuturaAnchor::into_domain),
        Description::parse(content.description()).map_err(|_cause| CatalogError::MetricDocument)?,
        audience.clone(),
    )
    .map_err(CatalogError::Definitions)
}
