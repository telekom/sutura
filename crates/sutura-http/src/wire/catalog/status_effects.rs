//! A status's effect tally as the wire spells it.

use std::collections::BTreeMap;

use sutura_domain::pinned::CatalogLoadStatus;

/// `status`'s skips per [`sutura_domain::pinned::SkipEffect::code`]; an effect nothing had is an
/// absent key, as for `counts`.
pub(super) fn effects_of(status: &CatalogLoadStatus) -> BTreeMap<String, usize> {
    status
        .effects()
        .iter()
        .map(|(effect, &count)| (String::from(effect.code()), count))
        .collect()
}

#[cfg(test)]
mod tests;
