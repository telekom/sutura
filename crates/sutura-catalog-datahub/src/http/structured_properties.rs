//! A dataset's `structuredProperties` aspect: each property's name resolved from its definition,
//! the deployment's allow and deny lists applied, and the values bounded.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use sutura_domain::catalog::{StructuredProperty, StructuredPropertyName, StructuredPropertyPolicy};

use super::harvest::is_shown_prose;
use super::{Budget, HttpAspectReader, owner_profiles};

const URN_PREFIX: &str = "urn:li:structuredProperty:";
const DEFINITION_ENTITY: &str = "structuredproperty";
const DEFINITION_ASPECT: &str = "propertyDefinition";
const BATCH: usize = 100;
const TRUNCATED: &str = " [truncated]";
const OMITTED_NAME: &str = "structured_properties";

/// The names a property's definition reports. Either may be absent from a definition.
#[derive(Debug, Default)]
pub(super) struct Definition {
    qualified: Option<StructuredPropertyName>,
    display: Option<StructuredPropertyName>,
}

pub(super) type Definitions = BTreeMap<String, Definition>;

type Named = (StructuredPropertyName, Vec<String>);

fn assignments(entity: &Value) -> impl Iterator<Item = (&str, &Value)> {
    entity
        .get("structuredProperties")
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get("properties"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|property| Some((property.get("propertyUrn").and_then(Value::as_str)?, property)))
}

pub(super) fn key(urn: &str) -> &str {
    urn.strip_prefix(URN_PREFIX).unwrap_or(urn)
}

/// The property urns on `entities` that are neither denied by their urn nor already `requested`,
/// bounded by the owner lookups' own urn cap.
pub(super) fn new_urns<'a>(
    entities: impl IntoIterator<Item = &'a Value>,
    policy: &StructuredPropertyPolicy,
    requested: &mut BTreeSet<String>,
) -> Vec<String> {
    entities
        .into_iter()
        .flat_map(assignments)
        .map(|(urn, _)| urn)
        .filter(|urn| !policy.denies(urn) && !policy.denies(key(urn)))
        .filter(|urn| requested.len() < owner_profiles::MAX_OWNER_URNS && requested.insert((*urn).to_owned()))
        .map(str::to_owned)
        .collect()
}

/// Resolves property definitions in batches. A batch that fails resolves nothing: its properties
/// keep their urn key as a name, and are withheld when a name list is configured.
pub(super) fn read_definitions(reader: &HttpAspectReader, budget: Budget, urns: &[String]) -> Definitions {
    let mut definitions = Definitions::new();
    let urns = urns.iter().collect::<Vec<_>>();
    for batch in urns.chunks(BATCH) {
        let profiles = match reader.fetch_profiles(budget, DEFINITION_ENTITY, DEFINITION_ASPECT, batch) {
            Ok(profiles) => profiles,
            Err(cause) => {
                tracing::warn!(entity = DEFINITION_ENTITY, %cause, "structured property lookup failed; retaining URN labels");
                continue;
            }
        };
        for profile in &profiles {
            let Some(urn) = profile
                .get("urn")
                .and_then(Value::as_str)
                .filter(|urn| batch.iter().any(|requested| requested.as_str() == *urn))
            else {
                continue;
            };
            let value = profile.get(DEFINITION_ASPECT).and_then(|aspect| aspect.get("value"));
            let name = |field: &str| {
                let written = value.and_then(|value| value.get(field)).and_then(Value::as_str)?;
                StructuredPropertyName::parse(written).ok()
            };
            drop(definitions.insert(
                urn.to_owned(),
                Definition {
                    qualified: name("qualifiedName"),
                    display: name("displayName"),
                },
            ));
        }
    }
    definitions
}

/// Whether the policy serves a property. A deny matches the urn, its key, the qualified name and
/// the display name; an allow matches only the first three, which identify a property. A property
/// whose definition gives no qualified name is withheld whenever either list is set: a deny list is
/// written in qualified names, so one this cannot read is one it cannot check.
fn served(policy: &StructuredPropertyPolicy, urn: &str, definition: Option<&Definition>) -> bool {
    let qualified = definition
        .and_then(|definition| definition.qualified.as_ref())
        .map(StructuredPropertyName::as_str);
    let display = definition
        .and_then(|definition| definition.display.as_ref())
        .map(StructuredPropertyName::as_str);
    let identities = [Some(urn), Some(key(urn)), qualified];
    if identities
        .into_iter()
        .chain([display])
        .flatten()
        .any(|name| policy.denies(name))
    {
        return false;
    }
    if qualified.is_none() && policy.is_narrowed() {
        return false;
    }
    identities.into_iter().flatten().any(|name| policy.allows(name))
}

pub(super) fn attach(
    dataset: crate::document::DatasetAspect,
    entity: &Value,
    policy: &StructuredPropertyPolicy,
    definitions: &Definitions,
    contract: Option<&StructuredPropertyName>,
) -> crate::document::DatasetAspect {
    let has_contract = contract.is_some_and(|wanted| {
        assignments(entity).any(|(urn, property)| {
            let definition = definitions.get(urn);
            definition.and_then(|definition| definition.qualified.as_ref()) == Some(wanted)
                && served(policy, urn, definition)
                && property
                    .get("values")
                    .and_then(Value::as_array)
                    .is_some_and(|values| values.iter().any(|value| text(value).is_some_and(|text| !text.is_empty())))
        })
    });
    dataset
        .with_structured_properties(harvest(entity, policy, definitions))
        .with_data_contract(has_contract)
}

/// The properties `entity` carries that the policy serves, named and bounded.
fn harvest(entity: &Value, policy: &StructuredPropertyPolicy, definitions: &Definitions) -> Vec<StructuredProperty> {
    let named = assignments(entity)
        .filter_map(|(urn, property)| {
            let definition = definitions.get(urn);
            if !served(policy, urn, definition) {
                return None;
            }
            let name = definition
                .and_then(|definition| definition.display.clone().or_else(|| definition.qualified.clone()))
                .or_else(|| StructuredPropertyName::parse(key(urn)).ok())?;
            let values = property
                .get("values")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(text)
                .filter(|value| !value.is_empty() && is_shown_prose(value))
                .collect::<Vec<_>>();
            (!values.is_empty()).then_some((name, values))
        })
        .collect::<Vec<_>>();
    bound(named, policy)
}

fn text(value: &Value) -> Option<String> {
    match value.get("string").or_else(|| value.get("double")).unwrap_or(value) {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// Applies both byte caps over the value text a model serves. A cut value ends in [`TRUNCATED`]. When
/// the model cap leaves no room for a marked cut, the property's remaining values become one marker
/// that counts them and the budget is spent, so the properties still waiting become one entry that
/// counts them. The value text served is at most the model cap, plus those two markers.
fn bound(properties: Vec<Named>, policy: &StructuredPropertyPolicy) -> Vec<StructuredProperty> {
    let total = properties.len();
    let mut used = 0_usize;
    let mut bounded = Vec::with_capacity(total);
    for (index, (name, values)) in properties.into_iter().enumerate() {
        if used >= policy.max_model_bytes() {
            let omitted = total.saturating_sub(index);
            bounded.extend(StructuredPropertyName::parse(OMITTED_NAME).ok().map(|name| {
                StructuredProperty::new(
                    name,
                    vec![format!(
                        "[truncated] {omitted} more structured properties omitted: model cap reached"
                    )],
                )
            }));
            break;
        }
        bounded.push(StructuredProperty::new(name, bound_values(&values, policy, &mut used)));
    }
    bounded
}

/// One property's values under the budget left in `used`, which each kept value adds to.
fn bound_values(values: &[String], policy: &StructuredPropertyPolicy, used: &mut usize) -> Vec<String> {
    let total = values.len();
    let mut bounded = Vec::with_capacity(total);
    for (index, value) in values.iter().enumerate() {
        let room = policy.max_value_bytes().min(policy.max_model_bytes().saturating_sub(*used));
        if value.len() > room && room < TRUNCATED.len() {
            *used = policy.max_model_bytes();
            bounded.push(format!(
                "[truncated] {} more values omitted: model cap reached",
                total.saturating_sub(index)
            ));
            break;
        }
        let cut = truncate(value, room);
        *used = used.saturating_add(cut.len());
        bounded.push(cut);
    }
    bounded
}

/// `value`, or its longest prefix that leaves room for the marker within `limit` bytes, plus the marker.
fn truncate(value: &str, limit: usize) -> String {
    if value.len() <= limit {
        return value.to_owned();
    }
    let end = value.floor_char_boundary(limit.saturating_sub(TRUNCATED.len()));
    format!("{}{TRUNCATED}", value.get(..end).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use sutura_domain::catalog::StructuredPropertyName;

    use super::{OMITTED_NAME, TRUNCATED, truncate};

    #[test]
    fn a_value_within_its_limit_is_kept_whole() {
        assert_eq!(truncate("short", 5), "short");
    }

    #[test]
    fn a_cut_never_splits_a_character_and_stays_within_the_limit() {
        let cut = truncate(&"\u{e9}".repeat(100), 51);
        assert!(cut.ends_with(TRUNCATED), "{cut}");
        assert!(cut.len() <= 51, "{}", cut.len());
        assert!(cut.trim_end_matches(TRUNCATED).chars().all(|character| character == '\u{e9}'));
    }

    #[test]
    fn a_limit_below_the_marker_serves_the_marker_alone() {
        assert_eq!(truncate("a long value", 3), TRUNCATED);
    }

    #[test]
    fn the_omission_entry_name_is_a_valid_property_name() {
        StructuredPropertyName::parse(OMITTED_NAME).expect("the omission entry name is a valid property name");
    }
}
