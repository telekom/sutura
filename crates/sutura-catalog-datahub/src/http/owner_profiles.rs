use std::collections::BTreeSet;

use serde_json::Value;

use super::{Budget, HttpAspectReader, HttpReaderError, OwnerProfileAspect};

const MAX_URN_BATCH: usize = 100;
pub(super) const MAX_OWNER_URNS: usize = 1_000;

pub(super) fn read(
    reader: &HttpAspectReader,
    budget: Budget,
    urns: &[String],
    aspect: OwnerProfileAspect,
) -> Result<super::OwnerProfileNames, HttpReaderError> {
    let (entity, aspect_name, name_field, warning) = match aspect {
        OwnerProfileAspect::User => (
            "corpuser",
            "corpUserInfo",
            "displayName",
            "owner profile lookup failed; retaining URN labels",
        ),
        OwnerProfileAspect::Group => (
            "corpGroup",
            "corpGroupInfo",
            "displayName",
            "owner profile lookup failed; retaining URN labels",
        ),
        OwnerProfileAspect::GlossaryTerm => (
            "glossaryterm",
            "glossaryTermInfo",
            "name",
            "glossary term lookup failed; retaining URN labels",
        ),
        OwnerProfileAspect::Domain => (
            "domain",
            "domainProperties",
            "name",
            "domain lookup failed; retaining URN labels",
        ),
    };
    let urns = urns.iter().collect::<BTreeSet<_>>();
    if urns.len() > MAX_OWNER_URNS {
        return Err(shape_error(entity, "owner URN count"));
    }
    let mut names = super::OwnerProfileNames::new();
    let urns = urns.into_iter().collect::<Vec<_>>();
    for batch in urns.chunks(MAX_URN_BATCH) {
        let profiles = match reader.fetch_profiles(budget, entity, aspect_name, batch) {
            Ok(profiles) => profiles,
            Err(cause) => {
                tracing::warn!(entity, %cause, warning);
                continue;
            }
        };
        for profile in &profiles {
            let Some(urn) = profile.get("urn").and_then(Value::as_str) else {
                continue;
            };
            if !batch.iter().any(|requested| requested.as_str() == urn) {
                continue;
            }
            if let Some(display_name) = display_name(profile, aspect_name, name_field) {
                names.insert(urn.to_owned(), display_name.to_owned());
            }
        }
    }
    Ok(names)
}

/// The name a profile document carries, `None` when it is blank or holds a control or hidden character.
pub(super) fn display_name<'a>(profile: &'a Value, aspect_name: &str, name_field: &str) -> Option<&'a str> {
    profile
        .get(aspect_name)
        .and_then(|aspect| aspect.get("value"))
        .and_then(|value| value.get(name_field))
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty() && super::harvest::is_shown(name))
}

const fn shape_error(entity: &'static str, field: &'static str) -> HttpReaderError {
    HttpReaderError::UnexpectedShape {
        entity,
        field,
        urn: None,
        platform: None,
        endpoint: None,
    }
}
