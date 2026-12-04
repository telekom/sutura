//! [`LocalService`]'s hand-written [`core::fmt::Debug`] - split out of `surface.rs` to keep that
//! file under the hygiene gate's line cap.

use std::sync::PoisonError;

use super::LocalService;

impl<W, S, B, C> core::fmt::Debug for LocalService<W, S, B, C> {
    /// Hand-written because a warehouse adapter need not be `Debug`, and because printing a bundle
    /// into a log is a page of definitions for no benefit. The digest identifies it.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let snapshot = self.definitions.read().unwrap_or_else(PoisonError::into_inner).clone();
        f.debug_struct("LocalService")
            .field("definition_version", &snapshot.get().version())
            .field("definition_digest", &snapshot.get().digest())
            .finish_non_exhaustive()
    }
}
