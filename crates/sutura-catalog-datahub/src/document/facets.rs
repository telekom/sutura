//! What a dataset says about itself beyond its columns and prose: its domains, its active
//! incidents and the foreign keys its schema declares.

use serde::Deserialize;
use sutura_domain::catalog::IncidentCount;

use super::DatasetUrn;

/// A foreign key as `schemaMetadata.foreignKeys[]` declares it: columns of this dataset, the
/// dataset they reference and its columns. Resolved to a model only where that dataset is loaded.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForeignKeyAspect {
    columns: Vec<String>,
    target: DatasetUrn,
    target_columns: Vec<String>,
}

impl ForeignKeyAspect {
    #[must_use]
    pub const fn new(columns: Vec<String>, target: DatasetUrn, target_columns: Vec<String>) -> Self {
        Self {
            columns,
            target,
            target_columns,
        }
    }

    #[must_use]
    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    #[must_use]
    pub const fn target(&self) -> &DatasetUrn {
        &self.target
    }

    #[must_use]
    pub fn target_columns(&self) -> &[String] {
        &self.target_columns
    }
}

/// The additive discovery facets of one dataset. Every field defaults, so a recorded document that
/// predates a facet still deserialises.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatasetFacets {
    #[serde(default)]
    domains: Vec<String>,
    #[serde(default)]
    active_incidents: Vec<IncidentCount>,
    #[serde(default)]
    foreign_keys: Vec<ForeignKeyAspect>,
}

impl DatasetFacets {
    #[must_use]
    pub fn with_domains(mut self, domains: Vec<String>) -> Self {
        self.domains = domains;
        self
    }

    #[must_use]
    pub fn with_active_incidents(mut self, active_incidents: Vec<IncidentCount>) -> Self {
        self.active_incidents = active_incidents;
        self
    }

    #[must_use]
    pub fn with_foreign_keys(mut self, foreign_keys: Vec<ForeignKeyAspect>) -> Self {
        self.foreign_keys = foreign_keys;
        self
    }

    /// Domain names, the domain urn where no name resolved.
    #[must_use]
    pub fn domains(&self) -> &[String] {
        &self.domains
    }

    #[must_use]
    pub fn active_incidents(&self) -> &[IncidentCount] {
        &self.active_incidents
    }

    #[must_use]
    pub fn foreign_keys(&self) -> &[ForeignKeyAspect] {
        &self.foreign_keys
    }
}
