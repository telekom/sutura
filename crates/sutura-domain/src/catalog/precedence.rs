//! How strongly a catalog's definition of an entity is preferred over another catalog's, when two
//! catalogs of different kinds define the same entity - `github.com/telekom/sutura#2127`.
//!
//! Split from `catalog.rs` for the same reason `bounds.rs` is: this type is read by
//! `sutura-app::assemble::assemble_weighted_bounded`'s own signature, and `sutura-app` cannot
//! depend on `sutura-config` in production code (that edge is dev-dependency only, kept out of the
//! service's inward dependency graph) - so a type the assembler's PUBLIC signature takes has to
//! live inward of both, in `sutura-domain`. `sutura-config` re-exports this type rather than
//! defining its own, so `catalogs[].precedence` parses straight into the type the assembler reads.

use std::fmt;

/// A declared or defaulted precedence weight.
///
/// **A newtype over a bare `u32` rather than the integer itself, so a call site cannot pass a
/// `DefinitionsByteBound` or any other `u32`-shaped value where a weight belongs.** The compiler
/// catches the swap because `sutura-app`'s `assemble::assemble_weighted_bounded` takes this type
/// paired with the contribution it weights, in its own parameter position - not a bare `u32` a
/// caller already extracted. That distinction is the fix for a prior version of this claim: the
/// function used to take `&[u32]` directly, so a caller had already unwrapped the weight to a bare
/// integer one call site before the one this type claimed to guard, and the newtype was recreated
/// and discarded in between, proving nothing. Larger wins; two contributions tied on this value
/// that actually collide on one entity are refused rather than resolved by declaration order,
/// which is `sutura-app`'s job, not this type's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct CatalogPrecedence(u32);

impl CatalogPrecedence {
    /// Builds a precedence weight from an operator-declared integer. Every `u32` is usable - there
    /// is no invalid weight, only a tie, and a tie is refused where it is discovered (at
    /// composition, against the entities that actually collide), not here.
    #[inline]
    #[must_use]
    pub const fn new(weight: u32) -> Self {
        Self(weight)
    }

    /// The declared (or defaulted) weight, for the startup log.
    #[inline]
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for CatalogPrecedence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
