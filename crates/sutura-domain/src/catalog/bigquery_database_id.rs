//! A `BigQuery` database key from a `DataHub` dataset path.

/// The exact `project.dataset` identity, optionally prefixed by `DataHub`'s instance token.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BigQueryDatabaseId(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{written} is not a BigQuery database id (write project.dataset or instance.project.dataset)")]
pub struct InvalidBigQueryDatabaseId {
    written: String,
}

impl BigQueryDatabaseId {
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, InvalidBigQueryDatabaseId> {
        let raw = raw.as_ref();
        let parts: Vec<_> = raw.split('.').collect();
        if matches!(parts.len(), 2 | 3)
            && parts.iter().all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
            })
        {
            Ok(Self(raw.to_owned()))
        } else {
            Err(InvalidBigQueryDatabaseId { written: raw.to_owned() })
        }
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
