//! The free mapping functions `http.rs`'s three paged reads call into: one entity document
//! (dataset, relationship or metric) into this crate's own aspect shape, or a [`Skip`] when
//! non-strict and the defect is below the whole entity. Split out of `http.rs` to keep that
//! file under the workspace's line cap - these are leaf functions with no state of their own.

use std::collections::BTreeSet;

use serde_json::Value;
use sutura_domain::catalog::StructuredPropertyName;
use sutura_domain::pinned::SkipEffect;

use super::{HttpReaderError, structured_properties};
use crate::document::{DatasetAspect, DatasetUrn, MetricAspect, RelationshipAspect};
use crate::{ElementPath, Platform, RawUrn, Skip, SkipReason, SkippedEntity};

const GLOSSARY_TERM_PREFIX: &str = "urn:li:glossaryTerm:";

/// The element a metric skip names when its answer label property is not text.
const ANSWER_LABEL_ELEMENT: &str = "answer_label";

/// A name that reaches the agent prompt: no control character and none of the invisible or
/// direction-changing code points [`sutura_domain::model::is_hidden_character`] names.
pub(super) fn is_shown(text: &str) -> bool {
    !text
        .chars()
        .any(|character| character.is_control() || sutura_domain::model::is_hidden_character(character))
}

/// Prose that reaches the agent prompt: [`is_shown`], except that every whitespace control
/// character is kept (`U+0009..U+000D` and `U+0085`, so a CRLF line ending stays).
///
/// Limit: the drop set is [`sutura_domain::model::is_hidden_character`]'s table, which is not
/// `Description::parse`'s. This drops `U+061C`, `U+2028`, `U+2029`, `U+2065` and `U+206A..U+206F`,
/// which `Description::parse` keeps, and it keeps `U+000B`, `U+000C`, `U+000D` and `U+0085`, which
/// `Description::parse` refuses. Both refuse `U+200C` and `U+200D`. An invisible code point outside
/// the table passes.
pub(super) fn is_shown_prose(text: &str) -> bool {
    !text.chars().any(|character| {
        (character.is_control() && !character.is_whitespace()) || sutura_domain::model::is_hidden_character(character)
    })
}

/// Splits a `dataset` URN (`urn:li:dataset:(urn:li:dataPlatform:<platform>,<name>,<ENV>)`) into its
/// platform and name segments. Mirrors [`DatasetUrn::parse`]'s own validation exactly - a platform
/// prefix, a non-empty name, and a third (environment) segment present - so a urn this accepts is
/// one `DatasetUrn::parse` would also accept, and a urn missing its environment segment is treated
/// as malformed rather than silently read as a two-segment urn. A platform holding a control
/// character or a code point [`is_shown`] refuses is malformed too, so the urn is stricter than
/// [`DatasetUrn::parse`] there.
pub(super) fn split_dataset_urn(urn: &str) -> Option<(String, String)> {
    let inner = urn.strip_prefix("urn:li:dataset:(")?.strip_suffix(')')?;
    let mut parts = inner.splitn(3, ',');
    let platform_urn = parts.next()?;
    let platform = platform_urn
        .strip_prefix("urn:li:dataPlatform:")
        .filter(|platform| is_shown(platform))?;
    let name = parts.next()?;
    if name.is_empty() || parts.next().is_none() {
        return None;
    }
    Some((platform.to_owned(), name.to_owned()))
}

/// `entity`'s own `urn` field, as the raw text a [`Skip`] can still point at (bounded, safe to log
/// via [`SkippedEntity::Unparsed`]) when nothing finer-grained could be parsed from it yet, or
/// [`SkippedEntity::NoUrn`] when the entity carries no `urn` field at all - told apart from
/// `Unparsed` so a report never shows a fabricated urn text standing in for an identity nothing
/// actually read. Shared by every harvest function below.
pub(super) fn urn_or_unparsed(entity: &Value) -> (Option<String>, SkippedEntity) {
    entity
        .get("urn")
        .and_then(Value::as_str)
        .map_or((None, SkippedEntity::NoUrn), |urn| {
            (Some(urn.to_owned()), SkippedEntity::Unparsed(RawUrn::new(urn)))
        })
}

/// Classify known exclusions before reading schema fields. Missing identity is still malformed.
pub(super) fn scoped_out(
    entity: &Value,
    filters: &crate::scope::ScopeFilters,
    scope: &super::DatasetPlatformScope,
) -> Option<Skip> {
    let raw = entity.get("urn").and_then(Value::as_str)?;
    let urn = DatasetUrn::parse(raw).ok()?;
    let platform = urn.platform()?;
    let allowed = scope.is_empty()
        || scope.iter().any(|(key, instances)| {
            key.as_str() == platform
                && (instances.is_empty()
                    || entity
                        .pointer("/dataPlatformInstance/value/instance")
                        .and_then(Value::as_str)
                        .is_some_and(|instance| super::query::instance_in_scope(instance, platform, instances)))
        });
    if allowed && filters.matches_urn(&urn) {
        return None;
    }
    let platform = Some(Platform::new(platform));
    let identity = SkippedEntity::Dataset(urn);
    Some(Skip::new(raw.to_owned(), identity, platform, None, SkipReason::OutOfScope))
}

/// One `dataset` entity into this crate's own [`DatasetAspect`] shape.
///
/// Graceful per `github.com/telekom/sutura#2138` part a: in non-strict mode (`strict: false`), a
/// missing/mistyped `urn`, an absent `schemaMetadata` aspect, a missing or non-array `fields` list,
/// or a field with no usable `fieldPath` each drop the SMALLEST unit that explains them - a bad field is dropped and the rest
/// of the dataset kept, the whole dataset only when its urn or its schema cannot be read at all -
/// and the drop is recorded as a [`Skip`] rather than silently reducing the record. `strict: true`
/// still refuses on the first such defect, exactly as before. See
/// [`super::HttpAspectReader::read_datasets`] for what is and is not measured here.
pub(super) fn harvest_dataset_named(
    entity: &Value,
    read: &mut BTreeSet<String>,
    strict: bool,
    skips: &mut Vec<Skip>,
    term_names: &std::collections::BTreeMap<String, String>,
) -> Result<Option<DatasetAspect>, HttpReaderError> {
    const ENTITY: &str = "dataset";
    macro_rules! skip_or_refuse {
        ($element:expr, $reason:expr) => {{
            let (urn, skip_entity) = urn_or_unparsed(entity);
            let platform = urn.as_deref().and_then(split_dataset_urn).map(|(platform, _)| platform);
            if strict {
                return Err(HttpReaderError::UnexpectedShape {
                    entity: ENTITY,
                    field: $element,
                    urn: urn.as_deref().map(RawUrn::new),
                    platform: platform.clone().map(Platform::new),
                    endpoint: None,
                });
            }
            let label = urn.clone().unwrap_or_else(|| skip_entity.to_string());
            skips.push(Skip::new(
                label,
                skip_entity,
                platform.map(Platform::new),
                Some(ElementPath::new($element)),
                $reason,
            ));
            return Ok(None);
        }};
    }
    let Some(urn) = entity.get("urn").and_then(Value::as_str) else {
        skip_or_refuse!(
            "urn",
            SkipReason::MalformedEntity {
                entity: ENTITY,
                field: "urn",
                effect: SkipEffect::DatasetLeftOut,
            }
        );
    };
    let Some((platform, table)) = split_dataset_urn(urn) else {
        skip_or_refuse!(
            "urn",
            SkipReason::MalformedEntity {
                entity: ENTITY,
                field: "urn",
                effect: SkipEffect::DatasetLeftOut,
            }
        );
    };
    let Some(schema) = entity.get("schemaMetadata") else {
        skip_or_refuse!("schemaMetadata.value.fields", SkipReason::NoSchema);
    };
    let Some(fields) = schema
        .get("value")
        .and_then(|value| value.get("fields"))
        .and_then(Value::as_array)
    else {
        skip_or_refuse!(
            "schemaMetadata.value.fields",
            SkipReason::MalformedEntity {
                entity: ENTITY,
                field: "schemaMetadata.value.fields",
                effect: SkipEffect::DatasetLeftOut,
            }
        );
    };
    let mut columns = Vec::with_capacity(fields.len());
    // `nativeDataType`/`description` are both per-field optional - a field carrying neither
    // contributes no entry, which is what makes `column_metadata` empty rather than aspirational
    // for a schema nobody has annotated at the column level.
    let mut column_metadata = serde_json::Map::new();
    let mut primary_key = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let Some(path) = field.get("fieldPath").and_then(Value::as_str) else {
            if strict {
                return Err(HttpReaderError::UnexpectedShape {
                    entity: ENTITY,
                    field: "schemaMetadata.value.fields[].fieldPath",
                    urn: Some(RawUrn::new(urn)),
                    platform: Some(Platform::new(&platform)),
                    endpoint: None,
                });
            }
            skips.push(Skip::new(
                urn.to_owned(),
                SkippedEntity::Dataset(DatasetUrn::parse(urn).unwrap_or_else(|_| DatasetUrn::derive(&platform, &table))),
                Some(Platform::new(&platform)),
                Some(ElementPath::new(format!("schemaMetadata.value.fields[{index}].fieldPath"))),
                SkipReason::MalformedEntity {
                    entity: ENTITY,
                    field: "fieldPath",
                    effect: SkipEffect::DatasetDegraded,
                },
            ));
            continue;
        };
        // Keep the wire path and its metadata associated until conversion knows whether this
        // dataset is bound. A sourceful model must see precisely the identifier DataHub supplied.
        columns.push(path.to_owned());
        if let Some(metadata) = schema_field_metadata(field, term_names) {
            drop(column_metadata.insert(path.to_owned(), Value::Object(metadata)));
        }
        if field.get("isPartOfKey").and_then(Value::as_bool) == Some(true) {
            primary_key.push(Value::String(path.to_owned()));
        }
    }
    super::facets::declared_primary_keys(entity, &columns, &mut primary_key);
    // Absent prose is an empty description rather than a refusal: `datasetProperties` may be absent
    // on a dataset nobody has annotated, and this adapter's own `Description::parse` accepts empty.
    let description = dataset_description(entity);
    let tags = dataset_tags(entity);
    let terms = display_term_names(
        glossary_urns(
            entity
                .get("glossaryTerms")
                .and_then(|aspect| aspect.get("value"))
                .and_then(|value| value.get("terms")),
        ),
        term_names,
    );
    apply_editable_fields(entity, &mut column_metadata, &columns, term_names);
    read.insert(urn.to_owned());
    let mut document = serde_json::Map::new();
    drop(document.insert(String::from("urn"), Value::String(urn.to_owned())));
    drop(document.insert(String::from("table"), Value::String(table)));
    drop(document.insert(String::from("platform"), Value::String(platform)));
    drop(document.insert(String::from("columns"), Value::from(columns)));
    drop(document.insert(String::from("description"), Value::String(description)));
    drop(document.insert(String::from("column_metadata"), Value::Object(column_metadata)));
    drop(document.insert(String::from("primary_key"), Value::Array(primary_key)));
    drop(document.insert(String::from("tags"), Value::from(tags)));
    drop(document.insert(String::from("terms"), Value::from(terms)));
    serde_json::from_value(Value::Object(document))
        .map(Some)
        .map_err(|cause| HttpReaderError::NotTheCanonicalShape { entity: ENTITY, cause })
}

#[cfg(test)]
pub(super) fn harvest_dataset(
    entity: &Value,
    read: &mut BTreeSet<String>,
    strict: bool,
    skips: &mut Vec<Skip>,
) -> Result<Option<DatasetAspect>, HttpReaderError> {
    harvest_dataset_named(entity, read, strict, skips, &std::collections::BTreeMap::new())
}
pub(super) fn glossary_term_urns(entity: &Value) -> Vec<String> {
    let mut urns = glossary_urns(
        entity
            .get("glossaryTerms")
            .and_then(|aspect| aspect.get("value"))
            .and_then(|value| value.get("terms")),
    );
    if let Some(fields) = entity
        .get("schemaMetadata")
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get("fields"))
        .and_then(Value::as_array)
    {
        urns.extend(
            fields
                .iter()
                .flat_map(|field| glossary_urns(field.get("glossaryTerms").and_then(|aspect| aspect.get("terms")))),
        );
    }
    if let Some(fields) = entity
        .get("editableSchemaMetadata")
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get("editableSchemaFieldInfo"))
        .and_then(Value::as_array)
    {
        urns.extend(
            fields
                .iter()
                .flat_map(|field| glossary_urns(field.get("glossaryTerms").and_then(|aspect| aspect.get("terms")))),
        );
    }
    urns
}

fn glossary_urns(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("urn").and_then(Value::as_str))
        .filter(|urn| {
            urn.strip_prefix(GLOSSARY_TERM_PREFIX)
                .is_some_and(|key| !key.is_empty() && is_shown(urn))
        })
        .map(str::to_owned)
        .collect()
}

fn display_term_names(terms: Vec<String>, names: &std::collections::BTreeMap<String, String>) -> Vec<String> {
    terms
        .into_iter()
        .map(|urn| {
            let key = urn.strip_prefix(GLOSSARY_TERM_PREFIX).unwrap_or(&urn);
            names
                .get(&urn)
                .map_or_else(|| key.to_owned(), |name| format!("{name} ({key})"))
        })
        .collect()
}

fn schema_field_metadata(
    field: &Value,
    term_names: &std::collections::BTreeMap<String, String>,
) -> Option<serde_json::Map<String, Value>> {
    let data_type = field
        .get("nativeDataType")
        .and_then(Value::as_str)
        .filter(|text| is_shown(text));
    let description = field.get("description").and_then(Value::as_str);
    let tags: Vec<_> = tag_names(field.get("globalTags").and_then(|aspect| aspect.get("tags")))
        .into_iter()
        .map(Value::String)
        .collect();
    let terms = display_term_names(
        glossary_urns(field.get("glossaryTerms").and_then(|aspect| aspect.get("terms"))),
        term_names,
    );
    let nullable = field.get("nullable").and_then(Value::as_bool);
    if data_type.is_none() && description.is_none() && tags.is_empty() && terms.is_empty() && nullable.is_none() {
        return None;
    }
    let mut entry = serde_json::Map::new();
    if let Some(data_type) = data_type {
        drop(entry.insert(String::from("data_type"), Value::String(data_type.to_owned())));
    }
    if let Some(description) = description {
        drop(entry.insert(String::from("description"), Value::String(description.to_owned())));
    }
    if let Some(nullable) = nullable {
        drop(entry.insert(String::from("nullable"), Value::Bool(nullable)));
    }
    drop(entry.insert(String::from("tags"), Value::Array(tags)));
    drop(entry.insert(String::from("terms"), Value::from(terms)));
    Some(entry)
}

fn dataset_description(entity: &Value) -> String {
    entity
        .get("editableDatasetProperties")
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get("description"))
        .and_then(Value::as_str)
        .or_else(|| {
            entity
                .get("datasetProperties")
                .and_then(|aspect| aspect.get("value"))
                .and_then(|value| value.get("description"))
                .and_then(Value::as_str)
        })
        .unwrap_or_default()
        .to_owned()
}

fn dataset_tags(entity: &Value) -> Vec<String> {
    tag_names(
        entity
            .get("globalTags")
            .and_then(|aspect| aspect.get("value"))
            .and_then(|value| value.get("tags")),
    )
    .into_iter()
    .map(|name| format!("urn:li:tag:{name}"))
    .collect()
}

fn tag_names(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("tag").and_then(Value::as_str))
        .filter_map(|urn| urn.strip_prefix("urn:li:tag:"))
        .filter(|name| !name.is_empty() && is_shown(name))
        .map(str::to_owned)
        .collect()
}

fn apply_editable_fields(
    entity: &Value,
    metadata: &mut serde_json::Map<String, Value>,
    columns: &[String],
    term_names: &std::collections::BTreeMap<String, String>,
) {
    let Some(fields) = entity
        .get("editableSchemaMetadata")
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get("editableSchemaFieldInfo"))
        .and_then(Value::as_array)
    else {
        return;
    };
    for field in fields {
        let Some(path) = field.get("fieldPath").and_then(Value::as_str) else {
            continue;
        };
        if !columns.iter().any(|column| column == path) {
            continue;
        }
        let Some(entry) = metadata
            .entry(path.to_owned())
            .or_insert_with(|| Value::Object(serde_json::Map::new()))
            .as_object_mut()
        else {
            continue;
        };
        if let Some(description) = field.get("description").and_then(Value::as_str) {
            drop(entry.insert(String::from("description"), Value::String(description.to_owned())));
        }
        let mut tags = entry.get("tags").and_then(Value::as_array).cloned().unwrap_or_default();
        tags.extend(
            tag_names(field.get("globalTags").and_then(|aspect| aspect.get("tags")))
                .into_iter()
                .map(Value::String),
        );
        let terms = entry.get("terms").and_then(Value::as_array).cloned().unwrap_or_default();
        let terms = terms
            .into_iter()
            .chain(
                display_term_names(
                    glossary_urns(field.get("glossaryTerms").and_then(|aspect| aspect.get("terms"))),
                    term_names,
                )
                .into_iter()
                .map(Value::String),
            )
            .collect();
        drop(entry.insert(String::from("tags"), Value::Array(tags)));
        drop(entry.insert(String::from("terms"), Value::Array(terms)));
    }
}

pub(super) fn owner_urns(entity: &Value, users: bool, groups: bool) -> Vec<String> {
    entity
        .get("ownership")
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get("owners"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|owner| owner.get("owner").and_then(Value::as_str))
        .filter(|urn| (users && urn.starts_with("urn:li:corpuser:")) || (groups && urn.starts_with("urn:li:corpGroup:")))
        .map(String::from)
        .collect()
}

pub(super) fn apply_owners(
    entity: &Value,
    dataset: &mut DatasetAspect,
    users: bool,
    groups: bool,
    profiles: &std::collections::BTreeMap<String, String>,
    skips: &mut Vec<Skip>,
) {
    if !users && !groups {
        return;
    }
    let owners = entity
        .get("ownership")
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get("owners"))
        .and_then(Value::as_array);
    let Some(owners) = owners else { return };
    let mut retained = Vec::new();
    let mut withheld = 0;
    for owner in owners {
        let Some(urn) = owner.get("owner").and_then(Value::as_str) else {
            continue;
        };
        let (prefix, allowed) = match urn {
            urn if urn.starts_with("urn:li:corpGroup:") => ("urn:li:corpGroup:", groups),
            urn if urn.starts_with("urn:li:corpuser:") => ("urn:li:corpuser:", users),
            _ => continue,
        };
        let Some(key) = urn.strip_prefix(prefix).filter(|key| !key.is_empty() && is_shown(key)) else {
            continue;
        };
        if !allowed {
            withheld += 1;
            continue;
        }
        let ownership_type = owner
            .get("typeUrn")
            .and_then(Value::as_str)
            .and_then(|urn| urn.rsplit_once(':').map(|(_, kind)| kind))
            .or_else(|| owner.get("type").and_then(Value::as_str))
            .filter(|kind| !kind.is_empty() && kind.len() <= 128 && is_shown(kind))
            .unwrap_or("UNKNOWN");
        let label = profiles
            .get(urn)
            .map_or_else(|| key.to_owned(), |name| format!("{key} ({name})"));
        retained.push(format!("{label} ({ownership_type})"));
    }
    dataset.set_owners(retained);
    for _ in 0..withheld {
        skips.push(Skip::dataset(
            dataset.table().to_owned(),
            dataset,
            Some(ElementPath::new("ownership")),
            SkipReason::OwnerWithheld { count: 1 },
        ));
    }
}

/// One array field expected to hold exactly one string. `DataHub`'s `fromColumns`/`toColumns` are
/// arrays; this crate represents one column per relationship side, so more than one is refused.
/// `endpoint_urn` is the relationship side's already-resolved dataset urn, carried as `endpoint` on
/// refusal since `value` here is the relationship element, not the dataset itself - `urn` names the
/// owning `semanticModel` entity instead, so the two are never confused.
fn one_column(
    value: &Value,
    field: &'static str,
    endpoint_urn: &str,
    semantic_model_urn: Option<&str>,
) -> Result<String, HttpReaderError> {
    value
        .get(field)
        .and_then(Value::as_array)
        .filter(|columns| columns.len() == 1)
        .and_then(|columns| columns.first())
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| HttpReaderError::UnexpectedShape {
            entity: "semanticModel",
            field,
            urn: semantic_model_urn.map(RawUrn::new),
            platform: split_dataset_urn(endpoint_urn).map(|(platform, _)| Platform::new(platform)),
            endpoint: Some(RawUrn::new(endpoint_urn)),
        })
}

/// A dataset URN field (`from`/`to`) reduced to the model name this crate's own [`RelationshipAspect`]
/// names its endpoints by - the model the catalog reads from exactly this urn - alongside the parsed
/// [`DatasetUrn`] itself, since `crate::model_name` is lossy and cannot be parsed back into it. Any
/// urn this read did not return, on any platform or env, is
/// [`HttpReaderError::EndpointNotADatasetRead`].
/// A relationship endpoint's derived model name alongside its parsed [`DatasetUrn`].
pub(super) type EndpointModel = (String, DatasetUrn);

pub(super) fn one_endpoint(
    value: &Value,
    field: &'static str,
    read: &BTreeSet<String>,
    semantic_model_urn: Option<&str>,
) -> Result<EndpointModel, HttpReaderError> {
    let urn = value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| HttpReaderError::UnexpectedShape {
            entity: "semanticModel",
            field,
            urn: semantic_model_urn.map(RawUrn::new),
            platform: None,
            endpoint: None,
        })?;
    let (platform, name) = split_dataset_urn(urn).ok_or_else(|| HttpReaderError::UnexpectedShape {
        entity: "semanticModel",
        field,
        urn: semantic_model_urn.map(RawUrn::new),
        platform: None,
        endpoint: Some(RawUrn::new(urn)),
    })?;
    if !read.contains(urn) {
        return Err(HttpReaderError::EndpointNotADatasetRead {
            field,
            urn: urn.to_owned(),
        });
    }
    let model = crate::model_name(&platform, &name);
    let parsed = DatasetUrn::parse(urn).map_err(|_cause| HttpReaderError::UnexpectedShape {
        entity: "semanticModel",
        field,
        urn: semantic_model_urn.map(RawUrn::new),
        platform: Some(Platform::new(platform.clone())),
        endpoint: Some(RawUrn::new(urn)),
    })?;
    Ok((model, parsed))
}

/// `ERModelRelationshipCardinality`'s screaming-case wire spelling into the lowercase spelling
/// `crate::document::Cardinality`'s `Deserialize` accepts - `document.rs`'s own header is explicit
/// that its shapes are this adapter's canonical statement and not `DataHub`'s literal wire spelling.
fn map_cardinality(raw: &str) -> Option<&'static str> {
    match raw {
        "ONE_ONE" => Some("one_one"),
        "ONE_N" => Some("one_n"),
        "N_ONE" => Some("n_one"),
        "N_N" => Some("n_n"),
        _ => None,
    }
}

/// One relationship element out of a `semanticModel` entity's
/// `semanticModelInfo.value.relationships[]` array, into this crate's own [`RelationshipAspect`]
/// shape.
///
/// Graceful per `github.com/telekom/sutura#2138` part a: in non-strict mode, an endpoint naming a
/// dataset urn this read did not return, a relationship side carrying more than one column, or an
/// unmapped cardinality each drop the WHOLE relationship (its two endpoints are not independently
/// useful halves the way a dataset's fields are) and record one [`Skip`] naming whichever endpoint
/// urns had already resolved. `strict: true` still refuses on the first such defect, exactly as
/// before. See [`super::HttpAspectReader::read_relationships`] for what is and is not measured here.
pub(super) fn harvest_relationship(
    relationship: &Value,
    read: &BTreeSet<String>,
    strict: bool,
    skips: &mut Vec<Skip>,
    semantic_model_urn: Option<&str>,
) -> Result<Option<RelationshipAspect>, HttpReaderError> {
    const ENTITY: &str = "semanticModel";
    const NAME_FIELD: &str = "semanticModelInfo.value.relationships[].name";
    let name = match relationship.get("name").and_then(Value::as_str) {
        Some(name) => name,
        None if !strict => {
            let skip_entity = SkippedEntity::Relationship { from: None, to: None };
            skips.push(Skip::new(
                skip_entity.to_string(),
                skip_entity,
                None,
                Some(ElementPath::new(NAME_FIELD)),
                SkipReason::MalformedEntity {
                    entity: ENTITY,
                    field: NAME_FIELD,
                    effect: SkipEffect::OtherElementLeftOut,
                },
            ));
            return Ok(None);
        }
        None => {
            return Err(HttpReaderError::UnexpectedShape {
                entity: ENTITY,
                field: NAME_FIELD,
                urn: semantic_model_urn.map(RawUrn::new),
                platform: None,
                endpoint: None,
            });
        }
    };
    let mut from_urn: Option<DatasetUrn> = None;
    let mut to_urn: Option<DatasetUrn> = None;

    macro_rules! skip_relationship {
        ($field:expr, $reason:expr) => {{
            skips.push(Skip::new(
                name.to_owned(),
                SkippedEntity::Relationship {
                    from: from_urn.clone(),
                    to: to_urn.clone(),
                },
                None,
                Some(ElementPath::new($field)),
                $reason,
            ));
            return Ok(None);
        }};
    }

    let (from_model, from_dataset_urn) = match one_endpoint(relationship, "from", read, semantic_model_urn) {
        Ok(endpoint) => endpoint,
        Err(HttpReaderError::EndpointNotADatasetRead { field, urn }) if !strict => {
            skip_relationship!(field, SkipReason::DanglingRelationshipEndpoint { field, urn })
        }
        Err(HttpReaderError::UnexpectedShape { field, .. }) if !strict => {
            skip_relationship!(
                field,
                SkipReason::MalformedEntity {
                    entity: ENTITY,
                    field,
                    effect: SkipEffect::OtherElementLeftOut
                }
            )
        }
        Err(cause) => return Err(cause),
    };
    let from_urn_str = from_dataset_urn.as_str().to_owned();
    from_urn = Some(from_dataset_urn);
    let from_column = match one_column(relationship, "fromColumns", &from_urn_str, semantic_model_urn) {
        Ok(column) => column,
        Err(HttpReaderError::UnexpectedShape { field, .. }) if !strict => {
            skip_relationship!(
                field,
                SkipReason::MalformedEntity {
                    entity: ENTITY,
                    field,
                    effect: SkipEffect::OtherElementLeftOut
                }
            )
        }
        Err(cause) => return Err(cause),
    };
    let (to_model, to_dataset_urn) = match one_endpoint(relationship, "to", read, semantic_model_urn) {
        Ok(endpoint) => endpoint,
        Err(HttpReaderError::EndpointNotADatasetRead { field, urn }) if !strict => {
            skip_relationship!(field, SkipReason::DanglingRelationshipEndpoint { field, urn })
        }
        Err(HttpReaderError::UnexpectedShape { field, .. }) if !strict => {
            skip_relationship!(
                field,
                SkipReason::MalformedEntity {
                    entity: ENTITY,
                    field,
                    effect: SkipEffect::OtherElementLeftOut
                }
            )
        }
        Err(cause) => return Err(cause),
    };
    let to_urn_str = to_dataset_urn.as_str().to_owned();
    to_urn = Some(to_dataset_urn);
    let to_column = match one_column(relationship, "toColumns", &to_urn_str, semantic_model_urn) {
        Ok(column) => column,
        Err(HttpReaderError::UnexpectedShape { field, .. }) if !strict => {
            skip_relationship!(
                field,
                SkipReason::MalformedEntity {
                    entity: ENTITY,
                    field,
                    effect: SkipEffect::OtherElementLeftOut
                }
            )
        }
        Err(cause) => return Err(cause),
    };
    let cardinality = match relationship.get("cardinality").and_then(Value::as_str) {
        None => None,
        Some(raw) => match map_cardinality(raw) {
            Some(mapped) => Some(mapped),
            None if !strict => skip_relationship!(
                "cardinality",
                SkipReason::MalformedEntity {
                    entity: ENTITY,
                    field: "cardinality",
                    effect: SkipEffect::OtherElementLeftOut,
                }
            ),
            None => {
                return Err(HttpReaderError::UnexpectedShape {
                    entity: ENTITY,
                    field: "semanticModelInfo.value.relationships[].cardinality",
                    urn: semantic_model_urn.map(RawUrn::new),
                    platform: None,
                    endpoint: from_urn.as_ref().map(|urn| RawUrn::new(urn.as_str())),
                });
            }
        },
    };
    let mut document = serde_json::Map::new();
    drop(document.insert(String::from("name"), Value::String(name.to_owned())));
    drop(document.insert(String::from("from_model"), Value::String(from_model)));
    drop(document.insert(String::from("from_column"), Value::String(from_column)));
    drop(document.insert(String::from("to_model"), Value::String(to_model)));
    drop(document.insert(String::from("to_column"), Value::String(to_column)));
    if let Some(cardinality) = cardinality {
        drop(document.insert(String::from("cardinality"), Value::String(String::from(cardinality))));
    }
    let aspect: RelationshipAspect = serde_json::from_value(Value::Object(document))
        .map_err(|cause| HttpReaderError::NotTheCanonicalShape { entity: ENTITY, cause })?;
    Ok(Some(aspect.with_urns(from_urn, to_urn)))
}

/// The first value of the first structured property on `entity` whose urn `matches`. The order is
/// the order `DataHub` serves the properties in.
fn first_value(entity: &Value, matches: impl Fn(&str) -> bool) -> Option<&Value> {
    entity
        .get("structuredProperties")
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get("properties"))
        .and_then(Value::as_array)?
        .iter()
        .find(|candidate| candidate.get("propertyUrn").and_then(Value::as_str).is_some_and(&matches))?
        .get("values")
        .and_then(Value::as_array)?
        .first()
}

/// One `metric` entity into this crate's own [`MetricAspect`] shape - the mapping
/// `tests/provisioned.rs`'s `harvest` wrote out first, moved into the library it was always meant to
/// belong to. `property` is the deployment-declared qualified name a structured property is
/// registered under; a property whose urn does not end with it is not this deployment's metric
/// document and is left unread, the same way a metric with none stays a promotion candidate.
///
/// Graceful per `github.com/telekom/sutura#2138` part a: in non-strict mode, a metric with no
/// `metricInfo` (or none of the fields a measure needs out of it) drops the whole metric - there is
/// no smaller unit a metric degrades to - and records one [`Skip`]. `strict: true` still refuses on
/// the first such defect, exactly as before.
///
/// `answer_label` names a second structured property, matched exactly. The name and the served urn
/// may each carry the `urn:li:structuredProperty:` prefix, and match when what is left is equal.
/// Its first value is read as text and left unparsed, for [`crate::DataHubCatalog`] to parse. A
/// first value that is not text drops the metric like a missing `metricInfo`. A metric with no
/// `sutura` property is never converted, so its label is not read.
pub(super) fn harvest_metric(
    entity: &Value,
    property: &str,
    answer_label: Option<&StructuredPropertyName>,
    strict: bool,
    skips: &mut Vec<Skip>,
) -> Result<Option<MetricAspect>, HttpReaderError> {
    const ENTITY: &str = "metric";
    macro_rules! skip_or_refuse {
        ($field:expr, $reason:expr) => {{
            let (urn, skip_entity) = urn_or_unparsed(entity);
            if strict {
                return Err(HttpReaderError::UnexpectedShape {
                    entity: ENTITY,
                    field: $field,
                    urn: urn.as_deref().map(RawUrn::new),
                    platform: None,
                    endpoint: None,
                });
            }
            skips.push(Skip::new(
                urn.unwrap_or_else(|| String::from("<missing urn>")),
                skip_entity,
                None,
                Some(ElementPath::new($field)),
                $reason,
            ));
            return Ok(None);
        }};
    }
    let Some(urn) = entity.get("urn").and_then(Value::as_str) else {
        skip_or_refuse!(
            "urn",
            SkipReason::MalformedEntity {
                entity: ENTITY,
                field: "urn",
                effect: SkipEffect::OtherElementLeftOut,
            }
        );
    };
    let Some(info) = entity.get("metricInfo").and_then(|aspect| aspect.get("value")) else {
        skip_or_refuse!(
            "metricInfo.value",
            SkipReason::MalformedEntity {
                entity: ENTITY,
                field: "metricInfo.value",
                effect: SkipEffect::OtherElementLeftOut,
            }
        );
    };
    let Some(name) = info.get("name").and_then(Value::as_str) else {
        skip_or_refuse!(
            "metricInfo.value.name",
            SkipReason::MalformedEntity {
                entity: ENTITY,
                field: "metricInfo.value.name",
                effect: SkipEffect::OtherElementLeftOut,
            }
        );
    };
    let Some(dialect_entry) = info
        .get("expression")
        .and_then(|expression| expression.get("dialects"))
        .and_then(Value::as_array)
        .and_then(|dialects| dialects.first())
    else {
        skip_or_refuse!(
            "metricInfo.value.expression.dialects[0]",
            SkipReason::MalformedEntity {
                entity: ENTITY,
                field: "metricInfo.value.expression.dialects[0]",
                effect: SkipEffect::OtherElementLeftOut,
            }
        );
    };
    let Some(dialect) = dialect_entry.get("dialect").and_then(Value::as_str) else {
        skip_or_refuse!(
            "dialects[0].dialect",
            SkipReason::MalformedEntity {
                entity: ENTITY,
                field: "dialects[0].dialect",
                effect: SkipEffect::OtherElementLeftOut,
            }
        );
    };
    let Some(expression) = dialect_entry.get("expression").and_then(Value::as_str) else {
        skip_or_refuse!(
            "dialects[0].expression",
            SkipReason::MalformedEntity {
                entity: ENTITY,
                field: "dialects[0].expression",
                effect: SkipEffect::OtherElementLeftOut,
            }
        );
    };
    let sutura_scalar = first_value(entity, |urn| urn.ends_with(property))
        .and_then(|first| first.get("string"))
        .and_then(Value::as_str);
    // A metric with no content is never converted, so its label is not read.
    let label_value = answer_label.filter(|_| sutura_scalar.is_some()).and_then(|name| {
        first_value(entity, |urn| {
            structured_properties::key(urn) == structured_properties::key(name.as_str())
        })
    });
    let label = label_value.and_then(|first| first.get("string")).and_then(Value::as_str);
    if label_value.is_some() && label.is_none() {
        skip_or_refuse!(
            ANSWER_LABEL_ELEMENT,
            SkipReason::MalformedEntity {
                entity: ENTITY,
                field: ANSWER_LABEL_ELEMENT,
                effect: SkipEffect::OtherElementLeftOut,
            }
        );
    }
    let mut document = serde_json::Map::new();
    drop(document.insert(String::from("urn"), Value::String(urn.to_owned())));
    drop(document.insert(String::from("name"), Value::String(name.to_owned())));
    drop(document.insert(String::from("dialect"), Value::String(dialect.to_owned())));
    drop(document.insert(String::from("expression"), Value::String(expression.to_owned())));
    if let Some(scalar) = sutura_scalar {
        drop(document.insert(String::from("sutura"), serde_json::json!({ "string_value": scalar })));
    }
    if let Some(text) = label {
        drop(document.insert(String::from("answer_label"), Value::String(text.to_owned())));
    }
    serde_json::from_value(Value::Object(document))
        .map(Some)
        .map_err(|cause| HttpReaderError::NotTheCanonicalShape { entity: ENTITY, cause })
}
