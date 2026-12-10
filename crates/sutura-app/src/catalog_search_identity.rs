//! Resolve visible search hits to a canonical physical identity.

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest as _, Sha256};

use sutura_domain::catalog::Model;
use sutura_domain::model::{ModelName, ModelTable, ObjectKey, QualifiedTable, SourceName};
use sutura_domain::pinned::view::ScopedView;

/// The catalog names that supplied each model name before composition.
#[derive(Debug, Default)]
pub struct SearchOwnership {
    owners: BTreeMap<ModelName, BTreeSet<String>>,
    generation: Sha256,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum PhysicalIdentity {
    Qualified(SourceName, QualifiedTable),
    Object(SourceName, ObjectKey),
    Name(ModelName),
}

impl SearchOwnership {
    /// Record one catalog's loaded models. Call in the same load that composes the pinned view.
    pub fn record<'a>(&mut self, catalog: &str, models: impl IntoIterator<Item = &'a Model>) -> Result<(), serde_json::Error> {
        let models: Vec<_> = models.into_iter().collect();
        let bytes = serde_json::to_vec(&(catalog, &models))?;
        self.generation.update(Sha256::digest(bytes));
        for model in models {
            self.owners
                .entry(model.name().clone())
                .or_default()
                .insert(String::from(catalog));
        }
        Ok(())
    }

    /// The loaded per-catalog metadata identity, including losing descriptions.
    #[must_use]
    pub fn generation(&self) -> [u8; 32] {
        self.generation.clone().finalize().into()
    }

    /// Build the resolver once from this caller's view, never from unscoped definitions.
    #[must_use]
    pub fn scoped(&self, view: &ScopedView<'_>, precedence: &[String]) -> ScopedSearchIdentities {
        let mut physical: BTreeMap<PhysicalIdentity, Vec<&ModelName>> = BTreeMap::new();
        for model in view.models() {
            let identity = match (model.source(), model.table()) {
                (Some(source), ModelTable::Qualified(table)) => PhysicalIdentity::Qualified(source.clone(), table.clone()),
                (Some(source), ModelTable::ObjectStore { key, .. }) => PhysicalIdentity::Object(source.clone(), key.clone()),
                _ => PhysicalIdentity::Name(model.name().clone()),
            };
            physical.entry(identity).or_default().push(model.name());
        }
        let mut identities = BTreeMap::new();
        for names in physical.into_values() {
            let owners: BTreeSet<_> = names
                .iter()
                .filter_map(|name| self.owners.get(*name))
                .flat_map(|catalogs| catalogs.iter())
                .collect();
            let Some(preferred) = precedence.iter().find(|catalog| owners.contains(catalog)) else {
                continue;
            };
            let Some(canonical) = names
                .iter()
                .filter(|name| self.owners.get(**name).is_some_and(|catalogs| catalogs.contains(preferred)))
                .min()
                .map(|name| (*name).clone())
            else {
                continue;
            };
            let Some(model) = view.model(&canonical) else { continue };
            let hidden_catalogs = precedence
                .iter()
                .filter(|catalog| *catalog != preferred && owners.contains(catalog))
                .cloned()
                .collect();
            let resolved = ResolvedIdentity {
                canonical,
                preferred: preferred.clone(),
                hidden_catalogs,
                summary: model.description().chars().take(240).collect(),
                may_repeat: precedence.iter().filter(|catalog| owners.contains(*catalog)).count() > 1
                    || names
                        .iter()
                        .filter(|name| {
                            self.owners
                                .get(**name)
                                .is_some_and(|catalogs| precedence.iter().any(|catalog| catalogs.contains(catalog)))
                        })
                        .count()
                        > 1,
            };
            for name in names {
                identities.insert(name.clone(), resolved.clone());
            }
        }
        let allowed = view
            .models()
            .filter_map(|model| {
                self.owners
                    .get(model.name())
                    .map(|owners| (model.name().clone(), owners.clone()))
            })
            .collect();
        ScopedSearchIdentities { identities, allowed }
    }
}

/// Canonical identities for one caller's view; absent names cannot be exposed by search.
#[derive(Clone)]
pub(crate) struct ResolvedIdentity {
    pub(crate) canonical: ModelName,
    pub(crate) preferred: String,
    pub(crate) hidden_catalogs: Vec<String>,
    pub(crate) summary: String,
    pub(crate) may_repeat: bool,
}

type IdentityIndex = BTreeMap<ModelName, ResolvedIdentity>;

pub struct ScopedSearchIdentities {
    identities: IdentityIndex,
    allowed: BTreeMap<ModelName, BTreeSet<String>>,
}

impl ScopedSearchIdentities {
    /// The boolean says whether an identity can occur in more than one catalog.
    #[must_use]
    pub(crate) fn resolve(&self, catalog: &str, name: &ModelName) -> Option<ResolvedIdentity> {
        self.allowed.get(name).filter(|owners| owners.contains(catalog))?;
        self.identities.get(name).cloned()
    }
}
