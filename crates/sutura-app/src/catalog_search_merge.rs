//! Merge a set of already scoped catalog pages without comparing provider scores.

use sutura_domain::catalog::CatalogSearchHit;
use sutura_domain::model::ModelName;

use crate::catalog_search_cursor::{CursorError, SearchCursor};
use crate::catalog_search_identity::ResolvedIdentity;

/// The order in which the caller receives the catalog groups' hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeOrder {
    Grouped,
    Interleaved,
}

/// One hit and the lower-precedence catalogs that also returned it on this page.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct MergedHit {
    catalog: String,
    matched_catalog: String,
    hit: CatalogSearchHit,
    canonical_model: ModelName,
    queryable: bool,
    hidden_catalogs: Vec<String>,
}

impl MergedHit {
    #[must_use]
    pub fn catalog(&self) -> &str {
        &self.catalog
    }

    #[must_use]
    pub const fn hit(&self) -> &CatalogSearchHit {
        &self.hit
    }

    pub(crate) fn set_queryable(&mut self, names: &std::collections::BTreeSet<ModelName>) {
        self.queryable = names.contains(&self.canonical_model);
    }

    pub(crate) fn omit_prose(&mut self) {
        let mut hit = CatalogSearchHit::new(self.hit.name().clone(), String::new()).with_facets(
            self.hit.subtype(),
            self.hit.platform().map(String::from),
            self.hit.domain().map(String::from),
            self.hit.has().to_vec(),
        );
        if let Some(score) = self.hit.score() {
            hit = hit.with_score(score);
        }
        self.hit = hit;
    }

    #[must_use]
    pub fn hidden_catalogs(&self) -> &[String] {
        &self.hidden_catalogs
    }
}

type CatalogHits = Vec<(String, Vec<CatalogSearchHit>)>;

/// Merge already-scoped pages by the winning catalog's configured precedence.
pub(crate) fn merge_pages(
    pages: CatalogHits,
    precedence: &[String],
    order: MergeOrder,
    cursor: &mut SearchCursor,
    resolve: impl Fn(&str, &ModelName) -> Option<ResolvedIdentity>,
) -> Result<Vec<MergedHit>, CursorError> {
    let mut groups: Vec<Vec<MergedHit>> = precedence.iter().map(|_| Vec::new()).collect();
    let mut emitted = std::collections::BTreeSet::new();
    for (catalog, hits) in pages {
        for hit in hits {
            let Some(identity) = resolve(&catalog, hit.name()) else {
                continue;
            };
            if !emitted.insert(identity.canonical.clone()) {
                continue;
            }
            if identity.may_repeat && !cursor.record(identity.canonical.clone())? {
                continue;
            }
            let Some(index) = precedence.iter().position(|name| name == &identity.preferred) else {
                continue;
            };
            let Some(group) = groups.get_mut(index) else { continue };
            let projected = if catalog == identity.preferred && hit.name() == &identity.canonical {
                hit
            } else {
                CatalogSearchHit::new(identity.canonical.clone(), identity.summary)
            };
            group.push(MergedHit {
                catalog: identity.preferred,
                matched_catalog: catalog.clone(),
                hit: projected,
                canonical_model: identity.canonical,
                queryable: false,
                hidden_catalogs: identity.hidden_catalogs,
            });
        }
    }
    match order {
        MergeOrder::Grouped => Ok(groups.into_iter().flatten().collect()),
        MergeOrder::Interleaved => {
            let mut groups: Vec<_> = groups.into_iter().map(Vec::into_iter).collect();
            let mut merged = Vec::new();
            loop {
                let mut progressed = false;
                for group in &mut groups {
                    if let Some(hit) = group.next() {
                        merged.push(hit);
                        progressed = true;
                    }
                }
                if !progressed {
                    return Ok(merged);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MergeOrder, merge_pages};
    use crate::catalog_search_cursor::SearchCursor;
    use crate::catalog_search_identity::ResolvedIdentity;
    use sutura_domain::catalog::CatalogSearchHit;
    use sutura_domain::model::ModelName;

    fn hit(name: &str) -> CatalogSearchHit {
        CatalogSearchHit::new(ModelName::parse(name).expect("fixture name"), String::new())
    }

    #[test]
    fn grouping_projects_a_lower_match_to_the_preferred_catalog() {
        let pages = vec![(String::from("second"), vec![hit("a"), hit("b")])];
        let precedence = vec![String::from("first"), String::from("second")];
        let result = merge_pages(
            pages,
            &precedence,
            MergeOrder::Grouped,
            &mut SearchCursor::default(),
            |catalog, name| {
                Some(ResolvedIdentity {
                    canonical: name.clone(),
                    preferred: if name.as_str() == "a" {
                        String::from("first")
                    } else {
                        String::from(catalog)
                    },
                    hidden_catalogs: vec![String::from("second")],
                    summary: String::from("preferred"),
                    may_repeat: true,
                })
            },
        )
        .expect("within cursor bounds");
        assert_eq!(result[0].catalog(), "first");
        assert_eq!(result[0].hit().summary(), "preferred");
        assert_eq!(result[0].hidden_catalogs(), ["second"]);
    }
}
