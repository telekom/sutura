//! Where a [`crate::catalog::Model`]'s physical data lives: a database path a `FROM` clause names,
//! or a file inside an object-store-backed files source's root.
//!
//! Kept beside [`super::qualified`] and [`super::object_key`] rather than inside `catalog.rs`
//! itself, which is already near `cargo xtask max-lines`'s thousand-line cap.

use core::fmt;

use super::{ObjectKey, QualifiedTable, TableName};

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
}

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
            Self::ObjectStore { .. } => None,
        }
    }

    /// The object key, for the variant that has one.
    #[must_use]
    pub const fn as_object_key(&self) -> Option<&ObjectKey> {
        match self {
            Self::ObjectStore { key, .. } => Some(key),
            Self::Qualified(_) => None,
        }
    }

    /// The table's own name, without whatever sits above it - what every column is qualified by,
    /// and what a file-registering engine registers under, regardless of variant.
    #[must_use]
    pub const fn name(&self) -> &TableName {
        match self {
            Self::Qualified(table) => table.name(),
            Self::ObjectStore { name, .. } => name,
        }
    }

    /// The table reference carried into a semantic plan.
    ///
    /// Database tables keep their qualified path. A file model uses its declared logical name,
    /// which the files adapter registered after resolving its `ObjectKey` beneath the configured
    /// root. The composition root must bind object-store models only to a files source; a database
    /// source cannot safely interpret this logical alias as a physical path.
    #[must_use]
    pub fn plan_table(&self) -> QualifiedTable {
        match self {
            Self::Qualified(table) => table.clone(),
            Self::ObjectStore { name, .. } => name.clone().into(),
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
