//! `describe_catalog_status`'s whole wire shape - `github.com/telekom/sutura#2138` part d.
//!
//! Its own module for the reason `catalog` and `raw` have one: one tool, not a share of lines,
//! and `wire.rs` is close to the limit `cargo xtask max-lines` enforces and cannot exempt.
//!
//! Counts only, never a name or a value - mirrors `sutura_http::wire::CatalogStatusBody` in shape,
//! duplicated rather than shared for the reason the module documentation on [`crate::wire`] gives for
//! [`crate::wire::CatalogContent`]: an adapter never calls another adapter.

use std::collections::BTreeMap;

// No fields, and refusing every key is what makes that a refusal rather than a shrug: the advertised
// schema says `additionalProperties: false`, and an arguments object naming `model` or anything else
// is a parse error instead of five `describe_catalog` arguments a caller believes narrowed a count
// that never varies by them. A plain comment, because `schemars` would carry a doc comment into the
// schema's `description`, which is text a model reads.
//
// `Deserialize` is written out because the derive over a struct with no fields expands to an enum with
// no variants, which `clippy::nursery` refuses. Its error carries no key, being caller text, and is
// not what the caller reads: the handler answers with its own sentence.
#[derive(Debug, schemars::JsonSchema)]
#[schemars(deny_unknown_fields)]
#[expect(
    clippy::empty_structs_with_brackets,
    reason = "a unit struct's schema is `null`; the braces are what make it an object with no properties"
)]
pub struct DescribeCatalogStatusArgs {}

impl<'de> serde::Deserialize<'de> for DescribeCatalogStatusArgs {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct NoKeys;

        impl<'de> serde::de::Visitor<'de> for NoKeys {
            type Value = DescribeCatalogStatusArgs;

            fn expecting(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                formatter.write_str("an object with no keys")
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                match map.next_key::<serde::de::IgnoredAny>()? {
                    None => Ok(DescribeCatalogStatusArgs {}),
                    Some(_) => Err(serde::de::Error::custom("this tool takes no arguments")),
                }
            }
        }

        deserializer.deserialize_map(NoKeys)
    }
}

/// `describe_catalog_status`'s whole answer: a total and a per-reason count, as of the last catalog
/// load or refresh.
#[derive(Debug, serde::Serialize)]
pub struct CatalogStatusContent {
    total: usize,
    counts: BTreeMap<String, usize>,
    /// The same skips by what each cost the catalog: `dataset_left_out`, `dataset_degraded`,
    /// `other_element_left_out` or `other_element_degraded`. Absent effects are absent keys.
    effects: BTreeMap<String, usize>,
    /// How many models the composed bundle actually kept, as of the last load -
    /// `github.com/telekom/sutura#2142`; zero alongside a nonzero `total` is the degraded state
    /// the issue asked this surface show rather than leave inferable only from an empty catalog.
    models: usize,
    /// Each catalog's own model count and skip counts, for a `Mixed` deployment -
    /// `github.com/telekom/sutura#2147`. Empty for a single-kind deployment.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    per_catalog: Vec<PerCatalogStatusContent>,
}

/// One named catalog's own slice of [`CatalogStatusContent::per_catalog`] -
/// `github.com/telekom/sutura#2147`.
#[derive(Debug, serde::Serialize)]
pub struct PerCatalogStatusContent {
    name: String,
    total: usize,
    counts: BTreeMap<String, usize>,
    models: usize,
    degraded: bool,
}

impl CatalogStatusContent {
    #[cfg(test)]
    pub(crate) fn of(status: &sutura_domain::pinned::CatalogLoadStatus) -> Self {
        Self::with_per_catalog(status, &[])
    }

    pub(crate) fn with_per_catalog(
        status: &sutura_domain::pinned::CatalogLoadStatus,
        per_catalog: &[sutura_domain::pinned::PerCatalogStatus],
    ) -> Self {
        Self {
            total: status.total(),
            counts: status
                .counts()
                .iter()
                .map(|(&reason, &count)| (String::from(reason), count))
                .collect(),
            effects: status
                .effects()
                .iter()
                .map(|(effect, &count)| (String::from(effect.code()), count))
                .collect(),
            models: status.models(),
            per_catalog: per_catalog
                .iter()
                .map(|entry| PerCatalogStatusContent {
                    name: String::from(entry.name()),
                    total: entry.status().total(),
                    counts: entry
                        .status()
                        .counts()
                        .iter()
                        .map(|(&reason, &count)| (String::from(reason), count))
                        .collect(),
                    models: entry.status().models(),
                    degraded: entry.degraded(),
                })
                .collect(),
        }
    }

    /// The same counts as text, for the content block beside the structured one - the same reason
    /// `OutcomeContent::as_text` gives: a client that only renders content blocks must still see
    /// something.
    pub(crate) fn as_text(&self) -> String {
        let mut out = format!("total: {}\nmodels: {}", self.total, self.models);
        for (reason, count) in &self.counts {
            out.push('\n');
            out.push_str(reason);
            out.push_str(": ");
            out.push_str(&count.to_string());
        }
        for (effect, count) in &self.effects {
            out.push_str("\neffect ");
            out.push_str(effect);
            out.push_str(": ");
            out.push_str(&count.to_string());
        }
        for entry in &self.per_catalog {
            out.push_str("\ncatalog ");
            out.push_str(&entry.name);
            out.push_str(": total ");
            out.push_str(&entry.total.to_string());
            out.push_str(" models ");
            out.push_str(&entry.models.to_string());
            out.push_str(" degraded ");
            out.push_str(&entry.degraded.to_string());
        }
        out
    }
}

#[cfg(test)]
mod effects_tests;

#[cfg(test)]
mod tests {
    use super::CatalogStatusContent;

    #[test]
    fn a_clean_load_renders_a_total_of_zero_and_no_lines_of_its_own() {
        let content = CatalogStatusContent::of(&sutura_domain::pinned::CatalogLoadStatus::default());
        assert_eq!(content.as_text(), "total: 0\nmodels: 0");
    }

    #[test]
    fn dropped_elements_render_as_one_line_per_reason_sorted_by_reason() {
        let status = sutura_domain::pinned::CatalogLoadStatus::new(3, [("b_reason", 1usize), ("a_reason", 2usize)].into());
        let content = CatalogStatusContent::of(&status);
        assert_eq!(content.as_text(), "total: 3\nmodels: 0\na_reason: 2\nb_reason: 1");
    }

    /// `github.com/telekom/sutura#2142`: a zero-model load is visible here, alongside the skip
    /// counts, rather than only inferable from an empty `GET /catalog`.
    #[test]
    fn a_zero_model_load_names_its_own_model_count() {
        let status = sutura_domain::pinned::CatalogLoadStatus::default().with_model_count(0);
        let content = CatalogStatusContent::of(&status);
        assert_eq!(content.as_text(), "total: 0\nmodels: 0");
    }

    #[test]
    fn a_kept_model_count_renders_alongside_the_total() {
        let status = sutura_domain::pinned::CatalogLoadStatus::default().with_model_count(7);
        let content = CatalogStatusContent::of(&status);
        assert_eq!(content.as_text(), "total: 0\nmodels: 7");
    }
}
