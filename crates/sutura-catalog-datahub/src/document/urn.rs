use serde::Deserialize;

/// A `DataHub` dataset urn: `urn:li:dataset:(urn:li:dataPlatform:<platform>,<name>,<env>)`.
///
/// Parsed, not carried as `String` - this is the identifier a status or `describe_catalog` surface
/// would show back to a caller as `DataHub`'s own urn, as opposed to [`crate::model_name`]'s derived
/// identifier. [`crate::report::Skip::entity`] carries this type directly via
/// [`crate::report::SkippedEntity::Dataset`].
/// [`Self::parse`] refuses anything that is not this shape; [`Self::derive`] recomputes the same
/// shape from a platform and a name for a fixture or test call site that never had a wire urn to
/// parse, so [`super::DatasetAspect::new`] and every existing call site keep compiling with no urn to
/// supply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatasetUrn(String);

impl DatasetUrn {
    /// Parses `urn:li:dataset:(urn:li:dataPlatform:<platform>,<name>,<env>)`, refusing anything
    /// that is not this shape.
    pub fn parse(raw: &str) -> Result<Self, InvalidDatasetUrn> {
        let malformed = || InvalidDatasetUrn { urn: raw.to_owned() };
        let inner = raw
            .strip_prefix("urn:li:dataset:(")
            .and_then(|rest| rest.strip_suffix(')'))
            .ok_or_else(malformed)?;
        let mut parts = inner.splitn(3, ',');
        let platform = parts.next().ok_or_else(malformed)?;
        if !platform.starts_with("urn:li:dataPlatform:") {
            return Err(malformed());
        }
        let name = parts.next().ok_or_else(malformed)?;
        if name.is_empty() || parts.next().is_none() {
            return Err(malformed());
        }
        Ok(Self(raw.to_owned()))
    }

    /// Recomputes `DataHub`'s dataset urn shape from a platform and a name, with the environment
    /// segment defaulted to `PROD` - for a fixture or test call site with no wire urn to parse. This
    /// is the same shape a real read of that platform/name pair would carry, not a fabricated one.
    #[must_use]
    pub fn derive(platform: &str, name: &str) -> Self {
        Self(format!("urn:li:dataset:(urn:li:dataPlatform:{platform},{name},PROD)"))
    }

    #[inline]
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The `<env>` token (e.g. `PROD`) - `github.com/telekom/sutura#2138` part c's environment
    /// scope filter reads this. Always present: [`Self::parse`] already refused any urn with no
    /// third component, and [`Self::derive`] always writes one.
    #[must_use]
    pub fn environment(&self) -> &str {
        self.0
            .strip_prefix("urn:li:dataset:(")
            .and_then(|rest| rest.strip_suffix(')'))
            .and_then(|inner| inner.rsplit_once(','))
            .map_or("", |(_, env)| env)
    }

    /// The literal dataset name from the URN, e.g. a `BigQuery` `project.dataset.table` path.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        let inner = self
            .0
            .strip_prefix("urn:li:dataset:(")
            .and_then(|rest| rest.strip_suffix(')'))?;
        inner.split(',').nth(1)
    }

    /// The platform declared by the dataset URN.
    #[must_use]
    pub fn platform(&self) -> Option<&str> {
        self.0
            .strip_prefix("urn:li:dataset:(urn:li:dataPlatform:")
            .and_then(|rest| rest.split_once(','))
            .map(|(platform, _)| platform)
    }
}

impl core::fmt::Display for DatasetUrn {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for DatasetUrn {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// [`DatasetUrn::parse`]'s refusal: `urn` is not the
/// `urn:li:dataset:(urn:li:dataPlatform:<platform>,<name>,<env>)` shape.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{urn} is not a usable dataset urn")]
pub struct InvalidDatasetUrn {
    urn: String,
}
