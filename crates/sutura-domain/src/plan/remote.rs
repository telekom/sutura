//! A leg as it crosses from one node to another, and the parse that decides what the receiver runs.
//!
//! `docs/adr/20261017032054-leg-transport-between-sutura-nodes.md` decides the shape: a typed leg
//! crosses, never SQL text, and the receiving node parses it against **its own** certified
//! definitions. [`to_wire`] is the sender's half and [`LegWire::parse`] the receiver's.
//!
//! **What the document names, and what it never carries.** It names a source, a table path, the
//! relationships a statement joins through, columns, a grain, and the metric a fact leg measures
//! or a lookup leg reads a dimension of, with that metric's digest. It carries no join key, join type, joined table or statement: the
//! receiver writes each join from its own relationship
//! ([`PlanJoin::try_hop`](crate::plan::PlanJoin::try_hop)), so a sender cannot make the receiver join on a
//! pair of columns the receiver never declared. Parameter values are not in it either - they
//! travel beside it as the Arrow batch the ADR decides - so `parse` takes them as an argument and
//! [`PlanBindings::parse`](crate::plan::PlanBindings::parse) holds the pair coherent.
//!
//! **The digest is per metric.** A leg names its metric as one [`MetricDigest`], so a leg with
//! no digest does not deserialize, and the receiver compares only that digest
//! ([`PinnedDefinitions::agrees_on`]): a bundle digest that differs is not read.
//!
//! **A remote leg may only name what its metric declares.** Each join is a hop of one of the
//! metric's dimension chains, or the relationship this node's planner joins the leg's root to its
//! shared calendar by. Each dimension key and each filter is a declared dimension on its own
//! column, reached through its own chain; a filter is on a filterable dimension and binds only
//! values in its allowlist, unless it is the metric's own required filter. Each link key is a key
//! part of one of the metric's crossing hops: where one of its chains crosses to another source,
//! or, on a second model of the measure, a relationship onto where such a crossing lands, with one
//! key for each of the crossing's keys. A link carries every part of its crossing, each once. Every
//! other key is a column the measure reads on the leg's root table. A lookup leg names its metric,
//! with that metric's digest, and is rooted only where one of that metric's chains crosses into
//! this source; its joins, keys and filters are read against that metric's chains into its root.
//!
//! **Limits, stated where the parse is.** The digest detects a version gap between two honest
//! nodes and is no control against a hostile sender. The parse does not compare an aggregate with
//! the metric's own or a column's type with the sender's. It certifies that every name is one this
//! node declares and that the metric is defined as the sender defined it. For a fact leg it also
//! certifies that the bucket is the metric's time column on the table this node buckets it on, that
//! every term reads a column the measure reads on the leg's own root table, that a leg rooted on
//! the metric's own table carries this node's required filters, and that the leg is bounded by its
//! own range on that bucket column, at most [`MAX_RANGE_DAYS`](crate::query::MAX_RANGE_DAYS) days
//! long: this node holds the time bound itself, as its own planner does. A lookup leg carries no
//! range.

use crate::calendar::TimeRange;
use crate::model::{DimensionName, Grain, QualifiedTable, RelationshipName, SourceName};
use crate::pinned::{MetricDigest, PinnedDefinitions};
use crate::plan::{InternalLabel, KeyValue, LegPlan, PlanColumn, PlanFilter, PlanKey, PlanTerm, ResultLabel};
use crate::query::RefusalReason;
use crate::warehouse::{ParamValue, ResultBatches};

mod certify;

use certify::certify;
pub use certify::{LegNotCertified, LegPart};

/// What running one remote leg at the serving node produced, or why it did not run -
/// `telekom/sutura#137` step 3's own outcome type.
///
/// **A separate type from [`crate::query::ToolOutcome`], for [`crate::raw::RawOutcome`]'s own
/// reason.** Neither variant here carries a [`crate::pinned::Provenance`]: the serving node's own
/// pin is not the asking node's catalog, and a remote-leg answer wearing the certified answer's
/// type would make "this crossed a node, not a single pinned bundle" a fact a reader has to
/// remember rather than one the type already states.
#[derive(Debug)]
pub enum RemoteLegOutcome {
    /// The leg ran and produced this result.
    Answer { batches: ResultBatches },
    /// The leg was refused, before or after a credential was minted for it.
    Refusal { reason: RefusalReason },
}

impl RemoteLegOutcome {
    /// The refusal reason, if this is one. Convenience for an audit sink, matching
    /// [`crate::raw::RawOutcome::refusal`]'s own shape.
    #[inline]
    #[must_use]
    pub const fn refusal(&self) -> Option<&RefusalReason> {
        match self {
            Self::Refusal { reason } => Some(reason),
            Self::Answer { .. } => None,
        }
    }

    /// How many rows this outcome carries, for an audit record. `0` for a refusal.
    #[inline]
    #[must_use]
    pub const fn row_count(&self) -> usize {
        match self {
            Self::Answer { batches } => batches.rows(),
            Self::Refusal { .. } => 0,
        }
    }
}

/// What a result column is called, as it travels: an internal label or a dimension's name.
///
/// There is no `Deserialize` on [`ResultLabel`], by design, so the wire holds the two things a leg's
/// column can be called and the receiver builds the label from the one it parsed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum WireLabel {
    Internal(InternalLabel),
    Dimension(DimensionName),
}

/// Why a label on the wire is neither of the two things a leg's column can be called.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{text:?} names neither an internal label nor a dimension")]
pub struct InvalidWireLabel {
    text: String,
}

impl WireLabel {
    /// The canonical constructor: [`TryFrom<String>`] and `Deserialize` route here.
    pub fn parse(text: &str) -> Result<Self, InvalidWireLabel> {
        InternalLabel::parse(text)
            .map(Self::Internal)
            .or_else(|| DimensionName::parse(text).ok().map(Self::Dimension))
            .ok_or_else(|| InvalidWireLabel {
                text: String::from(text),
            })
    }

    fn into_label(self) -> ResultLabel {
        match self {
            Self::Internal(label) => ResultLabel::internal(label),
            Self::Dimension(name) => ResultLabel::dimension(&name),
        }
    }
}

impl TryFrom<String> for WireLabel {
    type Error = InvalidWireLabel;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<WireLabel> for String {
    fn from(label: WireLabel) -> Self {
        match label {
            WireLabel::Internal(label) => label.label(),
            WireLabel::Dimension(name) => name.as_str().to_owned(),
        }
    }
}

/// A group-by column and what it is projected under.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireKey {
    label: WireLabel,
    column: PlanColumn,
}

/// An aggregated term and what it is projected under.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireTerm {
    label: WireLabel,
    term: PlanTerm,
}

/// The time bucket a fact leg groups by: its grain and the column it truncates.
///
/// No label: a bucket is always projected under the one label the catalog reserves for it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireBucket {
    grain: Grain,
    column: PlanColumn,
}

/// One leg as it crosses between nodes.
///
/// Every field refuses an undeclared sibling (`deny_unknown_fields`, the shape `Query` has), so a
/// field the receiver does not read is an error that names it rather than a value that rides along.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "leg", rename_all = "snake_case", deny_unknown_fields)]
pub enum LegWire {
    /// One fact table's share of an answer, with the metric and its digest as one value.
    Fact {
        source: SourceName,
        metric: MetricDigest,
        table: QualifiedTable,
        joins: Vec<RelationshipName>,
        bucket: WireBucket,
        keys: Vec<WireKey>,
        terms: Vec<WireTerm>,
        filters: Vec<PlanFilter>,
        range: TimeRange,
    },
    /// One remote dimension's share: its key and the columns the answer groups by, with the metric
    /// whose dimension it reads and that metric's digest as one value.
    Lookup {
        source: SourceName,
        metric: MetricDigest,
        table: QualifiedTable,
        joins: Vec<RelationshipName>,
        keys: Vec<WireKey>,
        filters: Vec<PlanFilter>,
    },
}

/// Why a leg cannot be written for the wire.
#[derive(Debug, thiserror::Error)]
pub enum NotSendable {
    /// A result label the receiver could not read back.
    #[error(transparent)]
    Label(#[from] InvalidWireLabel),
    /// A key truncated to a grain: the wire carries a key's column and not its grain.
    #[error("the key `{label}` is truncated to a grain, which a leg on the wire does not carry")]
    KeyTruncated { label: String },
    /// The document did not serialize.
    #[error("a split leg's document did not serialize")]
    Unencodable {
        #[source]
        cause: serde_json::Error,
    },
}

/// The leg as the sender writes it, with the digest its metric was planned under.
///
/// The digest is the one the planner read off the resolved definition into [`LegPlan::metric`],
/// never one read here off whatever is pinned now: a catalog refresh between planning and sending
/// cannot swap it, so what a leg claims about its metric is what the sender planned under.
///
/// A key truncated to a grain is refused as [`NotSendable::KeyTruncated`]: a wire key carries its
/// column and not its grain, so the receiver would group by the raw column and answer wrongly.
pub fn to_wire(leg: &LegPlan) -> Result<LegWire, NotSendable> {
    let keys = |keys: &[PlanKey]| -> Result<Vec<WireKey>, NotSendable> {
        keys.iter()
            .map(|key| {
                let KeyValue::Column(column) = key.value() else {
                    return Err(NotSendable::KeyTruncated {
                        label: key.label().to_owned(),
                    });
                };
                Ok(WireKey {
                    label: WireLabel::parse(key.label())?,
                    column: column.clone(),
                })
            })
            .collect()
    };
    let joins = leg.tables().joins().iter().map(|join| join.relationship().clone()).collect();
    let table = leg.table().clone();
    let source = leg.source().clone();
    let filters = leg.filters().to_vec();
    Ok(match *leg {
        LegPlan::Fact {
            ref metric,
            ref bucket,
            ref terms,
            range,
            ..
        } => LegWire::Fact {
            source,
            metric: metric.clone(),
            table,
            joins,
            bucket: WireBucket {
                grain: bucket.grain(),
                column: bucket.column().clone(),
            },
            keys: keys(leg.keys())?,
            terms: terms
                .iter()
                .map(|term| {
                    Ok(WireTerm {
                        label: WireLabel::parse(term.label())?,
                        term: term.term().clone(),
                    })
                })
                .collect::<Result<_, InvalidWireLabel>>()?,
            filters,
            range,
        },
        LegPlan::Lookup { ref metric, .. } => LegWire::Lookup {
            source,
            metric: metric.clone(),
            table,
            joins,
            keys: keys(leg.keys())?,
            filters,
        },
    })
}

impl LegWire {
    /// The source this leg names, before it is certified against this node's own pin - the field
    /// both variants carry, read without matching on which one this is.
    #[inline]
    #[must_use]
    pub const fn source(&self) -> &SourceName {
        match self {
            Self::Fact { source, .. } | Self::Lookup { source, .. } => source,
        }
    }

    /// The leg this node runs, or the reason it does not.
    ///
    /// `params` are the values the leg's predicates bind, in placeholder order: the transport reads
    /// them off the Arrow batch beside the document. `pinned` is this node's own pin, and the only
    /// source of what a name means.
    pub fn parse(self, pinned: &PinnedDefinitions, params: Vec<ParamValue>) -> Result<LegPlan, LegNotCertified> {
        certify(self, pinned, params)
    }
}

/// A split leg as a reading task carries it: the leg and the values it binds, in one document.
///
/// A reading grant digests that document, so the grant covers the bound values too, where a remote
/// leg's travel beside its document. The planning node writes it with [`Self::encode`], the reading
/// worker reads it back with [`Self::parse`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartitionLeg {
    leg: LegWire,
    params: Vec<ParamValue>,
}

impl PartitionLeg {
    /// `leg` with the values its predicates bind, in placeholder order.
    #[must_use]
    pub const fn new(leg: LegWire, params: Vec<ParamValue>) -> Self {
        Self { leg, params }
    }

    /// `leg` as the bytes [`Self::parse`] reads back: [`to_wire`]'s document beside the values its
    /// predicates bind, in placeholder order.
    ///
    /// # Errors
    ///
    /// What [`to_wire`] refuses, and [`NotSendable::Unencodable`].
    pub fn encode(leg: &LegPlan) -> Result<Vec<u8>, NotSendable> {
        serde_json::to_vec(&Self::new(to_wire(leg)?, leg.params().to_vec())).map_err(|cause| NotSendable::Unencodable { cause })
    }

    /// The document `bytes` hold, or `None` for anything that is not exactly one.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice(bytes).ok()
    }

    /// The leg and the values it binds, in placeholder order, for [`LegWire::parse`].
    #[must_use]
    pub fn into_parts(self) -> (LegWire, Vec<ParamValue>) {
        (self.leg, self.params)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
impl crate::plan::PlanJoin {
    pub(super) fn hop(
        relationship: &crate::catalog::Relationship,
        origin: &crate::model::TableName,
        target: &crate::catalog::Model,
    ) -> Self {
        Self::try_hop(relationship, origin, target).expect("the fixture target is executable")
    }
}
