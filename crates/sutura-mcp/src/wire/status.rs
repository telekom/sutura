//! `describe_catalog_status`'s whole wire shape - `github.com/telekom/sutura#2138` part d.
//!
//! Its own module for the reason `catalog` and `raw` have one: one tool, not a share of lines,
//! and `wire.rs` is close to the limit `cargo xtask max-lines` enforces and cannot exempt.
//!
//! Counts only, never a name or a value - mirrors `sutura_http::wire::CatalogStatusBody` in shape,
//! duplicated rather than shared for the reason the module documentation on [`crate::wire`] gives for
//! [`crate::wire::CatalogContent`]: an adapter never calls another adapter.

use std::collections::BTreeMap;

/// `describe_catalog_status`'s whole answer: a total and a per-reason count, as of the last catalog
/// load or refresh.
#[derive(Debug, serde::Serialize)]
pub struct CatalogStatusContent {
    total: usize,
    counts: BTreeMap<String, usize>,
    /// How many models the composed bundle actually kept, as of the last load -
    /// `github.com/telekom/sutura#2142`; zero alongside a nonzero `total` is the degraded state
    /// the issue asked this surface show rather than leave inferable only from an empty catalog.
    models: usize,
}

impl CatalogStatusContent {
    pub(crate) fn of(status: &sutura_domain::pinned::CatalogLoadStatus) -> Self {
        Self {
            total: status.total(),
            counts: status
                .counts()
                .iter()
                .map(|(&reason, &count)| (String::from(reason), count))
                .collect(),
            models: status.models(),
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
        out
    }
}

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
