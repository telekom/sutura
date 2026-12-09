//! Per-column display evidence read from `schemaMetadata.fields[]`.

use serde::Deserialize;

/// What `schemaMetadata.fields[]` says about one column beyond its `fieldPath`: its
/// `nativeDataType`, description, tag URNs, and whether the field admits null.
///
/// A canonical, flat shape rather than `DataHub`'s own tagged `SchemaFieldDataType` union - the
/// same simplification [`DatasetAspect`](super::DatasetAspect) already makes for the aspect as a
/// whole, and the reason is the same: a real `nativeDataType` is already the flat string a
/// dictionary's own `data_type` would be (`"VARCHAR(255)"`, `"BIGINT"`), so nothing here needs the
/// union to read it.
///
/// Kept separate from other adapters' column metadata because this is the `DataHub` wire shape.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnMetadata {
    #[serde(default)]
    data_type: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    terms: Vec<String>,
    #[serde(default)]
    nullable: Option<bool>,
}

impl ColumnMetadata {
    pub const fn new(data_type: Option<String>, description: Option<String>) -> Self {
        Self {
            data_type,
            description,
            tags: Vec::new(),
            terms: Vec::new(),
            nullable: None,
        }
    }

    /// Attaches whether the field admits null, when the catalog says.
    #[must_use]
    pub const fn with_nullable(mut self, nullable: Option<bool>) -> Self {
        self.nullable = nullable;
        self
    }

    #[inline]
    pub const fn nullable(&self) -> Option<bool> {
        self.nullable
    }

    /// Attaches descriptive discovery tags from the field's metadata.
    #[must_use]
    pub fn with_tags(mut self, tags: impl IntoIterator<Item = String>) -> Self {
        self.tags = tags.into_iter().collect();
        self
    }

    #[must_use]
    pub fn with_terms(mut self, terms: impl IntoIterator<Item = String>) -> Self {
        self.terms = terms.into_iter().collect();
        self
    }

    #[inline]
    pub fn data_type(&self) -> Option<&str> {
        self.data_type.as_deref()
    }

    /// Display names of tags retained as discovery metadata.
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    pub fn terms(&self) -> &[String] {
        &self.terms
    }

    #[inline]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
}

/// `DatasetAspect::column_metadata`'s value type. Its fields are physical-shape evidence
/// `convert_columns` reads into [`Column::from_metadata`](sutura_domain::catalog::Column::from_metadata),
/// never anything `convert_model` treats as audience- or security-relevant. The exhaustive
/// destructure fails to compile when a field is added here until it is accounted for.
#[cfg(test)]
#[test]
fn column_metadata_fields_are_accounted_for() {
    let metadata = ColumnMetadata::new(None, None);
    let ColumnMetadata {
        data_type: _data_type,     // a column's native type, not security-relevant
        description: _description, // prose, not security-relevant
        tags: _tags,               // discovery labels, not an access grant
        terms: _terms,
        nullable: _nullable, // whether a column admits null, not security-relevant
    } = metadata;
}
