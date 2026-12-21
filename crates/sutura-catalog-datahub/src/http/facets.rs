//! Reading a dataset's key flags, domains, incident counts and foreign keys off its entity document.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use sutura_domain::catalog::{IncidentCount, IncidentKind};

use super::harvest::is_shown;
use super::{Budget, HttpAspectReader, OwnerProfileAspect, owner_profiles};
use crate::document::{DatasetAspect, DatasetFacets, DatasetUrn, ForeignKeyAspect};

const DOMAIN_PREFIX: &str = "urn:li:domain:";

/// Which optional facets the reader requests and serves. Both default on.
#[derive(Debug, Clone, Copy)]
pub(super) struct Switches {
    pub(super) domains: bool,
    pub(super) incidents: bool,
}

impl Switches {
    pub(super) const ALL: Self = Self {
        domains: true,
        incidents: true,
    };
}

/// Resolved domain names, kept across pages. A domain whose lookup failed or returned no usable
/// name is simply absent, and its urn is served instead.
#[derive(Default)]
pub(super) struct DomainNames {
    requested: BTreeSet<String>,
    names: BTreeMap<String, String>,
}

impl DomainNames {
    /// Resolves the domains of `entities` not asked for before, bounded by [`owner_profiles::MAX_OWNER_URNS`].
    pub(super) fn resolve<'a>(&mut self, reader: &HttpAspectReader, budget: Budget, entities: impl Iterator<Item = &'a Value>) {
        if !reader.facets.domains {
            return;
        }
        let fresh = entities
            .flat_map(domain_urns)
            .filter(|urn| self.requested.len() < owner_profiles::MAX_OWNER_URNS && self.requested.insert(urn.clone()))
            .collect::<Vec<_>>();
        self.names
            .extend(owner_profiles::read(reader, budget, &fresh, OwnerProfileAspect::Domain).unwrap_or_default());
    }
}

/// Attaches the facets `reader` serves to a harvested dataset.
pub(super) fn apply(reader: &HttpAspectReader, entity: &Value, dataset: DatasetAspect, names: &DomainNames) -> DatasetAspect {
    let domains = if reader.facets.domains {
        domain_urns(entity)
            .into_iter()
            .map(|urn| names.names.get(&urn).cloned().unwrap_or(urn))
            .collect()
    } else {
        Vec::new()
    };
    let incidents = if reader.facets.incidents {
        active_incidents(entity)
    } else {
        Vec::new()
    };
    let facets = DatasetFacets::default()
        .with_domains(domains)
        .with_active_incidents(incidents)
        .with_foreign_keys(foreign_keys(entity, dataset.urn()));
    dataset.with_facets(facets)
}

/// Adds every `schemaMetadata.primaryKeys[]` path that names a read column and is not already a key.
pub(super) fn declared_primary_keys(entity: &Value, columns: &[String], primary_key: &mut Vec<Value>) {
    let declared = entity
        .get("schemaMetadata")
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get("primaryKeys"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    for path in declared {
        let already = primary_key.iter().any(|key| key.as_str() == Some(path));
        if !already && columns.iter().any(|column| column == path) {
            primary_key.push(Value::String(path.to_owned()));
        }
    }
}

fn domain_urns(entity: &Value) -> Vec<String> {
    entity
        .get("domains")
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get("domains"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|urn| {
            urn.strip_prefix(DOMAIN_PREFIX)
                .is_some_and(|key| !key.is_empty() && is_shown(urn))
        })
        .map(str::to_owned)
        .collect()
}

/// Counts active incidents per type. The per-incident details carry the type; the bare urn list of
/// an older server carries none, so those count as [`IncidentKind::Other`]. No incident text is read.
fn active_incidents(entity: &Value) -> Vec<IncidentCount> {
    let summary = entity.get("incidentsSummary").and_then(|aspect| aspect.get("value"));
    let details = summary
        .and_then(|summary| summary.get("activeIncidentDetails"))
        .and_then(Value::as_array)
        .filter(|details| !details.is_empty());
    let mut counts = BTreeMap::<IncidentKind, u32>::new();
    if let Some(details) = details {
        for detail in details {
            let kind = detail
                .get("type")
                .and_then(Value::as_str)
                .map_or(IncidentKind::Other, IncidentKind::from_catalog);
            let count = counts.entry(kind).or_default();
            *count = count.saturating_add(1);
        }
    } else if let Some(urns) = summary
        .and_then(|summary| summary.get("activeIncidents"))
        .and_then(Value::as_array)
        .filter(|urns| !urns.is_empty())
    {
        *counts.entry(IncidentKind::Other).or_default() = u32::try_from(urns.len()).unwrap_or(u32::MAX);
    }
    counts
        .into_iter()
        .map(|(kind, count)| IncidentCount::new(kind, count))
        .collect()
}

/// `schemaMetadata.foreignKeys[]`: a key whose dataset or field urns do not parse, or whose column
/// lists differ in length, is dropped. Field urns must name the dataset they sit under.
fn foreign_keys(entity: &Value, own: &DatasetUrn) -> Vec<ForeignKeyAspect> {
    entity
        .get("schemaMetadata")
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get("foreignKeys"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|key| {
            let target = DatasetUrn::parse(key.get("foreignDataset")?.as_str()?).ok()?;
            let columns = field_paths(key.get("sourceFields"), own.as_str())?;
            let target_columns = field_paths(key.get("foreignFields"), target.as_str())?;
            Some(ForeignKeyAspect::new(columns, target, target_columns))
        })
        .collect()
}

fn field_paths(fields: Option<&Value>, dataset: &str) -> Option<Vec<String>> {
    let prefix = format!("urn:li:schemaField:({dataset},");
    fields?
        .as_array()?
        .iter()
        .map(|field| {
            let path = field.as_str()?.strip_prefix(&prefix)?.strip_suffix(')')?;
            (!path.is_empty()).then(|| path.to_owned())
        })
        .collect()
}

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the facet switches are a concern of their own, split out to keep http.rs under the line cap"
)]
impl HttpAspectReader {
    /// Whether the `domains` aspect is requested and each dataset's domains served (default on).
    #[must_use]
    pub const fn with_domains(mut self, serve: bool) -> Self {
        self.facets.domains = serve;
        self
    }

    /// Whether the `incidentsSummary` aspect is requested and each dataset's active incident counts
    /// served (default on).
    #[must_use]
    pub const fn with_incidents(mut self, serve: bool) -> Self {
        self.facets.incidents = serve;
        self
    }
}
