//! Where a [`crate::catalog::Model`]'s physical data lives: a database path a `FROM` clause names,
//! or a file inside an object-store-backed files source's root.
//!
//! Kept beside [`super::qualified`] and [`super::object_key`] rather than inside `catalog.rs`
//! itself, which is already near `cargo xtask max-lines`'s thousand-line cap.

use core::fmt;

use super::{ObjectKey, QualifiedTable, TableName, is_hidden_character};

/// Maximum UTF-8 bytes retained for an unbound catalog name.
pub const MAX_METADATA_NAME_LEN: usize = 1024;
/// Maximum UTF-8 bytes retained for one unbound metadata field path.
pub const MAX_METADATA_COLUMN_LEN: usize = 300;

/// A control character, or one of the invisible or direction-changing code points
/// [`is_hidden_character`] names, which a discovery name rendered to a reader or an agent must not
/// hold.
///
/// Limit: the set is that table and nothing wider, so a name that needs `U+200C` or `U+200D` is
/// refused, and an invisible code point outside the table is not.
fn refuse_unseen(raw: &str) -> Result<(), MetadataNameError> {
    if raw.chars().any(char::is_control) {
        return Err(MetadataNameError::ControlCharacter);
    }
    if let Some(hidden) = raw.chars().find(|character| is_hidden_character(*character)) {
        return Err(MetadataNameError::HiddenCharacter { code: u32::from(hidden) });
    }
    Ok(())
}

/// A bounded external name retained for discovery only. It has no SQL conversion.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(transparent)]
pub struct MetadataName(String);

impl MetadataName {
    /// Validate and retain an external catalog name without normalizing it.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, MetadataNameError> {
        let raw = raw.as_ref();
        if raw.is_empty() {
            return Err(MetadataNameError::Empty);
        }
        if raw.len() > MAX_METADATA_NAME_LEN {
            return Err(MetadataNameError::TooLong {
                len: raw.len(),
                limit: MAX_METADATA_NAME_LEN,
            });
        }
        refuse_unseen(raw)?;
        Ok(Self(raw.to_owned()))
    }

    /// The original catalog value.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MetadataName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A bounded external field path retained for discovery only.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(transparent)]
pub struct MetadataColumnName(String);

impl MetadataColumnName {
    /// Validate and retain an external field path without normalizing it.
    pub fn parse(raw: impl AsRef<str>) -> Result<Self, MetadataNameError> {
        let raw = raw.as_ref();
        if raw.is_empty() {
            return Err(MetadataNameError::Empty);
        }
        if raw.len() > MAX_METADATA_COLUMN_LEN {
            return Err(MetadataNameError::TooLong {
                len: raw.len(),
                limit: MAX_METADATA_COLUMN_LEN,
            });
        }
        refuse_unseen(raw)?;
        Ok(Self(raw.to_owned()))
    }

    /// The original catalog value.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MetadataColumnName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A metadata-only field and its descriptive annotations. The name is never a SQL identifier.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub struct MetadataColumn {
    name: MetadataColumnName,
    #[serde(skip_serializing_if = "Option::is_none")]
    data_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    nullable: Option<bool>,
    #[serde(skip_serializing_if = "core::ops::Not::not")]
    primary_key: bool,
    description: Option<String>,
    tags: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    terms: Vec<String>,
}

impl MetadataColumn {
    /// Retain the field's name and optional descriptive annotations.
    #[must_use]
    pub const fn new(name: MetadataColumnName, description: Option<String>, tags: Vec<String>) -> Self {
        Self {
            name,
            data_type: None,
            nullable: None,
            primary_key: false,
            description,
            tags,
            terms: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_data_type(mut self, data_type: Option<String>) -> Self {
        self.data_type = data_type;
        self
    }

    #[must_use]
    pub fn with_terms(mut self, terms: Vec<String>) -> Self {
        self.terms = terms;
        self
    }

    /// Declares whether the catalog says the field admits null; `None` is "not declared".
    #[must_use]
    pub const fn with_nullable(mut self, nullable: Option<bool>) -> Self {
        self.nullable = nullable;
        self
    }

    #[must_use]
    pub const fn with_primary_key(mut self, primary_key: bool) -> Self {
        self.primary_key = primary_key;
        self
    }

    #[must_use]
    pub const fn nullable(&self) -> Option<bool> {
        self.nullable
    }

    #[must_use]
    pub const fn is_primary_key(&self) -> bool {
        self.primary_key
    }

    #[must_use]
    pub const fn name(&self) -> &MetadataColumnName {
        &self.name
    }

    #[must_use]
    pub fn data_type(&self) -> Option<&str> {
        self.data_type.as_deref()
    }

    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    pub fn tags(&self) -> impl Iterator<Item = &str> {
        self.tags.iter().map(String::as_str)
    }

    pub fn terms(&self) -> impl Iterator<Item = &str> {
        self.terms.iter().map(String::as_str)
    }
}

/// Why an external catalog name could not be retained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MetadataNameError {
    /// Empty names cannot identify a dataset.
    #[error("a metadata name must not be empty")]
    Empty,
    /// The name exceeded the bounded display budget.
    #[error("a metadata name may be at most {limit} bytes, and this one has {len}")]
    TooLong { len: usize, limit: usize },
    /// Control characters are not suitable for a display identity.
    #[error("a metadata name must not contain control characters")]
    ControlCharacter,
    /// An invisible or direction-changing code point, named by its value and never by the text.
    #[error("a metadata name must not contain the invisible or direction-changing character {code:#06x}")]
    HiddenCharacter { code: u32 },
}

/// A model's table, as one of the two shapes a source can bind it to.
///
/// **An enum rather than two optional fields.** `Model` cannot ever carry a `QualifiedTable` and an
/// `ObjectKey` at once, and a sum type makes that unrepresentable instead of relying on whichever
/// adapter reads the fields to agree which one wins. A database adapter refuses `ObjectStore`
/// rather than reaching for `.to_string()` on a path that was never meant to become a `FROM` clause.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
#[serde(untagged)]
pub enum ModelTable {
    /// A path a `FROM` clause names directly.
    Qualified(QualifiedTable),
    /// A file inside a files source's root, addressed by `key` and exposed to every column, join and
    /// plan under `name` - the same role [`QualifiedTable::name`] plays for the other variant.
    ObjectStore {
        /// What every column this model declares is qualified by, and what an in-process engine
        /// registers the attached file under.
        name: TableName,
        /// The file's path, relative to the files source's root - see [`ObjectKey`]'s own doc for
        /// what it refuses.
        key: ObjectKey,
    },
    /// A catalog location retained only for discovery. The dataset name is deliberately opaque:
    /// it is never parsed as a SQL identifier or emitted into a query plan. `name` is a safe
    /// display alias for APIs that require the table leaf shape.
    MetadataOnly {
        /// A safe alias used only by generic catalog APIs.
        name: TableName,
        /// The complete external dataset name, preserved for display and lookup.
        dataset_name: MetadataName,
        /// Non-SQL field paths that cannot inhabit the ordinary identifier type.
        metadata_columns: Vec<MetadataColumn>,
    },
}

/// A table shape that can be bound to an executable source.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExecutableModelTable(ModelTable);

impl ExecutableModelTable {
    /// A file key registered under a safe logical name.
    #[must_use]
    pub const fn object_store(name: TableName, key: ObjectKey) -> Self {
        Self(ModelTable::ObjectStore { name, key })
    }
}

impl From<ExecutableModelTable> for ModelTable {
    fn from(table: ExecutableModelTable) -> Self {
        table.0
    }
}

impl From<QualifiedTable> for ExecutableModelTable {
    fn from(table: QualifiedTable) -> Self {
        Self(ModelTable::Qualified(table))
    }
}

impl From<TableName> for ExecutableModelTable {
    fn from(table: TableName) -> Self {
        Self(ModelTable::Qualified(table.into()))
    }
}

impl TryFrom<ModelTable> for ExecutableModelTable {
    type Error = NonExecutableModelTable;

    fn try_from(table: ModelTable) -> Result<Self, Self::Error> {
        match table {
            ModelTable::MetadataOnly { .. } => Err(NonExecutableModelTable),
            table => Ok(Self(table)),
        }
    }
}

/// Why an external catalog location cannot become a query table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a metadata-only table has no executable SQL path")]
pub struct NonExecutableModelTable;

impl ModelTable {
    /// The qualified path, for the variant that has one.
    ///
    /// A database adapter calls this where it used to call [`crate::catalog::Model::table`]
    /// directly, and turns `None` into its own typed refusal - an object-store model was never a
    /// database table, and stringifying its key into a `FROM` clause would be exactly the
    /// unquoted-identifier risk `ObjectKey`'s own module doc explains.
    #[must_use]
    pub const fn as_qualified(&self) -> Option<&QualifiedTable> {
        match self {
            Self::Qualified(table) => Some(table),
            Self::ObjectStore { .. } | Self::MetadataOnly { .. } => None,
        }
    }

    /// The object key, for the variant that has one.
    #[must_use]
    pub const fn as_object_key(&self) -> Option<&ObjectKey> {
        match self {
            Self::ObjectStore { key, .. } => Some(key),
            Self::Qualified(_) | Self::MetadataOnly { .. } => None,
        }
    }

    /// The original dataset name for a discovery-only model.
    #[must_use]
    pub const fn as_metadata_only_name(&self) -> Option<&MetadataName> {
        match self {
            Self::MetadataOnly { dataset_name, .. } => Some(dataset_name),
            Self::Qualified(_) | Self::ObjectStore { .. } => None,
        }
    }

    /// External field paths retained outside SQL column identifiers.
    #[must_use]
    pub fn metadata_columns(&self) -> &[MetadataColumn] {
        match self {
            Self::MetadataOnly { metadata_columns, .. } => metadata_columns,
            Self::Qualified(_) | Self::ObjectStore { .. } => &[],
        }
    }

    /// The table's own name, without whatever sits above it - what every column is qualified by,
    /// and what a file-registering engine registers under, regardless of variant.
    #[must_use]
    pub const fn name(&self) -> &TableName {
        match self {
            Self::Qualified(table) => table.name(),
            Self::ObjectStore { name, .. } | Self::MetadataOnly { name, .. } => name,
        }
    }

    /// The table reference carried into a semantic plan.
    ///
    /// Database tables keep their qualified path. A file model uses its declared logical name,
    /// which the files adapter registered after resolving its `ObjectKey` beneath the configured
    /// root. The composition root must bind object-store models only to a files source; a database
    /// source cannot safely interpret this logical alias as a physical path.
    pub fn plan_table(&self) -> Result<QualifiedTable, NonExecutableModelTable> {
        match self {
            Self::Qualified(table) => Ok(table.clone()),
            Self::ObjectStore { name, .. } => Ok(name.clone().into()),
            Self::MetadataOnly { .. } => Err(NonExecutableModelTable),
        }
    }
}

impl From<QualifiedTable> for ModelTable {
    fn from(table: QualifiedTable) -> Self {
        Self::Qualified(table)
    }
}

impl From<TableName> for ModelTable {
    fn from(name: TableName) -> Self {
        Self::Qualified(name.into())
    }
}

impl fmt::Display for ModelTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Qualified(table) => fmt::Display::fmt(table, f),
            Self::ObjectStore { key, .. } => fmt::Display::fmt(key, f),
            Self::MetadataOnly { dataset_name, .. } => fmt::Display::fmt(dataset_name, f),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TableName;

    fn table_name(raw: &str) -> TableName {
        TableName::parse(raw).expect("valid table name")
    }

    #[test]
    fn qualified_round_trips_as_qualified() {
        let table: QualifiedTable = table_name("orders").into();
        let location: ModelTable = table.clone().into();
        assert_eq!(location.as_qualified(), Some(&table));
        assert_eq!(location.as_object_key(), None);
        assert_eq!(location.name(), table.name());
    }

    #[test]
    fn object_store_round_trips_as_object_key() {
        let key = ObjectKey::parse("orders/2026.parquet").expect("valid object key");
        let location = ModelTable::ObjectStore {
            name: table_name("orders"),
            key: key.clone(),
        };
        assert_eq!(location.as_object_key(), Some(&key));
        assert_eq!(location.as_qualified(), None);
        assert_eq!(location.name(), &table_name("orders"));
    }
}
