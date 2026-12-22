//! A dataset's `upstreamLineage` and `siblings` aspects, read into the domain's [`Lineage`] and
//! [`Siblings`].
//!
//! An upstream or sibling is named by the derivation every dataset's own model name comes from
//! ([`crate::model_name`]), so one outside the loaded scope still reads as a name. A malformed edge
//! is refused under `strict` and otherwise skipped and reported - one bad edge never costs the
//! dataset, and never passes unmentioned.

use serde_json::Value;
use sutura_domain::catalog::{
    ColumnLineage, Confidence, DataHubPlatform, Lineage, LineageField, LineageKind, Sibling, Siblings, UpstreamModel,
};
use sutura_domain::model::{MetadataColumnName, ModelName};
use sutura_domain::pinned::SkipEffect;

use super::HttpReaderError;
use super::harvest::split_dataset_urn;
use crate::document::DatasetAspect;
use crate::{ElementPath, Platform, RawUrn, Skip, SkipReason};

const ENTITY: &str = "dataset";
const UPSTREAMS: &str = "upstreamLineage.value.upstreams[]";
const FINE_GRAINED: &str = "upstreamLineage.value.fineGrainedLineages[]";
const PRIMARY: &str = "siblings.value.primary";
const SIBLINGS: &str = "siblings.value.siblings[]";
type Links = (Lineage, Siblings);
type FieldRef<'a> = (&'a str, &'a str);

const SCHEMA_FIELD_PREFIX: &str = "urn:li:schemaField:(";

/// Which of the two aspects a deployment reads. Both on unless it switches one off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LinkPolicy {
    pub(super) lineage: bool,
    pub(super) siblings: bool,
}

impl LinkPolicy {
    pub(super) const ALL: Self = Self {
        lineage: true,
        siblings: true,
    };
}

struct Defects<'a> {
    dataset: &'a DatasetAspect,
    strict: bool,
    skips: &'a mut Vec<Skip>,
}

impl Defects<'_> {
    fn record(&mut self, field: &'static str) -> Result<(), HttpReaderError> {
        if self.strict {
            return Err(HttpReaderError::UnexpectedShape {
                entity: ENTITY,
                field,
                urn: Some(RawUrn::new(self.dataset.urn().as_str())),
                platform: Some(Platform::new(self.dataset.platform())),
                endpoint: None,
            });
        }
        self.skips.push(Skip::dataset(
            self.dataset.table().to_owned(),
            self.dataset,
            Some(ElementPath::new(field)),
            SkipReason::MalformedEntity {
                entity: ENTITY,
                field,
                effect: SkipEffect::DatasetDegraded,
            },
        ));
        Ok(())
    }
}

pub(super) fn read(
    entity: &Value,
    dataset: &DatasetAspect,
    policy: LinkPolicy,
    strict: bool,
    skips: &mut Vec<Skip>,
) -> Result<Links, HttpReaderError> {
    let mut defects = Defects { dataset, strict, skips };
    let lineage = if policy.lineage {
        lineage(entity, &mut defects)?
    } else {
        Lineage::default()
    };
    let siblings = if policy.siblings {
        siblings(entity, &mut defects)?
    } else {
        Siblings::default()
    };
    Ok((lineage, siblings))
}

fn elements(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn lineage(entity: &Value, defects: &mut Defects<'_>) -> Result<Lineage, HttpReaderError> {
    let Some(value) = entity.pointer("/upstreamLineage/value") else {
        return Ok(Lineage::default());
    };
    let mut upstreams = Vec::new();
    for edge in elements(value.get("upstreams")) {
        match upstream(edge) {
            Some(upstream) => upstreams.push(upstream),
            None => defects.record(UPSTREAMS)?,
        }
    }
    let own = defects.dataset.urn().as_str().to_owned();
    let mut columns = Vec::new();
    for edge in elements(value.get("fineGrainedLineages")) {
        match column_lineage(edge, &own) {
            Some(column) => columns.push(column),
            None => defects.record(FINE_GRAINED)?,
        }
    }
    Ok(Lineage::new(upstreams, columns))
}

fn upstream(edge: &Value) -> Option<UpstreamModel> {
    let kind = match edge.get("type")?.as_str()? {
        "COPY" => LineageKind::Copy,
        "VIEW" => LineageKind::View,
        "TRANSFORMED" => LineageKind::Transformed,
        _ => return None,
    };
    Some(UpstreamModel::new(model_of(edge.get("dataset")?.as_str()?)?, kind))
}

fn column_lineage(edge: &Value, own: &str) -> Option<ColumnLineage> {
    let downstreams = field_refs(edge.get("downstreams"))?
        .into_iter()
        .map(|(dataset, path)| if dataset == own { column_name(path) } else { None })
        .collect::<Option<Vec<_>>>()
        .filter(|downstreams| !downstreams.is_empty())?;
    let upstreams = field_refs(edge.get("upstreams"))?
        .into_iter()
        .map(|(dataset, path)| Some(LineageField::new(model_of(dataset)?, column_name(path)?)))
        .collect::<Option<Vec<_>>>()?;
    let confidence = match edge.get("confidenceScore") {
        None | Some(Value::Null) => None,
        Some(score) => Some(Confidence::parse(score.as_f64()?).ok()?),
    };
    Some(ColumnLineage::new(downstreams, upstreams, confidence))
}

/// Every `urn:li:schemaField:(<dataset urn>,<field path>)` of an array, or `None` when any element
/// is not one. Absent is an empty list.
fn field_refs(value: Option<&Value>) -> Option<Vec<FieldRef<'_>>> {
    elements(value)
        .iter()
        .map(|element| schema_field(element.as_str()?))
        .collect()
}

/// Splits a schema-field urn at the comma that closes its dataset urn, which carries commas and
/// parentheses of its own.
fn schema_field(raw: &str) -> Option<FieldRef<'_>> {
    let inner = raw.strip_prefix(SCHEMA_FIELD_PREFIX)?.strip_suffix(')')?;
    let mut depth = 0_usize;
    for (index, character) in inner.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => return Some((inner.get(..index)?, inner.get(index + 1..)?)),
            _ => {}
        }
    }
    None
}

fn column_name(path: &str) -> Option<MetadataColumnName> {
    let decoded = crate::avro_field_path::decode(path).unwrap_or_else(|_| path.to_owned());
    MetadataColumnName::parse(decoded).ok()
}

fn model_of(dataset_urn: &str) -> Option<ModelName> {
    named(dataset_urn).map(|(model, _platform)| model)
}

fn named(dataset_urn: &str) -> Option<(ModelName, String)> {
    let (platform, name) = split_dataset_urn(dataset_urn)?;
    let model = ModelName::parse(crate::model_name(&platform, &name)).ok()?;
    Some((model, platform))
}

fn siblings(entity: &Value, defects: &mut Defects<'_>) -> Result<Siblings, HttpReaderError> {
    let Some(value) = entity.pointer("/siblings/value") else {
        return Ok(Siblings::default());
    };
    let primary = if let Some(primary) = value.get("primary").and_then(Value::as_bool) {
        primary
    } else {
        defects.record(PRIMARY)?;
        false
    };
    let mut members = Vec::new();
    for urn in elements(value.get("siblings")) {
        match urn.as_str().and_then(sibling) {
            Some(sibling) => members.push(sibling),
            None => defects.record(SIBLINGS)?,
        }
    }
    Ok(Siblings::new(primary, members))
}

fn sibling(dataset_urn: &str) -> Option<Sibling> {
    let (model, platform) = named(dataset_urn)?;
    Some(Sibling::new(model, DataHubPlatform::parse(platform).ok()?))
}
