//! Atomic definition and catalog-search snapshot handling.

use std::sync::{Arc, PoisonError};

use sutura_domain::audit::AuditSink;
use sutura_domain::identity::{CredentialBroker, RequestContext};
use sutura_domain::pinned::PinnedDefinitions;
use sutura_domain::plan::{Ceilings, DrillAcrossCombiner};
use sutura_domain::warehouse::{Warehouse, deadline::Deadline};

use super::{Adopted, LocalService, NotAdopted, ServingSnapshot, pin_schemas, validate_with};
use crate::{RunSqlScope, Validated, spend::SpendLedger};

#[expect(
    clippy::multiple_inherent_impl,
    reason = "atomic search handling is split to keep the surface under its file limit"
)]
impl<W, S, B, C> LocalService<W, S, B, C>
where
    W: Warehouse + Send + Sync + 'static,
    W::Error: Send + Sync,
    S: AuditSink + Send + Sync + 'static,
    B: CredentialBroker + Send + Sync + 'static,
    B::Error: Send + Sync,
    C: DrillAcrossCombiner + Send + Sync + 'static,
    C::Error: Send + Sync,
{
    /// Attach the search providers retained by the composition root.
    #[must_use]
    pub fn with_catalog_search(self, search: crate::catalog_search::SearchRegistry) -> Self {
        self.definitions.write().unwrap_or_else(PoisonError::into_inner).search = Some(Arc::new(search));
        self
    }

    /// Replaces the spend ledger, for a composition root that read a configured per-replica
    /// ceiling out of its settings.
    ///
    /// A setter rather than a constructor argument, so every existing caller of [`Self::start`] and
    /// [`Self::start_composed`] - most of which configure no ceiling at all - keeps its original
    /// argument list. `docs/adr/0030` is the record; `governance.per_replica_spend_ceiling` absent
    /// is the state every one of those callers is already in.
    #[must_use]
    pub fn with_spend_ledger(mut self, spend_ledger: SpendLedger) -> Self {
        self.spend_ledger = spend_ledger;
        self
    }

    /// Replaces the ceilings, for a composition root that read them out of its settings - the `top`
    /// one is `github.com/telekom/sutura#777`, the federated one `github.com/telekom/sutura#828`, the
    /// source one `github.com/telekom/sutura#1532`. [`Self::with_spend_ledger`]'s reason applies
    /// unchanged: every existing caller of [`Self::start`] and [`Self::start_composed`] keeps
    /// [`Ceilings::DEFAULT`], the behaviour every deployment already had.
    #[must_use]
    pub const fn with_ceilings(mut self, ceilings: Ceilings) -> Self {
        self.ceilings = ceilings;
        self
    }

    /// Replaces the raw tool's scope, for a composition root that read `tools.run_sql` - every open
    /// source, not federating, until it does.
    #[must_use]
    pub fn with_run_sql(mut self, run_sql: RunSqlScope) -> Self {
        self.run_sql = run_sql;
        self
    }

    pub(super) fn adopt_snapshot(
        &self,
        next: PinnedDefinitions,
        mut search: Option<crate::catalog_search::SearchRegistry>,
    ) -> Result<Adopted, NotAdopted> {
        let current = self.definitions.read().unwrap_or_else(PoisonError::into_inner).clone();
        let changed = next.digest() != current.definitions.get().digest();
        if changed && let Some(gate) = &self.adoption_gate {
            gate(&next, &self.warehouses).map_err(|cause| NotAdopted::Preflight { cause })?;
        }
        let schemas = pin_schemas(&next, &self.warehouses).map_err(|cause| NotAdopted::NotValidated { cause })?;
        if let (Some(next_search), Some(prior)) = (&mut search, &current.search) {
            next_search.keep_key_from(prior);
        }
        let search = search.map(Arc::new);
        if !changed && schemas.digest() == current.definitions.schemas().digest() {
            if search.is_some() {
                *self.definitions.write().unwrap_or_else(PoisonError::into_inner) = ServingSnapshot {
                    definitions: current.definitions,
                    search,
                };
            }
            return Ok(Adopted::Unchanged);
        }
        let validated = validate_with(next, schemas, &self.warehouses).map_err(|cause| NotAdopted::NotValidated { cause })?;
        let digest = validated.get().digest().clone();
        *self.definitions.write().unwrap_or_else(PoisonError::into_inner) = ServingSnapshot {
            definitions: validated,
            search,
        };
        Ok(Adopted::Rotated {
            previous: current.definitions.get().digest().clone(),
            digest,
        })
    }

    pub(super) fn search_catalog_impl(
        &self,
        context: &RequestContext,
        can_run_sql: bool,
        request: &sutura_domain::catalog::CatalogSearchRequest,
        order: crate::catalog_search_merge::MergeOrder,
        catalogs: Option<&[String]>,
        after: Option<&str>,
        deadline: Deadline,
    ) -> Result<crate::catalog_search::FederatedPage, crate::catalog_search::SearchError> {
        let snapshot = self.definitions.read().unwrap_or_else(PoisonError::into_inner).clone();
        let pinned = snapshot.definitions;
        let view = crate::scoped_for(pinned.get(), context);
        let mut page = snapshot
            .search
            .ok_or(crate::catalog_search::SearchError::Unavailable)?
            .search(&view, request, order, can_run_sql, catalogs, after, deadline)?;
        if can_run_sql {
            let eligible = crate::raw::searchable_raw_models(&pinned, context, &self.warehouses, &self.run_sql);
            page.set_queryable(&eligible);
        }
        Ok(page)
    }
}

impl<W, S, B, C> LocalService<W, S, B, C> {
    /// The bundle being served at this instant, as the proof that it was validated.
    ///
    /// The read lock covers one `Arc` clone and is released before this returns, so no caller holds
    /// it across a question or an `.await`. A poisoned lock is still read: the only code that runs
    /// under the write lock is one assignment of an already-built value, so what it guards is always
    /// a whole bundle whether or not a writer panicked.
    pub(super) fn snapshot(&self) -> Validated<PinnedDefinitions> {
        self.definitions
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .definitions
            .clone()
    }
}
