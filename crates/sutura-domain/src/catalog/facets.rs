//! Discovery facets a catalog may attach to a model beyond its columns: the domains it belongs to,
//! the active data-quality incidents it carries, and the foreign keys it declares.

use crate::model::{MetadataColumnName, ModelName};
use crate::pinned::view::ScopedView;

/// The closed set of incident types a catalog reports. A type a catalog invents is [`Self::Other`]:
/// the served surface never carries a catalog-authored string for an incident.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncidentKind {
    Operational,
    Freshness,
    Volume,
    Column,
    Sql,
    DataSchema,
    Custom,
    Other,
}

impl IncidentKind {
    /// The snake-case name this type serialises as.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Operational => "operational",
            Self::Freshness => "freshness",
            Self::Volume => "volume",
            Self::Column => "column",
            Self::Sql => "sql",
            Self::DataSchema => "data_schema",
            Self::Custom => "custom",
            Self::Other => "other",
        }
    }

    /// Maps a catalog's incident type name onto the closed set; every unrecognised name is [`Self::Other`].
    #[must_use]
    pub fn from_catalog(raw: &str) -> Self {
        match raw {
            "OPERATIONAL" => Self::Operational,
            "FRESHNESS" => Self::Freshness,
            "VOLUME" => Self::Volume,
            "COLUMN" => Self::Column,
            "SQL" => Self::Sql,
            "DATA_SCHEMA" => Self::DataSchema,
            "CUSTOM" => Self::Custom,
            _ => Self::Other,
        }
    }
}

/// How many active incidents of one type a model carries. Counts only: no title, no description.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct IncidentCount {
    kind: IncidentKind,
    count: u32,
}

impl IncidentCount {
    #[must_use]
    pub const fn new(kind: IncidentKind, count: u32) -> Self {
        Self { kind, count }
    }

    #[must_use]
    pub const fn kind(self) -> IncidentKind {
        self.kind
    }

    #[must_use]
    pub const fn count(self) -> u32 {
        self.count
    }
}

/// A foreign key that resolves to a model this catalog loaded. Discovery evidence only: no join
/// type is inferred from it, and the planner never sees it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ForeignKey {
    columns: Vec<MetadataColumnName>,
    references: ModelName,
    referenced_columns: Vec<MetadataColumnName>,
}

impl ForeignKey {
    #[must_use]
    pub const fn new(
        columns: Vec<MetadataColumnName>,
        references: ModelName,
        referenced_columns: Vec<MetadataColumnName>,
    ) -> Self {
        Self {
            columns,
            references,
            referenced_columns,
        }
    }

    #[must_use]
    pub fn columns(&self) -> &[MetadataColumnName] {
        &self.columns
    }

    #[must_use]
    pub const fn references(&self) -> &ModelName {
        &self.references
    }

    #[must_use]
    pub fn referenced_columns(&self) -> &[MetadataColumnName] {
        &self.referenced_columns
    }
}

/// What a model carries as discovery facets. Serialises flat into the model it belongs to, each
/// facet omitted while empty.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct ModelFacets {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    domains: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    active_incidents: Vec<IncidentCount>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    foreign_keys: Vec<ForeignKey>,
}

impl ModelFacets {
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
    pub fn with_foreign_keys(mut self, foreign_keys: Vec<ForeignKey>) -> Self {
        self.foreign_keys = foreign_keys;
        self
    }

    /// Domain names, or the domain urn where no name resolved. Catalog prose: untrusted.
    #[must_use]
    pub fn domains(&self) -> &[String] {
        &self.domains
    }

    #[must_use]
    pub fn active_incidents(&self) -> &[IncidentCount] {
        &self.active_incidents
    }

    #[must_use]
    pub fn foreign_keys(&self) -> &[ForeignKey] {
        &self.foreign_keys
    }

    /// What `view`'s caller may be told: a foreign key into a model it may not name is left out,
    /// target and columns both, the way a lineage edge reading from one is. Nothing says it was.
    #[must_use]
    pub fn visible_in(&self, view: &ScopedView<'_>) -> Self {
        Self {
            domains: self.domains.clone(),
            active_incidents: self.active_incidents.clone(),
            foreign_keys: self
                .foreign_keys
                .iter()
                .filter(|key| view.may_name(key.references()))
                .cloned()
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unrecognised_incident_type_is_other() {
        assert_eq!(IncidentKind::from_catalog("FRESHNESS"), IncidentKind::Freshness);
        assert_eq!(IncidentKind::from_catalog("operational"), IncidentKind::Other);
        assert_eq!(
            IncidentKind::from_catalog("anything the catalog invents"),
            IncidentKind::Other
        );
    }

    #[test]
    fn an_incident_kind_names_itself_as_it_serialises() {
        for kind in [
            IncidentKind::Operational,
            IncidentKind::Freshness,
            IncidentKind::Volume,
            IncidentKind::Column,
            IncidentKind::Sql,
            IncidentKind::DataSchema,
            IncidentKind::Custom,
            IncidentKind::Other,
        ] {
            assert_eq!(serde_json::to_value(kind).expect("a kind serialises"), kind.as_str());
        }
    }
}
