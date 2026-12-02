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
        }
    }

    /// The same counts as text, for the content block beside the structured one - the same reason
    /// `OutcomeContent::as_text` gives: a client that only renders content blocks must still see
    /// something.
    pub(crate) fn as_text(&self) -> String {
        let mut out = format!("total: {}", self.total);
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
        assert_eq!(content.as_text(), "total: 0");
    }

    #[test]
    fn dropped_elements_render_as_one_line_per_reason_sorted_by_reason() {
        let status = sutura_domain::pinned::CatalogLoadStatus::new(3, [("b_reason", 1usize), ("a_reason", 2usize)].into());
        let content = CatalogStatusContent::of(&status);
        assert_eq!(content.as_text(), "total: 3\na_reason: 2\nb_reason: 1");
    }
}
