//! Conversion of a dataset's discovery facets: domains, incident counts and foreign keys.

use std::collections::{BTreeMap, BTreeSet};

use sutura_domain::catalog::{ForeignKey, Model, ModelFacets};
use sutura_domain::model::{MetadataColumnName, ModelName};

use crate::document::{DatasetAspect, ForeignKeyAspect, Snapshot};
use crate::{AspectReader, DataHubCatalog, avro_field_path};

/// The facets a dataset carries on its own: nothing here needs another dataset to resolve.
pub(super) fn model_facets(dataset: &DatasetAspect) -> ModelFacets {
    ModelFacets::default()
        .with_domains(dataset.facets().domains().to_vec())
        .with_active_incidents(dataset.facets().active_incidents().to_vec())
}

/// Attaches each metadata-only model's foreign keys that resolve to another loaded model. A key
/// naming a dataset that did not become a model, a column the referenced dataset does not have, or
/// a column name that is not a displayable path is dropped: there is nothing to point at.
pub(crate) fn attach_foreign_keys<R>(catalog: &DataHubCatalog<R>, models: Vec<Model>, snapshot: &Snapshot) -> Vec<Model>
where
    R: AspectReader,
{
    let by_name: BTreeMap<ModelName, &DatasetAspect> = snapshot
        .datasets()
        .iter()
        .filter(|dataset| !dataset.facets().foreign_keys().is_empty())
        .filter_map(|dataset| Some((catalog.candidate_model_name(dataset)?, dataset)))
        .collect();
    if by_name.is_empty() {
        return models;
    }
    let kept: BTreeSet<&ModelName> = models.iter().map(Model::name).collect();
    let loaded: Loaded<'_> = snapshot
        .datasets()
        .iter()
        .filter_map(|dataset| Some((dataset.urn().as_str(), (catalog.candidate_model_name(dataset)?, dataset))))
        .filter(|(_, (name, _))| kept.contains(name))
        .collect();
    models
        .into_iter()
        .map(|model| {
            let Some(dataset) = by_name.get(model.name()).filter(|_| model.metadata_name().is_some()) else {
                return model;
            };
            let keys = dataset
                .facets()
                .foreign_keys()
                .iter()
                .filter_map(|key| resolve(key, &loaded))
                .collect();
            let facets = model.facets().clone().with_foreign_keys(keys);
            model.with_facets(facets)
        })
        .collect()
}

type Loaded<'a> = BTreeMap<&'a str, (ModelName, &'a DatasetAspect)>;

fn resolve(key: &ForeignKeyAspect, loaded: &Loaded<'_>) -> Option<ForeignKey> {
    let (references, target) = loaded.get(key.target().as_str())?;
    if key.columns().is_empty()
        || key.columns().len() != key.target_columns().len()
        || !key.target_columns().iter().all(|column| target.columns().contains(column))
    {
        return None;
    }
    Some(ForeignKey::new(
        display_columns(key.columns())?,
        references.clone(),
        display_columns(key.target_columns())?,
    ))
}

fn display_columns(raw: &[String]) -> Option<Vec<MetadataColumnName>> {
    raw.iter()
        .map(|path| MetadataColumnName::parse(avro_field_path::decode(path).unwrap_or_else(|_| path.clone())).ok())
        .collect()
}
