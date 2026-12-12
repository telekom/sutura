use serde::Deserialize;
use sutura_domain::calendar::TimeRange;
use sutura_domain::catalog::{Anchor, AnchorValue};

/// The number a metric is expected to produce, spelled exactly as a markdown metric's anchor is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct SuturaAnchor {
    range: TimeRange,
    /// The certified value, read as text whatever the deployment wrote - the anchor comparison is
    /// over text.
    ///
    /// An [`AnchorValue`] rather than a `String`, so the deployment-defined property is held to the
    /// domain's character rule where it is deserialized rather than after conversion. A property
    /// carrying an unparseable value therefore fails as a `DataHubError::Sutura` naming the metric,
    /// which is the same refusal an unparseable `DimensionValue` in the same property already gives.
    value: AnchorValue,
}

impl SuturaAnchor {
    /// An anchor.
    pub const fn new(range: TimeRange, value: AnchorValue) -> Self {
        Self { range, value }
    }

    #[inline]
    pub const fn range(&self) -> TimeRange {
        self.range
    }

    #[inline]
    pub fn value(&self) -> &str {
        self.value.as_str()
    }

    /// Into the domain type `Definitions::assemble` holds.
    pub fn into_domain(self) -> Anchor {
        Anchor::new(self.range, self.value)
    }
}
