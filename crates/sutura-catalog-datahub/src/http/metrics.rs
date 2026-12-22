//! The `metric` entity type: `metricInfo` for the promotion candidate's raw half,
//! `structuredProperties` for the deployment-defined certified half and, when configured, the
//! structured property that names the metric's answer label. Split out of `http.rs` to keep that
//! file under the workspace's line cap.

use sutura_domain::catalog::StructuredPropertyName;

use super::harvest::harvest_metric;
use super::{Budget, HttpAspectReader, HttpReaderError};
use crate::Skip;
use crate::document::MetricAspect;

#[expect(
    clippy::multiple_inherent_impl,
    reason = "the metric entity read is a concern of its own, split out to keep http.rs under the line cap"
)]
impl HttpAspectReader {
    /// Reads the structured property named `property` on each metric entity as that metric's answer
    /// label. The name and the property's urn may each carry the `urn:li:structuredProperty:` prefix, and
    /// match when what is left is equal. `None` (the default) reads no label.
    #[must_use]
    pub fn with_answer_label_property(mut self, property: Option<StructuredPropertyName>) -> Self {
        self.answer_label_property = property;
        self
    }

    /// The envelope is the one the module header of `http.rs` says was measured against a live
    /// instance. The answer label property was not.
    pub(super) fn read_metrics(
        &self,
        budget: Budget,
        strict: bool,
        skips: &mut Vec<Skip>,
    ) -> Result<Vec<MetricAspect>, HttpReaderError> {
        const ENTITY: &str = "metric";
        let mut metrics = Vec::new();
        self.read_pages(budget, ENTITY, &["metricInfo", "structuredProperties"], |entities| {
            for entity in entities {
                if let Some(metric) = harvest_metric(entity, &self.property, self.answer_label_property.as_ref(), strict, skips)?
                {
                    metrics.push(metric);
                }
            }
            Ok(())
        })?;
        Ok(metrics)
    }
}
