use std::collections::BTreeMap;

use serde::Deserialize;
use sutura_domain::catalog::metric_document::{SuturaContent, decode};
use sutura_domain::model::{IdentifierDialect, RelationshipName};

/// `DataHub`'s view of the deployment-defined metric content: ONE structured property, whose single
/// scalar value is the JSON document below.
///
/// **This is what makes the scalar-only constraint literal rather than prose.** `DataHub`'s
/// `structuredProperty` has no nested or record value type, so a deployment cannot define a nested
/// object at all; what it can define is one string-valued property, and [`SuturaProperty::assemble`] is the
/// step that turns that scalar into the nested [`SuturaContent`] - the issue #202 mechanism,
/// implemented here and exercised by a fixture recorded in this flat form rather than left to a
/// sentence.
///
/// **The property's NAME is the deployment's and does not appear here.** `sutura` is the field
/// [`super::MetricAspect`] carries this under on the adapter's own canonical shape; which structured
/// property a reader maps onto it is `docs/adr/0016` decision 7's *not ours to say*, and
/// `tests/provisioned.rs` registers one whose name shares nothing with this field precisely so the
/// independence is measured.
///
/// The scalar payload is bounded by the value-type limits a deployment's `DataHub` enforces - the
/// platform names its own as `structuredProperties.keywordMaxLength`, because the value is indexed
/// as an Elasticsearch keyword, so the bound is an index setting rather than a constant here.
/// What is measured is that the refusal NAMES that setting; nothing has raised it and retried,
/// so whether a deployment can move it is `DataHub`'s documentation and not this repository's
/// measurement. This crate adds no bound of its own.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SuturaProperty {
    /// The scalar value of the deployment's structured property: the metric content as JSON text.
    string_value: String,
}

impl SuturaProperty {
    /// A structured property whose string value is `json`.
    pub const fn new(string_value: String) -> Self {
        Self { string_value }
    }

    /// The deployment-defined metric content, decoded from the scalar.
    ///
    /// The one place `DataHub`'s scalar store becomes this adapter's nested statement of what the
    /// deployment meant. A malformed value - which cannot arise from `with_sutura`, but can from
    /// any wire - is a refusal naming nothing, which is why the conversion maps it into a typed
    /// `DataHubError` rather than letting it fall through as a serde string.
    pub fn assemble(&self) -> Result<SuturaContent, serde_json::Error> {
        self.assemble_for_dialect(IdentifierDialect::Conservative)
    }

    /// Decodes metric content using the physical identifier limits of its resolved data source.
    pub fn assemble_for_dialect(&self, dialect: IdentifierDialect) -> Result<SuturaContent, serde_json::Error> {
        self.assemble_for_source_dialects(dialect, &BTreeMap::new(), &BTreeMap::new())
    }

    /// Resolves physical column limits from the model that owns each reference.
    pub fn assemble_for_source_dialects(
        &self,
        metric_dialect: IdentifierDialect,
        model_dialects: &BTreeMap<String, IdentifierDialect>,
        via_target_dialects: &BTreeMap<RelationshipName, IdentifierDialect>,
    ) -> Result<SuturaContent, serde_json::Error> {
        decode(&self.string_value, metric_dialect, model_dialects, via_target_dialects)
    }

    /// Reads the model selector needed to resolve the source before decoding its columns.
    pub fn model_name(&self) -> Result<String, serde_json::Error> {
        #[derive(Deserialize)]
        struct ModelSelector {
            model: String,
        }
        serde_json::from_str::<ModelSelector>(&self.string_value).map(|selector| selector.model)
    }

    #[inline]
    pub fn string_value(&self) -> &str {
        &self.string_value
    }
}
