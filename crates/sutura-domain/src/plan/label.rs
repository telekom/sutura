//! What a result column may be labelled, and the four things a label can be derived from.

use crate::catalog::{Dimension, Metric, TIME_BUCKET_LABEL};
#[cfg(any(test, feature = "test-fakes"))]
use crate::model::{DimensionName, MetricName};
use crate::plan::federated::InternalLabel;

mod sealed {
    pub trait Sealed {}
}

/// A catalog entry a group-by column is labelled from, so a label is read off the entry and never
/// off the name the entry is asked for by.
///
/// Sealed: the entries are [`Dimension`] and, for a fixture that declares no label, a bare
/// [`DimensionName`](crate::model::DimensionName) under the `test-fakes` feature. **The limit, next
/// to the claim:** a name-only call in production code fails to compile in the `check-production`
/// pass of `just check-default-features`, which builds the shipped packages' library and binary
/// targets without that feature. It does not cover a crate that does not ship, or one reached only
/// through a non-default feature. `just validate` and `just lint` build with every feature, so a
/// name still compiles there.
pub trait DimensionEntry: sealed::Sealed {
    /// The label an answer carries this dimension under.
    fn effective_label(&self) -> &str;
}

/// A catalog entry a measure column is labelled from. See [`DimensionEntry`] for the seal and its
/// limit.
pub trait MeasureEntry: sealed::Sealed {
    /// The label an answer carries this metric's measure under.
    fn effective_label(&self) -> &str;
}

impl sealed::Sealed for Dimension {}
impl DimensionEntry for Dimension {
    #[inline]
    fn effective_label(&self) -> &str {
        self.answer_label()
    }
}

impl sealed::Sealed for Metric {}
impl MeasureEntry for Metric {
    #[inline]
    fn effective_label(&self) -> &str {
        self.answer_label()
    }
}

#[cfg(any(test, feature = "test-fakes"))]
impl sealed::Sealed for DimensionName {}
#[cfg(any(test, feature = "test-fakes"))]
impl DimensionEntry for DimensionName {
    #[inline]
    fn effective_label(&self) -> &str {
        self.as_str()
    }
}

#[cfg(any(test, feature = "test-fakes"))]
impl sealed::Sealed for MetricName {}
#[cfg(any(test, feature = "test-fakes"))]
impl MeasureEntry for MetricName {
    #[inline]
    fn effective_label(&self) -> &str {
        self.as_str()
    }
}

/// The label one column of a result carries, which can only be built out of something already
/// parsed.
///
/// **The half of the labelling scheme that used to be held by review.** A federated leg's result
/// carries two kinds of label in one namespace. The internal kind is
/// [`InternalLabel`](crate::plan::InternalLabel), a type: every rendering starts with a digit, and
/// `crate::model`'s identifier parser refuses a leading digit as a FIRST character, so no
/// [`DimensionName`](crate::model::DimensionName), [`MetricName`](crate::model::MetricName),
/// `ColumnName` or `TableName` can spell one. The public kind was
/// a `String` on [`PlanKey`](crate::plan::PlanKey) and [`LegTerm`](crate::plan::LegTerm), and what
/// kept a public label out of the internal namespace was that `sutura_semantic::plan` happened to
/// derive every one of them from a dimension name, a metric name or
/// [`TIME_BUCKET_LABEL`](crate::catalog::TIME_BUCKET_LABEL) - a derivation held by review, and by no
/// test. `telekom/sutura#337` is the report.
///
/// This type is the other half. There is no constructor taking text, so the four functions below are
/// the whole of what a label can come from, and a computed string is not one of them. That turns
/// *nothing compares the two halves* into *nothing can put a value in both*, which is the stronger
/// version of the same argument and the one the leading digit was chosen to support.
///
/// **Why a newtype over the rendering rather than the four-variant enum the report sketched.** An
/// enum would have to hand out its text, and `Internal(InternalLabel::Leaf(n))` has no `&'static
/// str` rendering to hand out - the position is formatted - so `label()` would return a
/// [`Cow`](std::borrow::Cow) and the five alias call sites in `sutura_sql::generate` would change
/// with it. Measured, not assumed: `aliased(inner: Expr, label: &str)` is called five times there,
/// once per projected column shape. So the rendering is stored and the four constructors are the
/// gate. **The limit, next to the claim:** which of the four a label came from is not recoverable
/// from the value, because nothing reads it back - what the type buys is that the TEXT can only come
/// from one of them.
///
/// A computed string is not a label, and that is a compile error rather than a review finding:
///
/// ```compile_fail
/// use sutura_domain::model::{ColumnName, TableName};
/// use sutura_domain::plan::{PlanColumn, PlanKey};
///
/// // The failure `telekom/sutura#325`'s F2 reproduced: a public key labelled with a computed
/// // string that lands in the internal namespace.
/// fn _computed(table: TableName, column: ColumnName, leaf: usize) -> PlanKey {
///     PlanKey::new(format!("0_leaf_{leaf}"), PlanColumn::new(table, column))
/// }
/// ```
///
/// And the twin, so a rename cannot make that block pass vacuously:
///
/// ```
/// use sutura_domain::catalog::Dimension;
/// use sutura_domain::model::{ColumnName, TableName};
/// use sutura_domain::plan::{PlanColumn, PlanKey, ResultLabel};
///
/// fn _parsed(table: TableName, column: ColumnName, dimension: &Dimension) -> PlanKey {
///     PlanKey::new(ResultLabel::dimension(dimension), PlanColumn::new(table, column))
/// }
/// ```
///
/// **The two blocks above hold a CARRIER's signature, and that is not the same as this type being
/// closed.** They say `PlanKey::new` will not take a `String`; they say nothing about whether a
/// `String` can become a `ResultLabel` first, and
/// `PlanKey::new(ResultLabel::from(format!("0_leaf_{n}")), column)` is `telekom/sutura#325`'s F2 one
/// conversion further out. Measured rather than reasoned: adding `impl From<String> for ResultLabel`
/// and touching no carrier left `just test` at exit 0 with 2658 tests passing and BOTH carrier pairs
/// green. So the closure is stated over the type, on the bound every carrier is really reached
/// through:
///
/// ```compile_fail
/// use sutura_domain::plan::ResultLabel;
///
/// fn _labelled<L: Into<ResultLabel>>(label: L) -> ResultLabel {
///     label.into()
/// }
///
/// // Text does not become a label, by any route.
/// fn _computed(leaf: usize) -> ResultLabel {
///     _labelled(format!("0_leaf_{leaf}"))
/// }
/// ```
///
/// And the twin over the same bound, so a rename cannot make that block pass vacuously:
///
/// ```
/// use sutura_domain::plan::ResultLabel;
///
/// fn _labelled<L: Into<ResultLabel>>(label: L) -> ResultLabel {
///     label.into()
/// }
///
/// fn _parsed() -> ResultLabel {
///     _labelled(ResultLabel::bucket())
/// }
/// ```
///
/// **And it does not deserialize, which no gate in this tree holds.**
/// `cargo xtask check-serde-parse` is the gate for a derived `Deserialize` writing past a parse, and
/// what makes a type its subject is a FALLIBLE constructor - a `-> Result<Self, _>`. The four above
/// cannot fail, because nothing is left to reject once the argument is a certified entry, so this
/// type is outside the gate for being parsed too well. Measured: `#[derive(serde::Deserialize)]`
/// here reports `check-serde-parse: ok - 649 struct(s) in 388 file(s), serde routed through parse`
/// and `hygiene: ok - 34 gate(s)`. `telekom/sutura#446` carries the general case, which is the
/// gate's design question rather than this type's; the pair below is what holds this one:
///
/// ```compile_fail
/// fn _needs<T: serde::de::DeserializeOwned>() {}
///
/// // A label read off the wire would be a label nothing parsed.
/// fn _off_the_wire() {
///     _needs::<sutura_domain::plan::ResultLabel>();
/// }
/// ```
///
/// And the twin over the same shape, with the serde bound this type does satisfy:
///
/// ```
/// fn _needs<T: serde::Serialize>() {}
///
/// fn _into_a_snapshot() {
///     _needs::<sutura_domain::plan::ResultLabel>();
/// }
/// ```
///
/// **It serializes as the bare string it renders**, so the plan goldens are unchanged by this type
/// existing: a plan's serialized form is what a snapshot pins, and a wrapper visible in it would be
/// a diff about a Rust type rather than about what we decided to execute.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(transparent)]
pub struct ResultLabel(String);

impl ResultLabel {
    /// The label a group-by key carries: the dimension's effective label, which is its declared
    /// answer label or else its name.
    #[inline]
    pub fn dimension(dimension: &impl DimensionEntry) -> Self {
        Self(String::from(dimension.effective_label()))
    }

    /// The label the truncated time column carries, which is one constant for every plan.
    ///
    /// No argument, because there is nothing to choose:
    /// [`TIME_BUCKET_LABEL`](crate::catalog::TIME_BUCKET_LABEL) is the one spelling, and
    /// [`Definitions::assemble`](crate::catalog::Definitions) refuses a dimension that shadows it.
    #[inline]
    pub fn bucket() -> Self {
        Self(String::from(TIME_BUCKET_LABEL))
    }

    /// The label the answer's measure carries: the metric's effective label, which is its declared
    /// answer label or else its name.
    #[inline]
    pub fn measure(metric: &impl MeasureEntry) -> Self {
        Self(String::from(metric.effective_label()))
    }

    /// A label in the namespace no question can name.
    ///
    /// The one way into that half, and it takes the type rather than its text - so the reserved
    /// spelling still lives in exactly one place.
    #[inline]
    pub fn internal(label: InternalLabel) -> Self {
        Self(label.label())
    }

    /// The text this label carries in a result.
    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{AnswerLabel, Description};
    use crate::model::ColumnName;

    #[test]
    fn a_dimension_is_labelled_by_its_declared_label_and_else_by_its_name() {
        let dimension = || {
            Dimension::new(
                DimensionName::parse("region").expect("a test dimension is a dimension"),
                ColumnName::parse("region_code").expect("a test column is a column"),
                None,
                None,
                Description::default(),
            )
        };
        let labelled = dimension().with_answer_label(AnswerLabel::parse("area").expect("a test label is a label"));
        assert_eq!(ResultLabel::dimension(&labelled).as_str(), "area");
        assert_eq!(ResultLabel::dimension(&dimension()).as_str(), "region");
    }
}
