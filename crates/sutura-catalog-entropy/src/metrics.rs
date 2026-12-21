use std::collections::BTreeMap;

use serde::Deserialize;
use sutura_domain::catalog::metric_document::decode;
use sutura_domain::catalog::{Audience, Description, Metric, MetricIdentity};
use sutura_domain::model::{ColumnName, IdentifierDialect, MetricName, ModelName};

use crate::catalog::CatalogError;
use crate::document::Contract;
use crate::report::{Report, SkipReason};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: MetricName,
    definition: serde_json::Value,
}

/// The certified metrics a contract declares, each under every check the decoder holds it to. A metric
/// that is malformed, names a model outside the contract or is refused by the decoder is skipped and
/// counted against `contract_id`; the contract's other metrics stay. A property that is repeated or not
/// a list names no metric safely, so it yields none.
pub(crate) fn certified(
    contract: &Contract,
    contract_id: &str,
    property: &str,
    audience: &Audience,
    models: &BTreeMap<String, IdentifierDialect>,
    report: &mut Report,
) -> Vec<Metric> {
    let mut properties = contract
        .custom_properties()
        .iter()
        .filter(|entry| entry.property() == property);
    let Some(value) = properties.next() else {
        return Vec::new();
    };
    if properties.next().is_some() {
        report.skip(SkipReason::InvalidMetric, contract_id, None);
        return Vec::new();
    }
    let Some(listed) = value.value().as_array() else {
        report.skip(SkipReason::InvalidMetric, contract_id, None);
        return Vec::new();
    };
    let mut metrics = Vec::with_capacity(listed.len());
    for raw in listed {
        let Ok(entry) = Entry::deserialize(raw) else {
            report.skip(SkipReason::InvalidMetric, contract_id, None);
            continue;
        };
        let name = entry.name.as_str().to_owned();
        match from_definition(entry.name, &entry.definition, audience, models) {
            Ok(metric) => metrics.push(metric),
            Err(CatalogError::MetricModel) => report.skip(SkipReason::MetricModel, contract_id, Some(&name)),
            Err(_cause) => report.skip(SkipReason::InvalidMetric, contract_id, Some(&name)),
        }
    }
    metrics
}

/// The metric names a contract declares, whether or not their definitions decode: a name the contract
/// writes is its own even when the metric is not served.
pub(crate) fn declared_names<'a>(contract: &'a Contract, property: &'a str) -> impl Iterator<Item = MetricName> + 'a {
    contract
        .custom_properties()
        .iter()
        .filter(move |entry| entry.property() == property)
        .filter_map(|entry| entry.value().as_array())
        .flatten()
        .filter_map(|raw| raw.get("name")?.as_str())
        .filter_map(|name| MetricName::parse(name).ok())
}

/// A certified metric from its definition document, under every check a contract-authored one gets.
pub(crate) fn from_definition(
    identity: impl Into<MetricIdentity>,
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
        identity,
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
