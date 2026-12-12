//! The discovery facets of one model on the wire: domains, incident counts and foreign keys.

use std::fmt::Write as _;

use sutura_domain::catalog::ModelFacets;

use super::push_prose;

/// Flattened into [`super::ModelContent`]; each facet is omitted while empty.
#[derive(Debug, Default, serde::Serialize)]
pub(super) struct FacetsContent {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    domains: Vec<String>,
    /// Counts only: no incident title or description is ever carried.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    active_incidents: Vec<IncidentCountContent>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    foreign_keys: Vec<ForeignKeyContent>,
}

#[derive(Debug, serde::Serialize)]
pub(super) struct IncidentCountContent {
    kind: &'static str,
    count: u32,
}

#[derive(Debug, serde::Serialize)]
pub(super) struct ForeignKeyContent {
    columns: Vec<String>,
    references: String,
    referenced_columns: Vec<String>,
}

impl FacetsContent {
    /// `quoted` is whether catalog prose is carried; domain names are prose, counts and references are not.
    pub(super) fn of(facets: &ModelFacets, quoted: bool) -> Self {
        Self {
            domains: if quoted { facets.domains().to_vec() } else { Vec::new() },
            active_incidents: facets
                .active_incidents()
                .iter()
                .map(|incident| IncidentCountContent {
                    kind: incident.kind().as_str(),
                    count: incident.count(),
                })
                .collect(),
            foreign_keys: facets
                .foreign_keys()
                .iter()
                .map(|key| ForeignKeyContent {
                    columns: key.columns().iter().map(ToString::to_string).collect(),
                    references: key.references().to_string(),
                    referenced_columns: key.referenced_columns().iter().map(ToString::to_string).collect(),
                })
                .collect(),
        }
    }

    pub(super) fn render(&self, out: &mut String) {
        if !self.domains.is_empty() {
            push_prose(out, &self.domains.join(", "), "domains (untrusted catalog prose):");
        }
        for incident in &self.active_incidents {
            let _written = write!(out, "\n  active incidents: {} {}", incident.count, incident.kind);
        }
        for key in &self.foreign_keys {
            let _written = write!(
                out,
                "\n  foreign key ({:?}) -> {} ({:?})",
                key.columns, key.references, key.referenced_columns
            );
        }
    }
}
