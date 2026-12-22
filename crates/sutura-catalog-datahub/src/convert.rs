//! The conversion half of [`crate::DataHubCatalog`]: one dataset/relationship/metric aspect into a
//! domain [`Model`]/[`Relationship`]/[`Metric`], degrading at the finest grain in non-strict mode.
//! Split out of `lib.rs` to keep it under the workspace's line cap; [`crate::DataHubCatalog::assemble`]
//! is the only caller, reached through `pub(crate)` rather than a public conversion API.

use std::collections::{BTreeMap, BTreeSet};

use sutura_domain::catalog::{
    AnswerLabel, Audience, Column, ColumnType, Description, InconsistentDefinitions, JoinKey, JoinKeys, Metric, MetricIdentity,
    Model, Relationship,
};
use sutura_domain::model::{
    ColumnName, IdentifierDialect, JoinType, MetricName, ModelName, ModelTable, ObjectKey, QualifiedTable, RelationshipName,
    SourceName, TableName,
};

use crate::document::{self, Cardinality, RelationshipAspect, Snapshot, SuturaAnchor};
use crate::{AspectReader, DataHubCatalog, DataHubError, ElementPath, Skip, SkipReason, SkippedEntity};

pub(crate) mod facets;
mod metadata;
mod prose;

/// Which cascade a dangling model reference falls into - told apart so the caller can pick the
/// matching [`SkipReason`] variant. `github.com/telekom/sutura#2138` parts a (`Dropped`) and c
/// (`OutOfScope`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DroppedModelKind {
    /// A real dataset candidate that [`DataHubCatalog::convert_model`] itself skipped (a
    /// collision, an unmapped platform, an unusable name/table, or no readable field).
    Dropped,
    /// A real dataset candidate a declared scope filter excluded.
    OutOfScope,
}

/// The field (`"origin"` or `"target"`), the dangling model name, and which cascade it belongs to -
/// [`DataHubCatalog::dangling_model_reference`]'s return type, factored out so clippy's
/// `type_complexity` lint does not flag the three-tuple at every call site.
pub(crate) type DanglingModelReference = (&'static str, ModelName, DroppedModelKind);

/// Why [`DataHubCatalog::resolve_platform`] could not resolve a dataset's source -
/// `github.com/telekom/sutura#2141`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlatformResolution<'a> {
    /// `dataset.platform()` names no `sources.<alias>` entry.
    Platform,
    /// The table path's leading segment (more than [`QualifiedTable`]'s three parts, so it reads
    /// as `<instance>.<db>.<schema>.<table>`) names no `catalogs[].platform_instances` entry.
    PlatformInstance { instance: &'a str },
}

/// [`DataHubCatalog::resolve_platform`]'s return type, factored out so clippy's `type_complexity`
/// lint does not flag the tuple at the call site. Borrowed: the resolved source lives in
/// `self.sources`/`self.platform_instances` already, and the table path is either `dataset.table()`
/// itself or a sub-slice of it, so nothing here needs to be owned - only [`Model::new`], at the one
/// site that actually builds a [`Model`], clones the source it needs to keep.
pub(crate) type ResolvedPlatform<'a> = (Option<&'a SourceName>, &'a str);

/// A dataset name parsed once into its platform-instance qualifier and remaining physical path -
/// [`DataHubCatalog::resolve_platform`] uses it to select a source and its table path.
///
/// Database platforms recognize exactly four dot-separated segments
/// (`<instance>.<db>.<schema>.<table>`). Object-store datasets use `DataHub`'s configured instance
/// before a dot followed by the browse path (`<instance>.<bucket>/<key>`). Other paths remain
/// unqualified and are handed to [`QualifiedTable::parse`] unchanged.
struct InstancePath<'a> {
    instance: &'a str,
    table: &'a str,
}

impl<'a> InstancePath<'a> {
    fn parse(platform: &str, path: &'a str) -> Option<Self> {
        if is_object_store(platform) {
            path.split_once('.')
                .filter(|(_, table)| table.contains('/'))
                .map(|(instance, table)| Self { instance, table })
        } else if path.split('.').count() == 4 {
            path.split_once('.').map(|(instance, table)| Self { instance, table })
        } else {
            None
        }
    }
}

fn is_object_store(platform: &str) -> bool {
    matches!(platform, "s3" | "gcs" | "abs" | "adls")
}

fn convert_table(
    platform: &str,
    effective_table: &str,
    name: &ModelName,
    identifier_dialect: Option<IdentifierDialect>,
    subject: &str,
    dataset: &document::DatasetAspect,
    strict: bool,
    skips: &mut Vec<Skip>,
) -> Result<Option<ModelTable>, DataHubError> {
    let Some(identifier_dialect) = identifier_dialect else {
        return metadata::convert_metadata_table(name, subject, dataset, strict, skips);
    };
    if is_object_store(platform) {
        let key = match ObjectKey::parse(effective_table) {
            Ok(key) => key,
            Err(cause) => {
                if strict {
                    return Err(DataHubError::ObjectKey {
                        value: effective_table.to_owned(),
                        on: subject.to_owned(),
                        cause,
                    });
                }
                skips.push(Skip::dataset(subject.to_owned(), dataset, None, SkipReason::InvalidTablePath));
                return Ok(None);
            }
        };
        let table_name = match TableName::parse(name.as_str()) {
            Ok(table) => table,
            Err(cause) => {
                if strict {
                    return Err(DataHubError::Identifier {
                        kind: "table name",
                        value: name.to_string(),
                        on: "an object-store dataset".to_owned(),
                        cause,
                    });
                }
                skips.push(Skip::dataset(subject.to_owned(), dataset, None, SkipReason::InvalidTablePath));
                return Ok(None);
            }
        };
        return Ok(Some(ModelTable::ObjectStore { name: table_name, key }));
    }
    match QualifiedTable::parse_for_dialect(effective_table, identifier_dialect) {
        Ok(table) => Ok(Some(ModelTable::Qualified(table))),
        Err(cause) => {
            if strict {
                return Err(DataHubError::Table {
                    value: effective_table.to_owned(),
                    on: subject.to_owned(),
                    cause,
                });
            }
            skips.push(Skip::dataset(subject.to_owned(), dataset, None, SkipReason::InvalidTablePath));
            Ok(None)
        }
    }
}

/// The annotations a `metadata_only` catalog keeps on each model: glossary terms and owners, facets,
/// lineage, siblings and structured properties.
fn with_discovery(built: Model, dataset: &document::DatasetAspect) -> Model {
    built
        .with_discovery_annotations(dataset.terms().iter().cloned(), dataset.owners().iter().cloned())
        .with_facets(facets::model_facets(dataset))
        .with_lineage(dataset.lineage().clone(), dataset.siblings().clone())
        .with_structured_properties(dataset.structured_properties().to_vec())
}

/// Keep the entire dataset path in its model name, including any instance token.
fn subject_name(dataset: &document::DatasetAspect) -> String {
    model_name(dataset.platform(), dataset.table())
}

impl<R: AspectReader> DataHubCatalog<R> {
    /// Resolves a dataset to its source and the remaining physical path.
    ///
    /// Database paths with four dot-separated parts use `DataHub`'s platform-instance naming
    /// (`<instance>.<db>.<schema>.<table>`); object-store paths on `s3`, `gcs`, `abs` and `adls` use
    /// `<instance>.<bucket>/<key>`, matching `DataHub`'s dataset-name encoding of its separate
    /// `platform_instance` argument and the S3 source's `bucket/key` browse path. The leading
    /// segment selects the source through
    /// `catalogs[].platform_instances`, looked up under `dataset.platform()` so the same instance
    /// token on another platform never resolves here. Database remainders are parsed as
    /// [`QualifiedTable`]; object-store remainders become root-relative [`ObjectKey`]s. A path
    /// without an instance segment resolves through `catalogs[].platforms` keyed by
    /// `dataset.platform()`.
    pub(crate) fn resolve_platform<'a>(
        &'a self,
        dataset: &'a document::DatasetAspect,
    ) -> Result<ResolvedPlatform<'a>, PlatformResolution<'a>> {
        let table = dataset.table();
        if dataset.platform() == "bigquery" && !self.database_sources.is_empty() {
            let Some(urn_table) = dataset
                .urn()
                .name()
                .filter(|name| dataset.urn().platform() == Some(dataset.platform()) && *name == table)
            else {
                return Ok((None, table));
            };
            let parts: Vec<_> = urn_table.split('.').collect();
            let (database, effective_table) = match parts.as_slice() {
                [project, dataset, _table] => (format!("{project}.{dataset}"), table),
                [instance, project, dataset, _table] => {
                    let effective = table.split_once('.').map_or(table, |(_, remainder)| remainder);
                    (format!("{instance}.{project}.{dataset}"), effective)
                }
                _ => return Ok((None, table)),
            };
            let Ok(database) = sutura_domain::catalog::BigQueryDatabaseId::parse(database) else {
                return Ok((None, table));
            };
            return Ok((self.database_sources.get(&database), effective_table));
        }
        if self.metadata_only {
            return Ok((None, table));
        }
        if is_object_store(dataset.platform()) {
            let mapped_instance = self
                .platform_instances
                .iter()
                .find(|(platform, _)| platform.as_str() == dataset.platform())
                .and_then(|(_, by_instance)| {
                    by_instance.iter().find_map(|(instance, source)| {
                        let table = table.strip_prefix(instance.as_str())?.strip_prefix('.')?;
                        table.contains('/').then_some((instance.as_str(), source, table))
                    })
                });
            if let Some((_, source, table)) = mapped_instance {
                return Ok((Some(source), table));
            }
            if let Some(source) = self.sources.get(dataset.platform()) {
                return Ok((Some(source), table));
            }
            return InstancePath::parse(dataset.platform(), table).map_or(Err(PlatformResolution::Platform), |path| {
                Err(PlatformResolution::PlatformInstance { instance: path.instance })
            });
        }
        if let Some(path) = InstancePath::parse(dataset.platform(), table) {
            // Looked up by `&str` rather than parsed into `DataHubPlatform`/`PlatformInstanceKey`
            // - a per-dataset parse, run for every row a load walks, is work the lookup never
            // needs: both newtypes already carry no `Borrow<str>` (the newtype-leak gate forbids
            // one), and `platform_instances` is config-sized, so a linear scan by `as_str` costs
            // nothing a `BTreeMap` lookup would have saved.
            let resolved = self
                .platform_instances
                .iter()
                .find(|(platform, _)| platform.as_str() == dataset.platform())
                .and_then(|(_, by_instance)| by_instance.iter().find(|(instance, _)| instance.as_str() == path.instance))
                .map(|(_, source)| source);
            return resolved.map_or_else(
                || Err(PlatformResolution::PlatformInstance { instance: path.instance }),
                |source| Ok((Some(source), path.table)),
            );
        }
        self.sources
            .get(dataset.platform())
            .map(|source| (Some(source), table))
            .ok_or(PlatformResolution::Platform)
    }

    /// The model name a dataset WOULD convert to, without building anything or recording a skip -
    /// read-only, so [`Self::duplicate_model_names`] can look at every dataset before
    /// [`Self::convert_model`] skips any of them.
    ///
    /// Mirrors exactly the two checks [`Self::convert_model`] itself performs before it would reach
    /// the duplicate check: a platform this catalog has no declared source for, and a name that
    /// does not parse as [`ModelName`], are both `None` here precisely because `convert_model`
    /// skips (or refuses) the dataset for that reason anyway - a dataset that never becomes a
    /// candidate model cannot collide with one that does. Scope-aware: a dataset a declared scope
    /// filter excludes is `None` here too, so it never collides with - or hides behind - an
    /// in-scope dataset's name. [`Self::out_of_scope_model_name`] is this method's mirror image.
    pub(crate) fn candidate_model_name(&self, dataset: &document::DatasetAspect) -> Option<ModelName> {
        if !self.in_scope(dataset) {
            return None;
        }
        self.mapped_model_name(dataset)
    }

    /// The model name a scoped-OUT dataset would have converted to, had it been in scope - the
    /// mirror image of [`Self::candidate_model_name`], used to build the out-of-scope half of the
    /// dangling-reference cascade. `None` for an in-scope dataset.
    pub(crate) fn out_of_scope_model_name(&self, dataset: &document::DatasetAspect) -> Option<ModelName> {
        if self.in_scope(dataset) {
            return None;
        }
        self.mapped_model_name(dataset)
    }

    /// The mapped name of a dataset the reader excluded before harvesting its schema.
    pub(crate) fn scoped_skip_model_name(&self, skip: &Skip) -> Option<ModelName> {
        let SkippedEntity::Dataset(urn) = skip.entity() else {
            return None;
        };
        if !matches!(skip.reason(), SkipReason::OutOfScope) {
            return None;
        }
        let dataset = document::DatasetAspect::new(urn.name()?.to_owned(), urn.platform()?.to_owned(), Vec::new(), String::new());
        self.mapped_model_name(&dataset)
    }

    /// Shared by [`Self::candidate_model_name`] and [`Self::out_of_scope_model_name`]: the model
    /// name a dataset maps to, ignoring scope entirely.
    fn mapped_model_name(&self, dataset: &document::DatasetAspect) -> Option<ModelName> {
        self.resolve_platform(dataset).ok()?;
        let subject = subject_name(dataset);
        ModelName::parse(&subject).ok()
    }

    /// The model name an in-scope dataset would carry even when nothing in this catalog declares
    /// its platform - the other half of the dangling-reference cascade `Self::candidate_model_name`
    /// cannot cover, because an unmapped platform is `None` there by design (it is also what
    /// `Self::convert_model` itself skips on). `github.com/telekom/sutura#2138`'s own scenario is a
    /// relationship naming exactly this kind of model, so it must be treated as a dropped
    /// candidate, not as a name nothing ever offered. `None` when `dataset` is out of scope or the
    /// resulting name itself does not parse as a [`ModelName`].
    pub(crate) fn dropped_candidate_name(&self, dataset: &document::DatasetAspect) -> Option<ModelName> {
        if !self.in_scope(dataset) {
            return None;
        }
        let subject = subject_name(dataset);
        ModelName::parse(&subject).ok()
    }

    /// Every model name two or more of `snapshot`'s datasets would map to - empty in strict mode,
    /// where a collision is refused by
    /// [`Definitions::assemble_bounded`](sutura_domain::catalog::Definitions::assemble_bounded)
    /// rather than skipped (see
    /// [`Self::convert_model`]'s own note on that split).
    pub(crate) fn duplicate_model_names(&self, snapshot: &Snapshot) -> BTreeSet<ModelName> {
        if self.strict {
            return BTreeSet::new();
        }
        let mut counts: BTreeMap<ModelName, usize> = BTreeMap::new();
        for dataset in snapshot.datasets() {
            if let Some(name) = self.candidate_model_name(dataset) {
                *counts.entry(name).or_insert(0) += 1;
            }
        }
        counts
            .into_iter()
            .filter(|(_, count)| *count > 1)
            .map(|(name, _)| name)
            .collect()
    }

    /// Non-strict only: whether `relationship` names a model in `dropped_models` or
    /// `out_of_scope_models` - one that WAS a real dataset candidate but [`Self::convert_model`]
    /// skipped it (a collision, an unmapped platform, an unusable name or table, or no readable
    /// field), or one a declared scope filter excluded. A model never offered by any dataset at all
    /// is in neither set and is deliberately not caught here - see the caller's note on that split.
    /// Returns the side (`"origin"` or `"target"`), the dangling name, and which set it was found
    /// in - origin checked first so a relationship dangling on both sides is reported by its
    /// origin, `dropped_models` checked before `out_of_scope_models` on each side (the two sets are
    /// disjoint in practice, since a name in `kept_models` is excluded from both).
    pub(crate) fn dangling_model_reference(
        relationship: &Relationship,
        dropped_models: &BTreeSet<ModelName>,
        out_of_scope_models: &BTreeSet<ModelName>,
    ) -> Option<DanglingModelReference> {
        for (field, model) in [
            ("origin", relationship.origin_model()),
            ("target", relationship.target_model()),
        ] {
            if dropped_models.contains(model) {
                return Some((field, model.clone(), DroppedModelKind::Dropped));
            }
            if out_of_scope_models.contains(model) {
                return Some((field, model.clone(), DroppedModelKind::OutOfScope));
            }
        }
        None
    }

    /// One `dataset` aspect into a [`Model`], degrading at the finest grain in non-strict mode
    /// (`github.com/telekom/sutura#2138` part a): an unusable field is dropped and the rest kept,
    /// a broken description or primary key is dropped and the model kept, and the whole dataset is
    /// skipped only when nothing usable remains (no readable field, an unmapped platform, or an
    /// unusable table/model name).
    ///
    /// Catalog audience is applied to every converted model after this method. `DataHub` supplies no
    /// trusted per-dataset audience metadata here; the catalog declaration is the only policy.
    pub(crate) fn convert_model(
        &self,
        dataset: &document::DatasetAspect,
        duplicate_models: &BTreeSet<ModelName>,
        skips: &mut Vec<Skip>,
    ) -> Result<Option<Model>, DataHubError> {
        let (source, effective_table) = match self.resolve_platform(dataset) {
            Ok(resolved) => resolved,
            Err(PlatformResolution::Platform) => {
                let subject = subject_name(dataset);
                if self.strict {
                    return Err(DataHubError::UnknownPlatform {
                        model: subject,
                        platform: dataset.platform().to_owned(),
                        urn: dataset.urn().as_str().to_owned(),
                    });
                }
                skips.push(Skip::dataset(
                    subject,
                    dataset,
                    None,
                    SkipReason::UnmappedPlatform {
                        platform: dataset.platform().to_owned(),
                    },
                ));
                return Ok(None);
            }
            Err(PlatformResolution::PlatformInstance { instance }) => {
                let subject = subject_name(dataset);
                if self.strict {
                    return Err(DataHubError::UnknownPlatformInstance {
                        model: subject,
                        platform: dataset.platform().to_owned(),
                        instance: instance.to_owned(),
                        urn: dataset.urn().as_str().to_owned(),
                    });
                }
                skips.push(Skip::dataset(
                    subject,
                    dataset,
                    None,
                    SkipReason::UnmappedPlatformInstance {
                        instance: instance.to_owned(),
                        platform: dataset.platform().to_owned(),
                    },
                ));
                return Ok(None);
            }
        };
        let subject = subject_name(dataset);
        let identifier_dialect = source
            .and_then(|source| self.source_identifier_dialects.get(source))
            .copied()
            .unwrap_or(IdentifierDialect::Conservative);

        let name = match ModelName::parse(&subject) {
            Ok(name) => name,
            Err(cause) => {
                if self.strict {
                    return Err(DataHubError::Identifier {
                        kind: "model",
                        value: subject,
                        on: "a dataset".to_owned(),
                        cause,
                    });
                }
                skips.push(Skip::dataset(subject, dataset, None, SkipReason::InvalidModelName));
                return Ok(None);
            }
        };

        // Non-strict only: in strict mode a duplicate model name is not checked at all, matching
        // this method's pre-existing contract. Checked here, right after the name parses and while
        // `dataset` is still in scope, so the skip can name the dataset's own urn and platform -
        // `assemble`'s loop no longer has either once a `Model` is all it is handed back.
        //
        // `duplicate_models` was computed over every dataset before this loop started, so EVERY
        // dataset sharing a colliding name is skipped here, including the one that would have been
        // first in iteration order - there is no "first" that wins.
        if !self.strict && duplicate_models.contains(&name) {
            skips.push(Skip::dataset(
                subject,
                dataset,
                None,
                SkipReason::DuplicateModel { model: name },
            ));
            return Ok(None);
        }

        let metadata_only = self.metadata_only && source.is_none();
        let Some(table) = convert_table(
            dataset.platform(),
            effective_table,
            &name,
            (!metadata_only).then_some(identifier_dialect),
            &subject,
            dataset,
            self.strict,
            skips,
        )?
        else {
            return Ok(None);
        };

        let columns = if metadata_only {
            Vec::new()
        } else {
            self.convert_columns(dataset, subject.as_str(), identifier_dialect, skips)?
        };

        if columns.is_empty() && table.metadata_columns().is_empty() {
            if self.strict {
                return Err(DataHubError::NoFields {
                    model: subject,
                    urn: dataset.urn().as_str().to_owned(),
                    platform: dataset.platform().to_owned(),
                });
            }
            skips.push(Skip::dataset(subject, dataset, None, SkipReason::NoFields));
            return Ok(None);
        }

        let description = match Description::parse(prose::fold_line_endings(dataset.description())) {
            Ok(description) => description,
            Err(cause) => {
                if self.strict {
                    return Err(DataHubError::Description { on: subject, cause });
                }
                skips.push(Skip::dataset(
                    subject.clone(),
                    dataset,
                    Some(ElementPath::new("description")),
                    SkipReason::InvalidDescription,
                ));
                Description::default()
            }
        };

        let primary_key = if metadata_only {
            Vec::new()
        } else {
            self.convert_primary_key(dataset, &subject, identifier_dialect, skips)?
        };

        let built = match source {
            Some(source) => Model::new(
                name,
                source.clone(),
                sutura_domain::model::ExecutableModelTable::try_from(table).map_err(
                    |sutura_domain::model::NonExecutableModelTable| DataHubError::MetadataOnlyBound { on: subject.clone() },
                )?,
                columns,
                description,
            ),
            None => Model::discovery_only(name, table, columns, description),
        }
        .with_tags(dataset.tags().iter().cloned())
        .with_view_facets(dataset.view_facets().clone());
        let built = if metadata_only {
            with_discovery(built, dataset)
        } else {
            built
        };
        let built = match &self.audience {
            Some(audience) => built.with_audience(audience.clone()),
            None => built,
        };
        if primary_key.is_empty() {
            return Ok(Some(built));
        }
        match built.clone().with_primary_key(primary_key) {
            Ok(with_key) => Ok(Some(with_key)),
            Err(cause) => {
                if self.strict {
                    return Err(DataHubError::Inconsistent { cause });
                }
                skips.push(Skip::dataset(
                    subject,
                    dataset,
                    Some(ElementPath::new("primary_key")),
                    SkipReason::InvalidPrimaryKey,
                ));
                Ok(Some(built))
            }
        }
    }

    fn convert_primary_key(
        &self,
        dataset: &document::DatasetAspect,
        subject: &str,
        identifier_dialect: IdentifierDialect,
        skips: &mut Vec<Skip>,
    ) -> Result<Vec<ColumnName>, DataHubError> {
        if self.strict {
            dataset
                .primary_key()
                .iter()
                .map(|column| {
                    ColumnName::parse_for_dialect(column, identifier_dialect).map_err(|cause| DataHubError::Identifier {
                        kind: "column",
                        value: column.clone(),
                        on: subject.to_owned(),
                        cause,
                    })
                })
                .collect()
        } else {
            let parsed: Result<Vec<_>, _> = dataset
                .primary_key()
                .iter()
                .map(|column| ColumnName::parse_for_dialect(column, identifier_dialect))
                .collect();
            Ok(parsed.unwrap_or_else(|_cause| {
                skips.push(Skip::dataset(
                    subject.to_owned(),
                    dataset,
                    Some(ElementPath::new("primary_key")),
                    SkipReason::InvalidPrimaryKey,
                ));
                Vec::new()
            }))
        }
    }

    /// Converts bound columns, refusing them in strict mode and reporting skips otherwise.
    fn convert_columns(
        &self,
        dataset: &document::DatasetAspect,
        subject: &str,
        identifier_dialect: IdentifierDialect,
        skips: &mut Vec<Skip>,
    ) -> Result<Vec<Column>, DataHubError> {
        let mut columns = Vec::with_capacity(dataset.columns().len());
        for column in dataset.columns() {
            let column_name = match ColumnName::parse_for_dialect(column, identifier_dialect) {
                Ok(name) => name,
                Err(cause) => {
                    if self.strict {
                        return Err(DataHubError::Identifier {
                            kind: "column",
                            value: column.clone(),
                            on: subject.to_owned(),
                            cause,
                        });
                    }
                    skips.push(Skip::dataset(
                        format!("{subject}.{column}"),
                        dataset,
                        Some(ElementPath::new(column.clone())),
                        SkipReason::InvalidColumn { column: column.clone() },
                    ));
                    continue;
                }
            };
            let metadata = dataset.column_metadata(column);
            let data_type = metadata.and_then(document::ColumnMetadata::data_type);
            let description = metadata
                .and_then(document::ColumnMetadata::description)
                .map(prose::fold_line_endings);
            let built = match Column::from_metadata(column_name, data_type, description.as_deref(), None) {
                Ok(built) => built,
                Err(refusal) => {
                    let (column_name, cause) = refusal.into_parts();
                    if self.strict {
                        return Err(DataHubError::ColumnDescription {
                            on: subject.to_owned(),
                            column: column_name,
                            cause,
                        });
                    }
                    skips.push(Skip::dataset(
                        format!("{subject}.{column}"),
                        dataset,
                        Some(ElementPath::new(column_name.as_str())),
                        SkipReason::InvalidColumnDescription {
                            column: ElementPath::new(column_name.as_str()),
                        },
                    ));
                    // A column's description is the only thing `from_metadata` can refuse (see
                    // the crate header on identifiers being checked earlier), and dropping it here
                    // can never fail: build it directly with no description rather than carry a
                    // panic path for an unreachable case.
                    Column::new(
                        column_name,
                        data_type.and_then(|raw| ColumnType::parse(raw).ok()),
                        Description::default(),
                        None,
                    )
                }
            };
            columns.push(built);
        }
        Ok(columns)
    }

    /// One `SemanticModelRelationship` into a [`Relationship`].
    ///
    /// **No field read here is security-relevant today**: a relationship carries only shape - an
    /// origin, a target and a cardinality - none of which narrows or widens what a caller sees. The
    /// day a column-level restriction or an allowlist-relevant property is read from `DataHub` for a
    /// relationship, its own refusal must drop the whole relationship rather than degrade, and this
    /// comment is where that carve-out belongs.
    pub(crate) fn convert_relationship(
        relationship: &RelationshipAspect,
        model_dialects: &BTreeMap<String, IdentifierDialect>,
    ) -> Result<Relationship, DataHubError> {
        let name = Self::identifier(
            relationship.name(),
            |raw| RelationshipName::parse(raw),
            "relationship",
            "a relationship",
        )?;
        let origin_model = Self::identifier(
            relationship.origin_model(),
            |raw| ModelName::parse(raw),
            "model",
            relationship.name(),
        )?;
        let origin_dialect = model_dialects
            .get(origin_model.as_str())
            .copied()
            .unwrap_or(IdentifierDialect::Conservative);
        let origin_column = Self::identifier(
            relationship.origin_column(),
            |raw| ColumnName::parse_for_dialect(raw, origin_dialect),
            "column",
            relationship.name(),
        )?;
        let target_model = Self::identifier(
            relationship.to_model(),
            |raw| ModelName::parse(raw),
            "model",
            relationship.name(),
        )?;
        let target_dialect = model_dialects
            .get(target_model.as_str())
            .copied()
            .unwrap_or(IdentifierDialect::Conservative);
        let target_column = Self::identifier(
            relationship.to_column(),
            |raw| ColumnName::parse_for_dialect(raw, target_dialect),
            "column",
            relationship.name(),
        )?;
        let join_type = match relationship.cardinality() {
            Some(Cardinality::OneOne) => JoinType::OneToOne,
            Some(Cardinality::OneN) => JoinType::OneToMany,
            Some(Cardinality::NOne) => JoinType::ManyToOne,
            Some(Cardinality::NN) => {
                return Err(DataHubError::CardinalityUnrepresentable {
                    name: relationship.name().to_owned(),
                    cardinality: "many-to-many",
                });
            }
            None => {
                return Err(DataHubError::CardinalityUnrepresentable {
                    name: relationship.name().to_owned(),
                    cardinality: "undeclared",
                });
            }
        };
        Ok(Relationship::new(
            name,
            origin_model,
            target_model,
            join_type,
            JoinKeys::single(JoinKey::Equal {
                origin: origin_column,
                target: target_column,
            }),
        ))
    }

    /// One metric aspect carrying the deployment-defined
    /// [`SuturaContent`](crate::document::SuturaContent) into a certified domain [`Metric`].
    ///
    /// The measure ALREADY is the domain's own [`Measure`](sutura_domain::measure::Measure), and
    /// the filters, grains, dimensions and anchor are the domain's own closed vocabularies spelled
    /// as in a markdown metric - which is what makes the document closed: an unknown aggregate, an
    /// unknown operator, an unparseable value, a dimension unreachable through any relationship, a
    /// grainless metric or an unknown property all fail before or at `Definitions::assemble`, never
    /// guessed at. The three free strings (`model`, `time_column`, each nested `column`) are parsed
    /// here as the identifier type each claims to be, which is what turns an unparseable name into
    /// a typed [`DataHubError::Identifier`] naming the metric. `Definitions::assemble` is what
    /// finally decides the metric holds together: an unknown model, a measure or time column the
    /// model does not have, a filter whose column the model lacks, a dimension reachable only
    /// through a relationship whose cardinality is not vouched for, or no grains are all its
    /// refusals, mapped through [`DataHubError::Inconsistent`].
    /// One `metric` aspect into a [`Metric`], degrading at the dimension grain in non-strict mode:
    /// one bad dimension is dropped and the rest kept (`github.com/telekom/sutura#2138` part a). A
    /// broken `sutura` property body, identifier or metric-level structural failure still skips
    /// the whole metric (there is no partial metric), and is reported rather than refused.
    ///
    /// A metric whose answer label text is not an [`AnswerLabel`] is skipped, and refused as
    /// [`DataHubError::AnswerLabel`] under `strict`.
    ///
    /// `DataHub` does not provide per-metric audience metadata here. Explicit catalog policy is
    /// applied after conversion; absent preserves the historical open metric default. This is a
    /// catalog-wide rule, not evidence of `DataHub`'s own per-dataset authorization.
    pub(crate) fn convert_metric(
        metric: &document::MetricAspect,
        property: &document::SuturaProperty,
        identifier_dialect: IdentifierDialect,
        model_dialects: &BTreeMap<String, IdentifierDialect>,
        via_target_dialects: &BTreeMap<RelationshipName, IdentifierDialect>,
        strict: bool,
        skips: &mut Vec<Skip>,
    ) -> Result<Option<Metric>, DataHubError> {
        let subject = metric.name().to_owned();

        let content = match property.assemble_for_source_dialects(identifier_dialect, model_dialects, via_target_dialects) {
            Ok(content) => content,
            Err(cause) => {
                if strict {
                    return Err(DataHubError::Sutura { metric: subject, cause });
                }
                skips.push(Skip::metric(
                    subject,
                    metric,
                    Some(ElementPath::new("sutura")),
                    SkipReason::InvalidMetric,
                ));
                return Ok(None);
            }
        };

        macro_rules! identifier_or_skip {
            ($raw:expr, $parse:expr, $kind:literal, $on:expr) => {
                match $parse($raw) {
                    Ok(value) => value,
                    Err(cause) => {
                        if strict {
                            return Err(DataHubError::Identifier {
                                kind: $kind,
                                value: $raw.to_owned(),
                                on: $on.to_owned(),
                                cause,
                            });
                        }
                        skips.push(Skip::metric(
                            subject,
                            metric,
                            Some(ElementPath::new($kind)),
                            SkipReason::InvalidMetric,
                        ));
                        return Ok(None);
                    }
                }
            };
        }

        let name = identifier_or_skip!(metric.name(), MetricName::parse, "metric", "a metric");
        let identity = match metric.answer_label().map(AnswerLabel::parse).transpose() {
            Ok(Some(label)) => MetricIdentity::from(name).answered_as(label),
            Ok(None) => MetricIdentity::from(name),
            Err(cause) if strict => {
                return Err(DataHubError::AnswerLabel {
                    metric: name.as_str().to_owned(),
                    cause,
                });
            }
            Err(_cause) => {
                skips.push(Skip::metric(
                    subject,
                    metric,
                    Some(ElementPath::new("answer_label")),
                    SkipReason::InvalidMetric,
                ));
                return Ok(None);
            }
        };
        let model = identifier_or_skip!(content.model(), ModelName::parse, "model", metric.name());
        let parse_column = |raw| ColumnName::parse_for_dialect(raw, identifier_dialect);
        let time_column = identifier_or_skip!(content.time_column(), parse_column, "column", metric.name());

        let grains = content.grains().iter().copied().collect();
        let required_filters = content.required_filters().to_vec();
        // A vector, handed on as a vector. This used to key the sequence by name and `collect`,
        // which kept the LAST of a duplicated pair in silence - the thing `SuturaContent`'s
        // `dimensions` field says a sequence exists to prevent, and the thing the markdown adapter
        // refused. `Metric::new` takes the vector now, so neither adapter can collapse the pair.
        let mut dimensions = Vec::with_capacity(content.dimensions().len());
        for dimension in content.dimensions() {
            match dimension.clone().into_domain() {
                Ok(converted) => dimensions.push(converted),
                Err(cause) => {
                    if strict {
                        return Err(DataHubError::EmptyViaChain {
                            metric: subject,
                            dimension: dimension.name().clone(),
                            cause,
                        });
                    }
                    skips.push(Skip::metric(
                        format!("{subject}.{}", dimension.name()),
                        metric,
                        Some(ElementPath::new(dimension.name().as_str())),
                        SkipReason::InvalidDimension {
                            dimension: dimension.name().clone(),
                        },
                    ));
                }
            }
        }

        let anchor = content.anchor().cloned().map(SuturaAnchor::into_domain);
        let description = match Description::parse(prose::fold_line_endings(content.description())) {
            Ok(description) => description,
            Err(cause) => {
                if strict {
                    return Err(DataHubError::Description { on: subject, cause });
                }
                skips.push(Skip::metric(
                    subject.clone(),
                    metric,
                    Some(ElementPath::new("description")),
                    SkipReason::InvalidMetricDescription,
                ));
                Description::default()
            }
        };

        match Metric::new(
            identity,
            model,
            content.measure().clone(),
            required_filters,
            time_column,
            grains,
            dimensions,
            anchor,
            description,
            // DataHub has no per-metric audience metadata today. The catalog applies its explicit
            // audience to this metric after conversion; absent preserves the historical open default.
            Audience::Open,
        ) {
            Ok(metric) => Ok(Some(metric)),
            Err(cause) if strict => Err(DataHubError::Inconsistent { cause }),
            // `Metric::new` refuses over the metric's own name (the time-bucket label) or over its
            // declared dimensions - a duplicated name or two dimensions sharing one label - so the
            // element path names the offender; any future cause this adapter does not yet know falls
            // back to a neutral path rather than mis-naming one.
            Err(cause) => {
                let element = match &cause {
                    InconsistentDefinitions::DuplicateDimension { dimension, .. } => dimension.as_str(),
                    InconsistentDefinitions::TwoDimensionsOneLabel { second, .. } => second.as_str(),
                    InconsistentDefinitions::MetricShadowsTimeBucket { .. } => "metric",
                    _ => "dimensions",
                };
                skips.push(Skip::metric(
                    subject,
                    metric,
                    Some(ElementPath::new(element)),
                    SkipReason::InvalidMetric,
                ));
                Ok(None)
            }
        }
    }

    /// Parses one identifier, mapping the domain refusal into this adapter's typed error.
    fn identifier<T>(
        raw: &str,
        parse: impl Fn(&str) -> Result<T, sutura_domain::model::InvalidIdentifier>,
        kind: &'static str,
        on: &str,
    ) -> Result<T, DataHubError> {
        parse(raw).map_err(|cause| DataHubError::Identifier {
            kind,
            value: raw.to_owned(),
            on: on.to_owned(),
            cause,
        })
    }
}

/// The model a dataset on `platform` over `table` is read as.
///
/// Its platform, then each part of its table path, `__` between them and `_` for every character a
/// model name refuses - `bigquery` and `acme-prod.sales.orders` read as
/// `bigquery__acme_prod__sales__orders`.
///
/// A name past [`MODEL_NAME_LIMIT`] keeps its first 54 characters, then `_` and eight hex digits
/// of the FNV-1a hash of the whole mapped name, so a long path still names a model a data system
/// keeps whole. A metric document names its model by this function's answer.
///
/// A function of the dataset alone, so reading another dataset never renames one. Two datasets it
/// maps to one name - two urns that differ only in their environment, only where a character
/// became `_`, or in a long tail whose hashes collide - are refused as one model declared twice by
/// `Definitions::assemble`.
#[must_use]
pub fn model_name(platform: &str, table: &str) -> String {
    let safe = |part: &str| -> String {
        part.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
            .collect()
    };
    let whole = core::iter::once(platform)
        .chain(table.split('.'))
        .map(safe)
        .collect::<Vec<_>>()
        .join("__");
    if whole.len() <= MODEL_NAME_LIMIT {
        return whole;
    }
    // ponytail: a 32-bit hash, so two long paths sharing a prefix collide about once in 2^32; a
    // collision is refused as a duplicate model rather than merged.
    let hash = whole.bytes().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    let kept: String = whole.chars().take(MODEL_NAME_LIMIT - 9).collect();
    format!("{kept}_{hash:08x}")
}

/// The longest name [`model_name`] gives: the domain's identifier limit, which a data system
/// truncates past rather than refuses.
pub const MODEL_NAME_LIMIT: usize = 63;
