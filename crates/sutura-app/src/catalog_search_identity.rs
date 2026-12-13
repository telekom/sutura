//! Resolve visible search hits to a canonical physical identity.

use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest as _, Sha256};

use sutura_domain::catalog::{Audience, Model};
use sutura_domain::model::{ModelName, ModelTable, ObjectKey, QualifiedTable, SourceName};
use sutura_domain::pinned::view::ScopedView;

type CatalogAudiences = BTreeMap<String, (Option<Audience>, PhysicalIdentity)>;
type ModelAudiences = BTreeMap<ModelName, CatalogAudiences>;

/// The catalog names that supplied each model name before composition.
#[derive(Debug, Default)]
pub struct SearchOwnership {
    owners: ModelAudiences,
    generation: Sha256,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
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
                .insert(String::from(catalog), (model.audience().cloned(), physical_identity(model)));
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
        self.allowed(view, precedence).resolve(view, precedence)
    }

    pub(crate) fn allowed(&self, view: &ScopedView<'_>, precedence: &[String]) -> AllowedSearchModels {
        let allowed: BTreeMap<ModelName, BTreeSet<String>> = view
            .models()
            .filter_map(|model| {
                let identity = physical_identity(model);
                // Unbound names alone do not prove that contributions describe the same asset.
                let unbound_winner = matches!(identity, PhysicalIdentity::Name(_))
                    .then(|| {
                        precedence.iter().find(|catalog| {
                            self.owners
                                .get(model.name())
                                .is_some_and(|owners| owners.contains_key(*catalog))
                        })
                    })
                    .flatten();
                let visible: BTreeSet<_> = self
                    .owners
                    .get(model.name())?
                    .iter()
                    .filter(|(name, (audience, contribution_identity))| {
                        view.may_see_model_audience(audience.as_ref())
                            && *contribution_identity == identity
                            && unbound_winner.is_none_or(|winner| winner == *name)
                    })
                    .map(|(name, _contribution)| name.clone())
                    .collect();
                (!visible.is_empty()).then(|| (model.name().clone(), visible))
            })
            .collect();
        AllowedSearchModels(allowed)
    }
}

pub(crate) struct AllowedSearchModels(BTreeMap<ModelName, BTreeSet<String>>);

impl AllowedSearchModels {
    pub(crate) fn has_visible(&self, catalog: &str) -> bool {
        self.0.values().any(|owners| owners.contains(catalog))
    }

    pub(crate) fn resolve(self, view: &ScopedView<'_>, selected: &[String]) -> ScopedSearchIdentities {
        let Self(allowed) = self;
        let mut physical: BTreeMap<PhysicalIdentity, Vec<&ModelName>> = BTreeMap::new();
        for model in view.models() {
            let identity = physical_identity(model);
            physical.entry(identity).or_default().push(model.name());
        }
        let mut identities = BTreeMap::new();
        for names in physical.into_values() {
            let owners: BTreeSet<_> = names
                .iter()
                .filter_map(|name| allowed.get(*name))
                .flat_map(|catalogs| catalogs.iter())
                .collect();
            let Some(preferred) = selected.iter().find(|catalog| owners.contains(catalog)) else {
                continue;
            };
            let Some(canonical) = names
                .iter()
                .filter(|name| allowed.get(**name).is_some_and(|catalogs| catalogs.contains(preferred)))
                .min()
                .map(|name| (*name).clone())
            else {
                continue;
            };
            let Some(model) = view.model(&canonical) else { continue };
            let hidden_catalogs = selected
                .iter()
                .filter(|catalog| *catalog != preferred && owners.contains(catalog))
                .cloned()
                .collect();
            let resolved = ResolvedIdentity {
                canonical,
                preferred: preferred.clone(),
                hidden_catalogs,
                summary: model.description().chars().take(240).collect(),
                may_repeat: selected.iter().filter(|catalog| owners.contains(*catalog)).count() > 1
                    || names
                        .iter()
                        .filter(|name| {
                            allowed
                                .get(**name)
                                .is_some_and(|catalogs| selected.iter().any(|catalog| catalogs.contains(catalog)))
                        })
                        .count()
                        > 1,
            };
            for name in names {
                identities.insert(name.clone(), resolved.clone());
            }
        }
        ScopedSearchIdentities { identities, allowed }
    }
}

fn physical_identity(model: &Model) -> PhysicalIdentity {
    match (model.source(), model.table()) {
        (Some(source), ModelTable::Qualified(table)) => PhysicalIdentity::Qualified(source.clone(), table.clone()),
        (Some(source), ModelTable::ObjectStore { key, .. }) => PhysicalIdentity::Object(source.clone(), key.clone()),
        _ => PhysicalIdentity::Name(model.name().clone()),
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
    /// The composed model names this catalog may expose to this caller.
    #[must_use]
    pub fn visible_for(&self, catalog: &str) -> Vec<ModelName> {
        self.allowed
            .iter()
            .filter(|(_name, owners)| owners.contains(catalog))
            .map(|(name, _owners)| name.clone())
            .collect()
    }

    /// The boolean says whether an identity can occur in more than one catalog.
    #[must_use]
    pub(crate) fn resolve(&self, catalog: &str, name: &ModelName) -> Option<ResolvedIdentity> {
        self.allowed.get(name).filter(|owners| owners.contains(catalog))?;
        self.identities.get(name).cloned()
    }
}
