//! The declared catalog collection.

use super::{CatalogSettings, InvalidCatalogSettings, rdbms};

/// The catalogs a deployment declares, in declaration order.
///
/// **A non-empty, ordered collection, and the empty member is unrepresentable.** Composition -
/// the point of having N - is the metadata assembler in `sutura-app`; this type is the declared
/// configuration it is handed. Order is declaration order, which is content order: the contribution
/// manifest is a `BTreeMap` keyed on each entry's [`CatalogSettings::name`], so this ordering is
/// what a reviewer reads and manifest determinism does not depend on it surviving a rename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalogs {
    entries: Vec<CatalogSettings>,
}

impl Catalogs {
    /// Reads the declared catalogs, refusing an empty list and any duplicated name.
    pub fn parse(entries: Vec<CatalogSettings>) -> Result<Self, InvalidCatalogSettings> {
        if entries.is_empty() {
            return Err(InvalidCatalogSettings::EmptyCatalog);
        }
        let mut seen = std::collections::BTreeSet::new();
        for entry in &entries {
            if !seen.insert(&entry.name) {
                return Err(InvalidCatalogSettings::DuplicateName {
                    name: entry.name.clone(),
                });
            }
        }
        if let Some(first) = entries.first() {
            rdbms::descriptions::check_references(&entries).map_err(|cause| InvalidCatalogSettings::Rdbms {
                name: first.name().clone(),
                cause,
            })?;
            let first_kind = first.kind();
            if entries.iter().all(|entry| entry.kind() == first_kind)
                && let Some(overridden) = entries
                    .iter()
                    .find(|entry| entry.precedence() != first_kind.default_precedence())
            {
                return Err(InvalidCatalogSettings::PrecedenceOnSingleKind {
                    name: overridden.name().clone(),
                    kind: first_kind.as_str(),
                });
            }
        }
        Ok(Self { entries })
    }

    /// The serving contributors, excluding only names explicitly referenced for prose.
    /// References stay resolved against the original registry when readers are opened.
    pub fn structural_catalogs(&self) -> Result<Self, InvalidCatalogSettings> {
        let referenced: std::collections::BTreeSet<_> = self
            .entries
            .iter()
            .filter_map(CatalogSettings::rdbms)
            .flat_map(rdbms::RdbmsSettings::descriptions_from)
            .filter_map(|source| match source {
                rdbms::DescriptionSource::Catalog(name) => Some(name),
                rdbms::DescriptionSource::Table(_) => None,
            })
            .collect();
        let entries: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| !referenced.contains(entry.name()))
            .cloned()
            .collect();
        if entries.is_empty() {
            return Err(InvalidCatalogSettings::EmptyCatalog);
        }
        Ok(Self { entries })
    }

    /// Every catalog, in declaration order.
    pub fn each(&self) -> impl Iterator<Item = &CatalogSettings> {
        self.entries.iter()
    }

    pub(crate) fn each_mut(&mut self) -> impl Iterator<Item = &mut CatalogSettings> {
        self.entries.iter_mut()
    }

    /// How many catalogs are declared.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.entries.len()
    }
}
