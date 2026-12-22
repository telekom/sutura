//! A `DataHub` metric's urn and aspect - split out of `document.rs` to keep that file under the
//! workspace's line cap; re-exported from there so `crate::document::MetricUrn` etc. is unchanged.

use serde::Deserialize;

use super::{SuturaContent, SuturaProperty};

/// A `DataHub` metric urn: `urn:li:metric:(urn:li:dataPlatform:<platform>,<path>,<id>)` - a
/// different urn kind from [`super::DatasetUrn`], parsed the same way: refused if it is not this shape.
///
/// [`Self::parse`] reads a real wire urn (`crate::http`'s `harvest_metric`); [`Self::derive`]
/// recomputes a placeholder for a Rust-constructed test [`MetricAspect`] that never had one to
/// parse. Unlike [`super::DatasetUrn::derive`], this is NOT a reconstruction of the real urn -
/// [`MetricAspect`] carries no platform or model to recompute `path` from, only `name` for `id` -
/// stated here per `AGENTS.md`'s "state the limit next to the claim": a [`Self::derive`] urn is
/// parseable and unique per name, nothing more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricUrn(String);

impl MetricUrn {
    /// Parses `urn:li:metric:(urn:li:dataPlatform:<platform>,<path>,<id>)`, refusing anything that
    /// is not this shape.
    pub fn parse(raw: &str) -> Result<Self, InvalidMetricUrn> {
        let malformed = || InvalidMetricUrn { urn: raw.to_owned() };
        let inner = raw
            .strip_prefix("urn:li:metric:(")
            .and_then(|rest| rest.strip_suffix(')'))
            .ok_or_else(malformed)?;
        let mut parts = inner.splitn(3, ',');
        let platform = parts.next().ok_or_else(malformed)?;
        if !platform.starts_with("urn:li:dataPlatform:") {
            return Err(malformed());
        }
        let path = parts.next().ok_or_else(malformed)?;
        if path.is_empty() || parts.next().is_none() {
            return Err(malformed());
        }
        Ok(Self(raw.to_owned()))
    }

    /// A placeholder `urn:li:metric:(...)` naming `name`, for a Rust-constructed test
    /// [`MetricAspect`] with no wire urn to parse - see the type's own limitation note.
    #[must_use]
    pub fn derive(name: &str) -> Self {
        Self(format!("urn:li:metric:(urn:li:dataPlatform:unknown,unknown,{name})"))
    }

    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Display for MetricUrn {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for MetricUrn {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// [`MetricUrn::parse`]'s refusal: `urn` is not the
/// `urn:li:metric:(urn:li:dataPlatform:<platform>,<path>,<id>)` shape.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{urn} is not a usable metric urn")]
pub struct InvalidMetricUrn {
    urn: String,
}

/// What a `metric` entity's `MetricInfo.expression` carries: a raw string in a dialect `DataHub`
/// names.
///
/// A metric that also carries the deployment-defined [`SuturaContent`] becomes a **certified**
/// metric here; one that does not stays the promotion candidate whose measure is `expression` and
/// is never converted. The two are the same entity and the distinction is an `Option` because which
/// one a given metric is depends on what the deployment defined, not on anything this adapter
/// decides.
///
/// `urn` is deserialized by hand (see the [`Deserialize`] impl below), the same reason
/// [`crate::document::DatasetAspect`]'s is: a recorded fixture that predates it has no `"urn"` key, and a derived
/// fallback needs the sibling `name` field `#[serde(default)]` alone cannot see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricAspect {
    urn: MetricUrn,
    name: String,
    dialect: String,
    expression: String,
    /// The deployment-defined certified content, in the shape `DataHub` can actually store: one
    /// scalar structured property. `None` for a metric that carries no custom shape.
    sutura: Option<SuturaProperty>,
    /// The text of the structured property a deployment configured as the answer label. Not yet
    /// parsed: `convert_metric` parses it, and a text that is not a label skips the metric.
    answer_label: Option<String>,
}

impl MetricAspect {
    /// A promotion-candidate metric aspect, whose measure is a raw expression string. The urn is a
    /// [`MetricUrn::derive`] placeholder - see that constructor's own limitation note.
    #[must_use]
    pub fn new(name: String, dialect: String, expression: String) -> Self {
        let urn = MetricUrn::derive(&name);
        Self {
            urn,
            name,
            dialect,
            expression,
            sutura: None,
            answer_label: None,
        }
    }

    /// The same metric, carrying `label` as the text of its answer label.
    #[must_use]
    pub fn with_answer_label(mut self, label: String) -> Self {
        self.answer_label = Some(label);
        self
    }

    /// A certified metric aspect: the expression string beside a deployment-defined content.
    ///
    /// The two are both carried because `docs/adr/0016`'s *reconcile, never assume* rule still
    /// applies - the raw expression is a promotion candidate's other half and remains readable even
    /// where the structured property is what this adapter certifies. The content is serialized into
    /// the scalar form [`SuturaProperty`] stores, which is the shape the wire and the recorded
    /// fixtures carry.
    #[expect(
        clippy::expect_used,
        reason = "serializing a value of plain serde data cannot fail; keep in hand so a malformed \
                  serial output would be a visible panic rather than a silently embedded document"
    )]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "a constructor takes its content by value; serializing then discarding it is the shape \
                  that releases the caller's owned content rather than borrowing it"
    )]
    pub fn with_sutura(name: String, dialect: String, expression: String, sutura: SuturaContent) -> Self {
        let json = serde_json::to_string(&sutura).expect("a metric's certified content is plain data and always serializes");
        let urn = MetricUrn::derive(&name);
        Self {
            urn,
            name,
            dialect,
            expression,
            sutura: Some(SuturaProperty::new(json)),
            answer_label: None,
        }
    }

    /// `DataHub`'s own urn for this metric - the literal wire urn when a real read supplied one,
    /// else [`MetricUrn::derive`]'s placeholder.
    #[inline]
    pub const fn urn(&self) -> &MetricUrn {
        &self.urn
    }

    #[inline]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The promotion candidate's other half - the raw expression string in a dialect nothing here
    /// renders.
    ///
    /// One consumer today, outside the read path: `crate::test_support`'s `metric_page` builder
    /// reads it (and [`Self::dialect`]) to make its fake serve the recorded fixture's OWN content,
    /// so the wire page cannot drift from the corpus it certifies against. `docs/adr/0016` still
    /// says the read path never converts it: the aspect is decoded and a metric without the
    /// `sutura` property is set aside. These accessors are the readable shape a future reporter
    /// would use.
    #[inline]
    pub fn expression(&self) -> &str {
        &self.expression
    }

    /// The dialect the raw expression string is written in.
    ///
    /// Part of the promotion candidate's other half; read by the same `test_support` page builder
    /// `expression` is, and nowhere on the read path.
    #[inline]
    pub fn dialect(&self) -> &str {
        &self.dialect
    }

    /// The deployment-defined certified content, when the metric carries it.
    #[inline]
    pub const fn sutura(&self) -> Option<&SuturaProperty> {
        self.sutura.as_ref()
    }

    /// The text of the metric's answer label, when the deployment configured a property for it and
    /// the metric carries one.
    #[inline]
    pub fn answer_label(&self) -> Option<&str> {
        self.answer_label.as_deref()
    }
}

impl<'de> Deserialize<'de> for MetricAspect {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            #[serde(default)]
            urn: Option<String>,
            name: String,
            dialect: String,
            expression: String,
            #[serde(default)]
            sutura: Option<SuturaProperty>,
            #[serde(default)]
            answer_label: Option<String>,
        }
        let raw = Raw::deserialize(deserializer)?;
        let urn = match raw.urn {
            Some(urn) => MetricUrn::parse(&urn).map_err(serde::de::Error::custom)?,
            None => MetricUrn::derive(&raw.name),
        };
        Ok(Self {
            urn,
            name: raw.name,
            dialect: raw.dialect,
            expression: raw.expression,
            sutura: raw.sutura,
            answer_label: raw.answer_label,
        })
    }
}

/// The security carve-out `crate::convert`'s `convert_metric` doc comment states in prose - held
/// here as a mechanism over [`MetricAspect`] itself, the same way `document::security_carve_out`
/// holds it over [`super::DatasetAspect`] and [`super::SuturaContent`]. It lives in this module
/// rather than `document.rs` because [`MetricAspect`]'s fields are private to `document::metric`.
#[cfg(test)]
mod security_carve_out {
    use super::MetricAspect;

    #[test]
    fn metric_aspect_fields_are_accounted_for() {
        let metric = MetricAspect::new(String::new(), String::new(), String::new());
        let MetricAspect {
            // catalog author text that picks the answer column's name; `Audience` stays a separate
            // declaration
            answer_label: _answer_label,
            urn: _urn,               // derived from name, reporting only, not security-relevant
            name: _name,             // a metric name, not security-relevant
            dialect: _dialect,       // the expression's dialect, not security-relevant
            expression: _expression, // a raw promotion-candidate expression, not security-relevant
            sutura: _sutura,         // the deployment-defined content; `Audience` is a separate
                                     // declaration `Metric::new` takes with no default
        } = metric;
    }
}
