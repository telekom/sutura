use std::collections::BTreeMap;

use sutura_domain::catalog::DatasetFacets;

/// What a dataset's catalog says beyond its columns, as [`DatasetFacets`] serializes it.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub(super) struct FacetsBody {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    subtypes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    view: Option<ViewBody>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    custom_properties: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "is_zero")]
    custom_properties_omitted: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    containers: Vec<ContainerBody>,
}

/// A view's language, materialization and, where the deployment serves it, its definition.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub(super) struct ViewBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    materialized: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    definition: Option<ViewDefinitionBody>,
}

/// The definition text. A cut one ends in a marker and states how many bytes it omitted.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub(super) struct ViewDefinitionBody {
    text: String,
    #[serde(skip_serializing_if = "is_zero")]
    omitted_bytes: usize,
}

/// One container a dataset sits in; `name` is the urn when the catalog could not name it.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub(super) struct ContainerBody {
    urn: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

impl FacetsBody {
    pub(super) fn of(facets: &DatasetFacets, quoted: bool) -> Self {
        let shown = if quoted { facets.clone() } else { facets.without_prose() };
        Self {
            subtypes: shown.subtypes().to_vec(),
            view: shown.view().map(|view| ViewBody {
                language: view.language().map(str::to_owned),
                materialized: view.materialized(),
                definition: view.definition().map(|definition| ViewDefinitionBody {
                    text: definition.text().to_owned(),
                    omitted_bytes: definition.omitted_bytes(),
                }),
            }),
            custom_properties: shown.custom_properties().clone(),
            custom_properties_omitted: shown.custom_properties_omitted(),
            containers: shown
                .containers()
                .iter()
                .map(|container| ContainerBody {
                    urn: container.urn().to_owned(),
                    name: container.name().to_owned(),
                    description: container.description().map(str::to_owned),
                })
                .collect(),
        }
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "signature is fixed by serde's skip_serializing_if contract"
)]
const fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[cfg(test)]
mod tests;
