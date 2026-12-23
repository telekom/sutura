//! What a load left out: the typed reason, the bounded report that counts and logs it, and the
//! status it reduces to.
//!
//! One bad item (a port, a schema, a relationship, a metric, a listed document) is skipped, logged and
//! counted; the rest of the marketplace still loads. The reason codes are the single list of what can
//! be skipped. The only remote text a skip echoes is a product, contract, port, schema, metric,
//! namespace or concept identifier or name, at most 128 bytes with no control or format character
//! (bidirectional overrides and zero-width characters included); anything else echoes as a fixed
//! placeholder.

use std::collections::BTreeMap;

use sutura_domain::model::SourceName;
use sutura_domain::pinned::{CatalogLoadStatus, SkippedElement};

use crate::document::{ServerError, SpecificationError};

/// The most offenders one reason keeps in a report; the counts stay exact beyond it. The same bound
/// the `DataHub` adapter keeps per reason.
pub const OFFENDERS_PER_REASON: usize = 5;

/// What stands for an identifier a skip refuses to echo.
pub const UNNAMED: &str = "(unnamed)";

/// The longest identifier a skip echoes, in bytes.
const MAX_ECHOED_BYTES: usize = 128;

/// Whether `ch` is a Unicode format character (general category Cf), a line or paragraph separator,
/// a variation selector, a combining grapheme joiner or a Hangul filler: characters that reorder, hide
/// or split what a log line shows.
pub(crate) const fn is_invisible(ch: char) -> bool {
    matches!(
        ch,
        '\u{AD}'
            | '\u{34F}'
            | '\u{115F}'..='\u{1160}'
            | '\u{180B}'..='\u{180D}'
            | '\u{180F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FFA0}'
            | '\u{E0100}'..='\u{E01EF}'
            | '\u{600}'..='\u{605}'
            | '\u{61C}'
            | '\u{6DD}'
            | '\u{70F}'
            | '\u{890}'..='\u{891}'
            | '\u{8E2}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}'
            | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

/// `text` when it is safe to put in a log line or a status, else [`UNNAMED`].
fn echoed(text: &str) -> &str {
    if text.is_empty() || text.len() > MAX_ECHOED_BYTES || text.chars().any(|ch| ch.is_control() || is_invisible(ch)) {
        UNNAMED
    } else {
        text
    }
}

type Counts = BTreeMap<&'static str, usize>;

/// Why one item was left out of the load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    Specification(SpecificationError),
    ProductIdMismatch,
    ContractIdMismatch,
    InvalidProductId,
    InvalidContractId,
    InvalidProduct,
    InvalidContract,
    InvalidNamespace,
    RepeatedNamespace,
    InvalidConcept,
    RepeatedConcept,
    MissingContract,
    ConflictingServer,
    AmbiguousServer,
    InvalidServer,
    AmbiguousBinding,
    MissingServer,
    UnboundServer,
    InvalidModelName,
    UnusablePhysicalModel,
    ServerField,
    UnsupportedDuckdbLocation,
    InvalidDiscoveryModel,
    DuplicateModel,
    DuplicateUnreferencedModel,
    InvalidRelationship,
    InconsistentRelationship,
    InvalidMetric,
    MetricModel,
    InconsistentMetric,
    ContestedMetric,
    RelationshipWithoutExecutableModel,
    MetricWithoutExecutableModel,
    ConceptTextOverBudget,
    AmbiguousConceptIri,
    OssieDocument,
    OssieMetricCollision,
    OssieModelNotLoaded,
}

impl SkipReason {
    /// The stable short name a status route keys by.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Specification(SpecificationError::LegacyProduct) => "legacy_product",
            Self::Specification(SpecificationError::LegacyContract) => "legacy_contract",
            Self::Specification(SpecificationError::Product) => "unsupported_product",
            Self::Specification(SpecificationError::Contract) => "unsupported_contract",
            Self::ProductIdMismatch => "product_id_mismatch",
            Self::ContractIdMismatch => "contract_id_mismatch",
            Self::InvalidProductId => "invalid_product_id",
            Self::InvalidContractId => "invalid_contract_id",
            Self::InvalidProduct => "invalid_product",
            Self::InvalidContract => "invalid_contract",
            Self::InvalidNamespace => "invalid_concept_namespace",
            Self::RepeatedNamespace => "repeated_concept_namespace",
            Self::InvalidConcept => "invalid_concept",
            Self::RepeatedConcept => "repeated_concept",
            Self::MissingContract => "missing_contract",
            Self::ConflictingServer => "conflicting_server",
            Self::AmbiguousServer => "ambiguous_server",
            Self::InvalidServer => "invalid_server",
            Self::AmbiguousBinding => "ambiguous_binding",
            Self::MissingServer => "missing_server",
            Self::UnboundServer => "unbound_server",
            Self::InvalidModelName => "invalid_model_name",
            Self::UnusablePhysicalModel => "unusable_physical_model",
            Self::ServerField => "server_field",
            Self::UnsupportedDuckdbLocation => "unsupported_duckdb_location",
            Self::InvalidDiscoveryModel => "invalid_discovery_model",
            Self::DuplicateModel => "duplicate_model",
            Self::DuplicateUnreferencedModel => "duplicate_unreferenced_model",
            Self::InvalidRelationship => "invalid_relationship",
            Self::InconsistentRelationship => "inconsistent_relationship",
            Self::InvalidMetric => "invalid_metric",
            Self::MetricModel => "metric_model",
            Self::InconsistentMetric => "inconsistent_metric",
            Self::ContestedMetric => "contested_metric",
            Self::RelationshipWithoutExecutableModel => "relationship_without_executable_model",
            Self::MetricWithoutExecutableModel => "metric_without_executable_model",
            Self::ConceptTextOverBudget => "concept_text_over_budget",
            Self::AmbiguousConceptIri => "ambiguous_concept_iri",
            Self::OssieDocument => "ossie_document",
            Self::OssieMetricCollision => "ossie_metric_collision",
            Self::OssieModelNotLoaded => "ossie_model_not_loaded",
        }
    }
}

impl From<ServerError> for SkipReason {
    fn from(cause: ServerError) -> Self {
        match cause {
            ServerError::UntypedPort => Self::InvalidServer,
            ServerError::Conflict => Self::ConflictingServer,
            ServerError::Ambiguous => Self::AmbiguousServer,
        }
    }
}

/// One retained offender: the item's owner (a product or contract identifier), what inside it, and
/// why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skip {
    urn: String,
    element: Option<String>,
    reason: SkipReason,
}

impl Skip {
    #[must_use]
    pub fn urn(&self) -> &str {
        &self.urn
    }

    #[must_use]
    pub fn element(&self) -> Option<&str> {
        self.element.as_deref()
    }

    #[must_use]
    pub const fn reason(&self) -> SkipReason {
        self.reason
    }
}

/// The skips of one load. `counts` is exact; offenders are kept for at most [`OFFENDERS_PER_REASON`]
/// per reason code, so the report is bounded however dirty the marketplace is.
#[derive(Debug, Default)]
pub struct Report {
    counts: Counts,
    offenders: BTreeMap<&'static str, Vec<Skip>>,
}

impl Report {
    /// Counts an item whose own typed source already owns the code (a concept annotation, a model
    /// builder, an Ossie refusal). No offender is kept.
    pub fn count(&mut self, code: &'static str) {
        self.count_many(code, 1);
    }

    /// [`Self::count`] for `times` items at once.
    pub fn count_many(&mut self, code: &'static str, times: usize) {
        *self.counts.entry(code).or_default() += times;
    }

    /// Counts one skip and keeps it as an offender while its reason has room. Allocates only when
    /// the offender is kept.
    pub fn skip(&mut self, reason: SkipReason, urn: &str, element: Option<&str>) {
        let code = reason.code();
        self.count(code);
        let kept = self.offenders.entry(code).or_default();
        if kept.len() < OFFENDERS_PER_REASON {
            kept.push(Skip {
                urn: echoed(urn).to_owned(),
                element: element.map(|element| echoed(element).to_owned()),
                reason,
            });
        }
    }

    /// Adds another report's counts and as many of its offenders as still have room.
    pub fn merge(&mut self, from: Self) {
        for (code, count) in from.counts {
            *self.counts.entry(code).or_default() += count;
        }
        for (code, skips) in from.offenders {
            let kept = self.offenders.entry(code).or_default();
            let room = OFFENDERS_PER_REASON.saturating_sub(kept.len());
            kept.extend(skips.into_iter().take(room));
        }
    }

    #[must_use]
    pub fn total(&self) -> usize {
        self.counts.values().sum()
    }

    #[must_use]
    pub const fn counts(&self) -> &Counts {
        &self.counts
    }

    /// The retained offenders, grouped by reason code in code order.
    pub fn offenders(&self) -> impl Iterator<Item = &Skip> {
        self.offenders.values().flatten()
    }

    /// The generic status: exact counts and the bounded offender list. It states no effects: the
    /// reasons here are not classified, so `effects` is empty and no offender has an `effect`.
    #[must_use]
    pub fn status(&self) -> CatalogLoadStatus {
        let offenders = self
            .offenders()
            .map(|skip| SkippedElement::new(skip.urn.as_str(), None, skip.element.clone(), skip.reason.code()))
            .collect();
        CatalogLoadStatus::with_offenders(self.total(), self.counts.clone(), offenders)
    }

    /// One structured line per retained offender, then one summary with the per-reason counts. Quiet
    /// when nothing was skipped. At most [`OFFENDERS_PER_REASON`] offender lines per reason.
    pub fn log(&self, catalog: &SourceName) {
        if self.counts.is_empty() {
            return;
        }
        for skip in self.offenders() {
            tracing::warn!(
                catalog = %catalog,
                urn = skip.urn(),
                element = skip.element(),
                reason = skip.reason.code(),
                "Entropy catalog item skipped"
            );
        }
        tracing::warn!(
            catalog = %catalog,
            skipped = self.total(),
            counts = ?self.counts,
            "Entropy catalog loaded with skipped items"
        );
    }
}

#[cfg(test)]
mod effects_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offenders_are_bounded_per_reason_while_counts_stay_exact() {
        let mut report = Report::default();
        for index in 0..12 {
            report.skip(SkipReason::ConflictingServer, "product", Some(&format!("port-{index}")));
        }
        report.skip(SkipReason::AmbiguousBinding, "product", Some("port"));
        let by_reason = |code: &str| report.offenders().filter(|skip| skip.reason().code() == code).count();
        assert_eq!(by_reason("conflicting_server"), OFFENDERS_PER_REASON);
        assert_eq!(by_reason("ambiguous_binding"), 1);
        assert_eq!(report.counts().get("conflicting_server"), Some(&12));
        assert_eq!(report.total(), 13);
        assert_eq!(report.status().offenders().len(), OFFENDERS_PER_REASON + 1);
    }

    #[test]
    fn an_unsafe_or_oversized_identifier_is_not_echoed() {
        let mut report = Report::default();
        report.skip(SkipReason::InvalidMetric, "bad\nid", Some(&"x".repeat(MAX_ECHOED_BYTES + 1)));
        let skip = report.offenders().next().expect("retained");
        assert_eq!((skip.urn(), skip.element()), (UNNAMED, Some(UNNAMED)));
    }

    #[test]
    fn a_format_or_bidi_control_character_is_not_echoed() {
        for hostile in [
            "pay\u{202E}gnp",
            "a\u{200B}b",
            "a\u{2066}b",
            "a\u{FEFF}b",
            "a\u{2028}b",
            "a\u{E0041}b",
            "a\u{34F}b",
            "a\u{FE0F}b",
            "a\u{E0100}b",
            "a\u{180B}b",
            "a\u{180F}b",
            "a\u{115F}b",
            "a\u{1160}b",
            "a\u{3164}b",
            "a\u{FFA0}b",
        ] {
            let mut report = Report::default();
            report.skip(SkipReason::InvalidMetric, "contract", Some(hostile));
            let skip = report.offenders().next().expect("retained");
            assert_eq!(skip.element(), Some(UNNAMED), "{hostile:?} was echoed");
        }
        let mut report = Report::default();
        report.skip(SkipReason::InvalidMetric, "contract", Some("za\u{17c}\u{f3}_revenue"));
        assert_eq!(
            report.offenders().next().expect("retained").element(),
            Some("za\u{17c}\u{f3}_revenue")
        );
    }

    #[test]
    fn a_merge_never_widens_the_bound() {
        let fill = |from: usize| {
            let mut report = Report::default();
            for index in from..from + 4 {
                report.skip(SkipReason::InvalidMetric, "contract", Some(&format!("metric-{index}")));
            }
            report
        };
        let mut merged = fill(0);
        merged.merge(fill(4));
        assert_eq!(merged.counts().get("invalid_metric"), Some(&8));
        assert_eq!(merged.offenders().count(), OFFENDERS_PER_REASON);
    }

    #[test]
    fn every_reason_code_is_distinct() {
        let reasons = [
            SkipReason::Specification(SpecificationError::LegacyProduct),
            SkipReason::Specification(SpecificationError::LegacyContract),
            SkipReason::Specification(SpecificationError::Product),
            SkipReason::Specification(SpecificationError::Contract),
            SkipReason::ProductIdMismatch,
            SkipReason::ContractIdMismatch,
            SkipReason::InvalidProductId,
            SkipReason::InvalidContractId,
            SkipReason::InvalidProduct,
            SkipReason::InvalidContract,
            SkipReason::InvalidNamespace,
            SkipReason::RepeatedNamespace,
            SkipReason::InvalidConcept,
            SkipReason::RepeatedConcept,
            SkipReason::MissingContract,
            SkipReason::ConflictingServer,
            SkipReason::AmbiguousServer,
            SkipReason::InvalidServer,
            SkipReason::AmbiguousBinding,
            SkipReason::MissingServer,
            SkipReason::UnboundServer,
            SkipReason::InvalidModelName,
            SkipReason::UnusablePhysicalModel,
            SkipReason::ServerField,
            SkipReason::UnsupportedDuckdbLocation,
            SkipReason::InvalidDiscoveryModel,
            SkipReason::DuplicateModel,
            SkipReason::DuplicateUnreferencedModel,
            SkipReason::InvalidRelationship,
            SkipReason::InconsistentRelationship,
            SkipReason::InvalidMetric,
            SkipReason::MetricModel,
            SkipReason::InconsistentMetric,
            SkipReason::ContestedMetric,
            SkipReason::RelationshipWithoutExecutableModel,
            SkipReason::MetricWithoutExecutableModel,
            SkipReason::ConceptTextOverBudget,
            SkipReason::AmbiguousConceptIri,
            SkipReason::OssieDocument,
            SkipReason::OssieMetricCollision,
            SkipReason::OssieModelNotLoaded,
        ];
        let codes: std::collections::BTreeSet<_> = reasons.iter().map(|reason| reason.code()).collect();
        assert_eq!(codes.len(), reasons.len());
    }
}
