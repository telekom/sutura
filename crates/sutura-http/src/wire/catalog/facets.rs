//! The discovery facets of one model on the wire: domains, incident counts and foreign keys.

use sutura_domain::catalog::{ForeignKey, IncidentCount, ModelFacets};

/// Flattened into [`super::DiscoveryModelBody`]; each facet is omitted while empty.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub(super) struct FacetsBody {
    /// Domain names, or the domain urn where no name resolved. Catalog prose, so withheld unless quoted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    domains: Vec<String>,
    /// Active incidents by type. Counts only: no incident title or description is ever carried.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    active_incidents: Vec<IncidentCountBody>,
    /// Foreign keys that resolve to another loaded model. Discovery evidence, not a join definition.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    foreign_keys: Vec<ForeignKeyBody>,
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub(super) struct IncidentCountBody {
    kind: &'static str,
    count: u32,
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub(super) struct ForeignKeyBody {
    columns: Vec<String>,
    references: String,
    referenced_columns: Vec<String>,
}

impl FacetsBody {
    pub(super) fn of(facets: &ModelFacets, quoted: bool) -> Self {
        Self {
            domains: if quoted { facets.domains().to_vec() } else { Vec::new() },
            active_incidents: facets.active_incidents().iter().map(IncidentCountBody::from).collect(),
            foreign_keys: facets.foreign_keys().iter().map(ForeignKeyBody::from).collect(),
        }
    }
}

impl From<&IncidentCount> for IncidentCountBody {
    fn from(incident: &IncidentCount) -> Self {
        Self {
            kind: incident.kind().as_str(),
            count: incident.count(),
        }
    }
}

impl From<&ForeignKey> for ForeignKeyBody {
    fn from(key: &ForeignKey) -> Self {
        Self {
            columns: key.columns().iter().map(ToString::to_string).collect(),
            references: key.references().to_string(),
            referenced_columns: key.referenced_columns().iter().map(ToString::to_string).collect(),
        }
    }
}
