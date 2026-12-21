//! A declared join between two models, and the join keys and via chains that name the path
//! through them.

use crate::model::{ColumnName, Grain, JoinType, ModelName, RelationshipName};
use crate::plan::LinkKind;

/// A declared join between two models: an ordered, non-empty set of keys and a cardinality.
///
/// An ordered set of typed keys rather than a condition string. The condition form is what the
/// reference modelling languages use, and it is an escape hatch: `a.x = b.y OR 1 = 1` is a valid
/// condition, and a string can say that but nothing in the shape of it refuses it. A daily fact
/// joined to a monthly snapshot needs `key = key AND month_of(day) = month` - two keys, the second
/// truncated to a month - so a relationship declares as many [`JoinKey`]s as the join needs, in
/// order, each a closed typed shape. Every target side of the whole set must be provably unique,
/// or the relationship is refused: the fan-out check reasons over the set, because no single
/// column of a compound key need identify a row on its own.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Relationship {
    name: RelationshipName,
    origin_model: ModelName,
    target_model: ModelName,
    join_type: JoinType,
    keys: JoinKeys,
    /// The kind the two keys compare AS, when the author declared one. `None` is equality of kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    comparison: Option<LinkKind>,
}

/// Why a relationship cannot declare a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidComparison {
    /// A comparison has one key pair to apply to.
    #[error("a comparison may be declared only on a one-key relationship, and this one has {keys} keys")]
    CompoundKey { keys: usize },
}

impl Relationship {
    pub const fn new(
        name: RelationshipName,
        origin_model: ModelName,
        target_model: ModelName,
        join_type: JoinType,
        keys: JoinKeys,
    ) -> Self {
        Self {
            name,
            origin_model,
            target_model,
            join_type,
            keys,
            comparison: None,
        }
    }

    /// Declares the kind this relationship's two keys compare as, refusing a compound key.
    ///
    /// The combiner applies a declared comparison to the first part of one link only, so a declaration on
    /// a compound key could only be read as applying to some of its keys. A truncated single key is
    /// not refused here.
    pub fn with_comparison(mut self, comparison: LinkKind) -> Result<Self, InvalidComparison> {
        match self.keys.len() {
            1 => {
                self.comparison = Some(comparison);
                Ok(self)
            }
            keys => Err(InvalidComparison::CompoundKey { keys }),
        }
    }

    /// The kind the keys compare as, or `None` for equality of kind.
    #[inline]
    pub const fn comparison(&self) -> Option<LinkKind> {
        self.comparison
    }

    #[inline]
    pub const fn name(&self) -> &RelationshipName {
        &self.name
    }

    #[inline]
    pub const fn origin_model(&self) -> &ModelName {
        &self.origin_model
    }

    #[inline]
    pub const fn target_model(&self) -> &ModelName {
        &self.target_model
    }

    #[inline]
    pub const fn join_type(&self) -> JoinType {
        self.join_type
    }

    /// The keys, in declared order, that together link one origin row to at most one target row.
    #[inline]
    pub const fn keys(&self) -> &JoinKeys {
        &self.keys
    }
}

/// One term of a compound join: how one pair of columns links, never a free condition.
///
/// [`Equal`](JoinKey::Equal) joins `origin = target`; [`TruncatedEqual`](JoinKey::TruncatedEqual)
/// joins the origin truncated to a [`Grain`] against the target - `month_of(a.x) = b.y` - rendered
/// through the same time-bucket code that buckets a question's time column. Both carry parsed
/// names only: there is no condition string, no `OR` and no free expression, so a catalog cannot
/// write `a.x = b.y OR 1 = 1`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub enum JoinKey {
    /// The origin column equals the target column.
    Equal { origin: ColumnName, target: ColumnName },
    /// The origin column truncated to a grain equals the target column.
    TruncatedEqual {
        origin: ColumnName,
        grain: Grain,
        target: ColumnName,
    },
}

impl JoinKey {
    /// The origin column, truncated to its grain when this is [`JoinKey::TruncatedEqual`].
    #[inline]
    pub const fn origin(&self) -> &ColumnName {
        match self {
            Self::Equal { origin, .. } | Self::TruncatedEqual { origin, .. } => origin,
        }
    }

    /// The target column the origin (or its truncation) is compared against.
    #[inline]
    pub const fn target(&self) -> &ColumnName {
        match self {
            Self::Equal { target, .. } | Self::TruncatedEqual { target, .. } => target,
        }
    }

    /// The grain a [`JoinKey::TruncatedEqual`] truncates its origin to.
    #[inline]
    pub const fn grain(&self) -> Option<Grain> {
        match self {
            Self::Equal { .. } => None,
            Self::TruncatedEqual { grain, .. } => Some(*grain),
        }
    }
}

/// The ordered, non-empty set of [`JoinKey`]s one relationship joins on.
///
/// **Non-empty by construction, held by the type rather than by a checked constructor alone.**
/// [`crate::nonempty::NonEmpty`] makes the empty case unrepresentable, so [`JoinKeys::of`] refuses
/// an empty list once, at the one door, rather than every reader re-checking a `Vec` that happens
/// to always hold something. The order it was handed is kept - the order the planner renders the
/// `ON` terms in. No `Deref` or `Borrow`; [`iter`](JoinKeys::iter) is the only way to lend the
/// keys, which also keeps this crate's no-indexing rule honest.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct JoinKeys(crate::nonempty::NonEmpty<JoinKey>);

/// Why a set of join keys cannot be a relationship's keys.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidJoinKeys {
    #[error("a relationship must declare at least one join key")]
    Empty,
}

impl JoinKeys {
    /// A key set in the order given, refusing the empty set.
    ///
    /// One constructor rather than a constructor plus an `is_valid`: an empty key set cannot be
    /// minted, so no downstream code re-checks it and no relationship can hold a join of nothing.
    pub fn of(keys: Vec<JoinKey>) -> Result<Self, InvalidJoinKeys> {
        crate::nonempty::NonEmpty::parse(keys)
            .map(Self)
            .map_err(|crate::nonempty::EmptySet {}| InvalidJoinKeys::Empty)
    }

    /// A one-key set, which is never empty and so needs no refusal.
    ///
    /// The shape every adapter that reads a single-column source produces; a single key is always a
    /// valid non-empty set, so this constructor is infallible where [`Self::of`] has to be a
    /// `Result`.
    pub const fn single(key: JoinKey) -> Self {
        Self(crate::nonempty::NonEmpty::one(key))
    }

    /// The keys, in declared order. The whole set - not any one of them - promises the target unique.
    pub fn iter(&self) -> impl Iterator<Item = &JoinKey> {
        self.0.iter()
    }

    /// How many keys this set holds. Never zero.
    #[inline]
    pub const fn len(&self) -> usize {
        self.0.len()
    }

    /// Never true - a method anyway, because clippy's `len_without_is_empty` lint does not know
    /// this type's whole point is that the answer is always the same.
    #[inline]
    #[must_use]
    #[expect(clippy::unused_self, reason = "pairs with len() as a method - see the doc comment above")]
    pub const fn is_empty(&self) -> bool {
        false
    }

    /// The first key - the one every non-empty set is guaranteed to have.
    #[inline]
    pub const fn first(&self) -> &JoinKey {
        self.0.first()
    }

    /// Every key transformed, in order, infallibly - a non-empty set mapped one-to-one is still
    /// non-empty.
    pub fn map<U>(&self, f: impl FnMut(&JoinKey) -> U) -> crate::nonempty::NonEmpty<U> {
        self.0.map(f)
    }
}

/// A chain of relationships a dimension is reached through, in the order the author wrote them.
///
/// **Non-empty by construction and ordered by construction.** [`ViaChain::of`] refuses an empty
/// list, and the private `Vec` keeps the order it was handed: hop 1 is the relationship from the
/// metric's model, hop N's origin must be hop N-1's target. That link-up is a cross-reference, so
/// [`Definitions::assemble`](crate::catalog::Definitions::assemble) checks it - the type holds only
/// what it can see. There is no `Deserialize` here, the same shape as
/// [`Dimension`](super::Dimension): adapters own how a document spells a chain, and
/// `crate::catalog::consistency` is the gate the value passes through.
///
/// No `Deref` or `Borrow` - the invariant this type exists to hold is the one an emptied or
/// reordered chain would break - and `as_slice` is the only way to lend the hops. A caller that
/// wants hop 1 or the hop pairs walks the slice with `split_first` or `windows`, which is also what
/// keeps the crate's no-indexing rule honest.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ViaChain(Vec<RelationshipName>);

/// Why a relationship chain could not be built.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidViaChain {
    #[error("a via chain must name at least one relationship")]
    Empty,
}

impl ViaChain {
    /// A chain in the order given, refusing the empty chain.
    ///
    /// One constructor rather than a constructor plus an `is_valid`: an empty chain cannot be
    /// minted, so no downstream code re-checks it.
    pub fn of(hops: Vec<RelationshipName>) -> Result<Self, InvalidViaChain> {
        if hops.is_empty() {
            return Err(InvalidViaChain::Empty);
        }
        Ok(Self(hops))
    }

    /// The hops, in declared order. Hop 1 is the relationship from the metric's own model.
    pub fn as_slice(&self) -> &[RelationshipName] {
        &self.0
    }
}
