//! Shared test fixture for lineage and siblings on both transports: one model reading from, and
//! sitting beside, a model its caller may see and a model restricted to another audience.

use std::collections::BTreeSet;

use crate::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use crate::catalog::{
    Audience, AudienceGrant, Column, ColumnLineage, Confidence, DataHubPlatform, Definitions, Description, Lineage, LineageField,
    LineageKind, Model, Sibling, Siblings, UpstreamModel,
};
use crate::knowledge::{Knowledge, KnowledgeCapabilities};
use crate::model::{AudienceId, MetadataColumn, MetadataColumnName, MetadataName, ModelName, ModelTable, SourceName, TableName};
use crate::pinned::{Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions};

type FixtureError = Box<dyn core::error::Error + Send + Sync>;

fn discovery_model(name: &str, audience: Audience) -> Result<Model, FixtureError> {
    Ok(Model::discovery_only(
        ModelName::parse(name)?,
        ModelTable::MetadataOnly {
            name: TableName::parse(name)?,
            dataset_name: MetadataName::parse(format!("warehouse.{name}"))?,
            metadata_columns: vec![MetadataColumn::new(MetadataColumnName::parse("id")?, None, Vec::new())],
        },
        Vec::<Column>::new(),
        Description::default(),
    )
    .with_audience(audience))
}

/// A model reading from and sitting beside models its caller may and may not see.
///
/// `orders` (open) names three upstreams - `raw_orders` (open), `finance_ledger` (restricted to
/// `finance`) and `outside_scope`, which no model of the bundle declares - two siblings, the
/// first open and the second restricted, and a foreign key into each of the first two.
pub fn lineage_bundle() -> Result<PinnedDefinitions, FixtureError> {
    let finance = Audience::Restricted(AudienceGrant::parse(BTreeSet::from([AudienceId::parse("finance")?]))?);
    let upstream =
        |name: &str, kind| -> Result<UpstreamModel, FixtureError> { Ok(UpstreamModel::new(ModelName::parse(name)?, kind)) };
    let field = |name: &str| -> Result<LineageField, FixtureError> {
        Ok(LineageField::new(ModelName::parse(name)?, MetadataColumnName::parse("id")?))
    };
    let edge = |name: &str, confidence| -> Result<ColumnLineage, FixtureError> {
        Ok(ColumnLineage::new(
            vec![MetadataColumnName::parse("id")?],
            vec![field(name)?],
            confidence,
        ))
    };
    let foreign_key = |target: &str| -> Result<crate::catalog::ForeignKey, FixtureError> {
        Ok(crate::catalog::ForeignKey::new(
            vec![MetadataColumnName::parse("id")?],
            ModelName::parse(target)?,
            vec![MetadataColumnName::parse("id")?],
        ))
    };
    let facets = crate::catalog::ModelFacets::default()
        .with_foreign_keys(vec![foreign_key("raw_orders")?, foreign_key("finance_ledger")?]);
    let lineage = Lineage::new(
        vec![
            upstream("raw_orders", LineageKind::Copy)?,
            upstream("finance_ledger", LineageKind::View)?,
            upstream("outside_scope", LineageKind::Transformed)?,
        ],
        vec![
            edge("raw_orders", Some(Confidence::parse(0.5)?))?,
            edge("finance_ledger", None)?,
        ],
    );
    let siblings = Siblings::new(
        true,
        vec![
            Sibling::new(ModelName::parse("raw_orders")?, DataHubPlatform::parse("bigquery")?),
            Sibling::new(ModelName::parse("finance_ledger")?, DataHubPlatform::parse("dbt")?),
        ],
    );
    let definitions = Definitions::assemble(
        vec![
            discovery_model("orders", Audience::Open)?
                .with_lineage(lineage, siblings)
                .with_facets(facets),
            discovery_model("raw_orders", Audience::Open)?,
            discovery_model("finance_ledger", finance)?,
        ],
        Vec::new(),
        Vec::new(),
    )?;
    let capabilities = MetadataCapabilities::of(
        DefinitionCapabilities::of([DefinitionKind::Structure]),
        KnowledgeCapabilities::none(),
    );
    Ok(PinnedDefinitions::pin(
        DefinitionVersion::parse("lineage-1")?,
        definitions,
        Knowledge::none(),
        ContributionManifest::single(SourceName::parse("metadata")?, Contribution::of(capabilities)),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::GrantedAudiences;
    use crate::pinned::view::ScopedView;

    fn orders(view: &ScopedView<'_>) -> (Lineage, Siblings) {
        let model = view
            .model(&ModelName::parse("orders").expect("a test model is a model"))
            .expect("orders is open to everyone");
        (model.lineage().visible_in(view), model.siblings().visible_in(view))
    }

    #[test]
    fn a_caller_is_not_told_the_name_of_a_model_it_may_not_see() {
        let bundle = lineage_bundle().expect("the lineage fixture builds");
        let view = ScopedView::granted_by(&bundle, GrantedAudiences::none());
        let (lineage, siblings) = orders(&view);
        let upstreams: Vec<_> = lineage.upstreams().iter().map(|upstream| upstream.model().as_str()).collect();
        assert_eq!(upstreams, ["raw_orders", "outside_scope"]);
        assert_eq!(
            lineage.columns().len(),
            1,
            "an edge reading from a withheld model is withheld"
        );
        assert_eq!(siblings.members().len(), 1);
        assert!(siblings.is_primary());
    }

    #[test]
    fn a_foreign_key_into_a_model_the_caller_may_not_name_is_left_out() {
        use crate::catalog::{ForeignKey, ModelFacets};

        let bundle = lineage_bundle().expect("the lineage fixture builds");
        let column = || vec![MetadataColumnName::parse("id").expect("a test column is a column")];
        let key = |target: &str| ForeignKey::new(column(), ModelName::parse(target).expect("a test model is a model"), column());
        let facets = ModelFacets::default().with_foreign_keys(vec![key("finance_ledger"), key("raw_orders")]);
        let hidden = facets.visible_in(&ScopedView::granted_by(&bundle, GrantedAudiences::none()));
        let targets: Vec<_> = hidden.foreign_keys().iter().map(|key| key.references().as_str()).collect();
        assert_eq!(targets, ["raw_orders"]);
        let open = facets.visible_in(&ScopedView::everything(&bundle));
        assert_eq!(open.foreign_keys().len(), 2);
    }

    #[test]
    fn the_whole_bundle_view_is_told_every_name() {
        let bundle = lineage_bundle().expect("the lineage fixture builds");
        let (lineage, siblings) = orders(&ScopedView::everything(&bundle));
        assert_eq!(lineage.upstreams().len(), 3);
        assert_eq!(lineage.columns().len(), 2);
        assert_eq!(siblings.members().len(), 2);
    }

    #[test]
    fn a_confidence_outside_zero_to_one_is_not_a_confidence() {
        for written in [-0.1, 1.1, f64::NAN, f64::INFINITY] {
            Confidence::parse(written).expect_err("not a confidence");
        }
        assert_eq!(
            Confidence::parse(1.0).expect("one is a confidence").get().to_bits(),
            1.0_f64.to_bits()
        );
    }
}
