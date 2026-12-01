use std::collections::BTreeSet;

use sutura_domain::calendar::{Date, TimeRange};
use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use sutura_domain::catalog::{
    Audience, CatalogPrecedence, Definitions, Description, JoinKey, JoinKeys, Metric, Model, Relationship,
};
use sutura_domain::identity::{PrincipalChain, RequestContext, Subject};
use sutura_domain::knowledge::{
    Capability, Caveat, Knowledge, KnowledgeCapabilities, KnowledgeInput, NoteBody, NoteName, Referent,
};
use sutura_domain::measure::{AggregatedColumn, Measure, Term};
use sutura_domain::model::{
    Aggregate, ColumnName, Grain, JoinType, MetricName, ModelName, RelationshipName, SourceName, TableName,
};
use sutura_domain::pinned::{Contribution, ContributionManifest, DefinitionVersion, InvalidManifest, PinnedDefinitions};
use sutura_domain::query::{Query, ToolOutcome};
use sutura_domain::warehouse::{RowSet, Value};

use crate::tests::test_deadline;
use crate::tests_support::{FixedBroker, FixedWarehouse, shared_posture};
use crate::{Warehouses, answer, verify_and_validate};

use super::{CompositionError, ElementKind, assemble, assemble_weighted_bounded};
use sutura_domain::catalog::DefinitionsByteBound;

fn version() -> DefinitionVersion {
    DefinitionVersion::parse("test-1").expect("a test version is a version")
}

fn source(raw: &str) -> SourceName {
    SourceName::parse(raw).expect("a test source is a name")
}

fn column(raw: &str) -> ColumnName {
    ColumnName::parse(raw).expect("a test column is a name")
}

fn june() -> TimeRange {
    TimeRange::new(
        Date::parse("2026-06-01").expect("a test date is a date"),
        Date::parse("2026-07-01").expect("a test date is a date"),
    )
    .expect("June is a range")
}

/// The certified source: one measure over one model, declared for exactly what it carries.
fn certified() -> PinnedDefinitions {
    let model = Model::new(
        ModelName::parse("subscriptions").expect("a test model is a model"),
        source("local"),
        TableName::parse("subscriptions").expect("a test table is a table"),
        BTreeSet::from([column("mrr_cents"), column("month"), column("status")]),
        Description::default(),
    );
    let metric = Metric::new(
        MetricName::parse("recurring_revenue").expect("a test metric is a name"),
        ModelName::parse("subscriptions").expect("a test model is a model"),
        Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("mrr_cents")))),
        Vec::new(),
        column("month"),
        BTreeSet::from([Grain::Month]),
        Vec::new(),
        None,
        Description::default(),
        Audience::Open,
    )
    .expect("no dimensions to duplicate");
    let definitions = Definitions::assemble(vec![model], vec![], vec![metric]).expect("the certified content holds together");
    let declared = MetadataCapabilities::of(
        DefinitionCapabilities::of([DefinitionKind::Structure, DefinitionKind::Metrics, DefinitionKind::Grains]),
        KnowledgeCapabilities::none(),
    );
    PinnedDefinitions::pin(
        version(),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source("certified"), Contribution::of(declared)),
    )
    .expect("the certified source pins")
}

/// The narrow source: structure and prose, no measures - the `DataHub` shape.
fn narrow() -> PinnedDefinitions {
    let model = Model::new(
        ModelName::parse("geo").expect("a test model is a model"),
        source("local"),
        TableName::parse("geo").expect("a test table is a table"),
        BTreeSet::from([column("region")]),
        Description::parse("where the customer is").expect("a description is a description"),
    );
    let definitions = Definitions::assemble(vec![model], vec![], vec![]).expect("the narrow content holds together");
    let declared = MetadataCapabilities::of(
        DefinitionCapabilities::of([DefinitionKind::Structure, DefinitionKind::Descriptions]),
        KnowledgeCapabilities::none(),
    );
    PinnedDefinitions::pin(
        version(),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source("datahub"), Contribution::of(declared)),
    )
    .expect("the narrow source pins")
}

/// The narrow source's content, declared under `certified()`'s name instead of its own -
/// disjoint elements (the `geo` model beside `certified`'s `subscriptions` metric), so neither
/// collision check trips. This is the probe the review of this PR found: `assemble` runs no
/// source-name uniqueness check of its own, only the per-element checks above, so composing
/// this beside `certified()` on `main` built a manifest recording ONE contributor for a
/// two-contributor bundle and returned `Ok` - the exact "two different compositions that
/// assemble identically are indistinguishable" gap `docs/adr/0011` built the manifest to close.
fn narrow_declaring_itself_certified() -> PinnedDefinitions {
    let model = Model::new(
        ModelName::parse("geo").expect("a test model is a model"),
        source("local"),
        TableName::parse("geo").expect("a test table is a table"),
        BTreeSet::from([column("region")]),
        Description::parse("where the customer is").expect("a description is a description"),
    );
    let definitions = Definitions::assemble(vec![model], vec![], vec![]).expect("the narrow content holds together");
    let declared = MetadataCapabilities::of(
        DefinitionCapabilities::of([DefinitionKind::Structure, DefinitionKind::Descriptions]),
        KnowledgeCapabilities::none(),
    );
    PinnedDefinitions::pin(
        version(),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source("certified"), Contribution::of(declared)),
    )
    .expect("the narrow source pins")
}

fn asked_by_a_person() -> RequestContext {
    RequestContext::of(PrincipalChain::of(
        Subject::verified("someone@example.com").expect("a test subject is a subject"),
    ))
}

#[test]
fn a_bundle_composed_of_a_narrow_source_and_a_certified_one_answers_a_question() {
    // The wave-one deployment, and the requirement this issue exists for: DataHub's structure
    // and prose beside the metrics certified here, in ONE bundle, and a question the certified
    // source certifies answered against it.
    let composed = assemble(&[certified(), narrow()]).expect("structure and measures compose");

    // The composed bundle carries BOTH contributors, records both in its manifest, and is a
    // different bundle than the certified source alone - the digest moved with the composition.
    assert_eq!(composed.manifest().count(), 2);
    assert_eq!(composed.manifest().entries().len(), 2);
    assert!(
        composed
            .definitions()
            .metric(&MetricName::parse("recurring_revenue").unwrap())
            .is_some()
    );
    assert!(composed.definitions().model(&ModelName::parse("geo").unwrap()).is_some());
    assert_ne!(composed.digest(), certified().digest());

    // And a question the certified source certifies is answered against the composed bundle.
    let question = Query::single(
        MetricName::parse("recurring_revenue").expect("a test metric is a name"),
        Grain::Month,
        june(),
        Vec::new(),
        Vec::new(),
    );
    let rows = RowSet::new(
        vec![String::from("period"), String::from("recurring_revenue")],
        vec![vec![Value::Text(String::from("2026-06")), Value::Integer(130_000_000)]],
    )
    .expect("one row and two columns is rectangular");
    let registry = Warehouses::of(FixedWarehouse::answering(source("local"), shared_posture(), rows));
    // No metric declares an anchor, so an empty report validates: the point is that the
    // composed bundle answered, not that the canned rows reproduced a certified number.
    let validated = verify_and_validate(composed, &registry).expect("a bundle with no anchors validates");
    let outcome = answer(
        &validated,
        &question,
        &asked_by_a_person(),
        &FixedBroker::GrantsShared,
        &registry,
        &sutura_domain::plan::RefusingCombiner,
        1 << 30,
        test_deadline(),
        &crate::spend::SpendLedger::no_budget(),
        sutura_domain::plan::Ceilings::DEFAULT,
    )
    .expect("the composed bundle answers")
    .into_outcome();
    assert!(
        matches!(outcome, ToolOutcome::Answer { .. }),
        "a certified question is answered, not {outcome:?}"
    );
}

#[test]
fn two_sources_defining_one_metric_are_refused_naming_both() {
    // `assemble` pairs every contributor with precedence 0 (`#2127`), so two contributors
    // always tie. Two definitions of one number is the failure this system exists to prevent -
    // and the refusal names both sources so nobody has to guess which won.
    let err = assemble(&[certified(), certified()]).expect_err("two definitions of revenue must not compose");
    match err {
        CompositionError::MetricCollision { metric, first, second } => {
            assert_eq!(metric.as_str(), "recurring_revenue");
            assert_eq!(first.as_str(), "certified");
            assert_eq!(second.as_str(), "certified");
        }
        other => panic!("expected a metric collision, got {other:?}"),
    }
}

#[test]
fn a_contributor_supplying_a_kind_it_did_not_declare_is_refused() {
    // The declaration-fidelity check runs per contributor: a source whose content carries
    // descriptions while it declared only structure is refused, naming the source - the
    // per-contributor half of `checked_against` that a check over the merged bundle could not
    // see, since the other contributor's descriptions would mask it.
    let model = Model::new(
        ModelName::parse("region").expect("a test model is a model"),
        source("local"),
        TableName::parse("region").expect("a test table is a table"),
        BTreeSet::from([column("id")]),
        Description::parse("a region, with prose").expect("a description is a description"),
    );
    let definitions = Definitions::assemble(vec![model], vec![], vec![]).expect("the lying content holds together");
    let lying = PinnedDefinitions::pin(
        version(),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(
            source("lying"),
            Contribution::of(MetadataCapabilities::of(
                DefinitionCapabilities::of([DefinitionKind::Structure]),
                KnowledgeCapabilities::none(),
            )),
        ),
    )
    .expect("a lying declaration still pins");
    let err = assemble(&[lying, narrow()]).expect_err("an undeclared kind must not compose");
    match err {
        CompositionError::Unfaithful { source, .. } => assert_eq!(source.as_str(), "lying"),
        other => panic!("expected an unfaithful declaration, got {other:?}"),
    }
}

#[test]
fn a_duplicated_source_is_refused_at_assembly() {
    // `assemble` has no source-name uniqueness check of its own - its collision checks above
    // are per element (a model, a metric), not per contributor name - so two bundles with
    // disjoint content that both declare themselves `certified` reach
    // `ContributionManifest::parse`'s own `DuplicateSource` refusal rather than composing a
    // one-entry manifest for what is actually two contributors. What keeps a duplicated name
    // off the served path is `Catalogs::parse` in `sutura-config` refusing it at configuration
    // time, before assembly ever runs - this is `assemble`'s own defence, reachable through the
    // public function directly, not only defence in depth behind that gate.
    let err = assemble(&[certified(), narrow_declaring_itself_certified()])
        .expect_err("two contributors under one declared name must not compose silently");
    match err {
        CompositionError::Manifest {
            cause: InvalidManifest::DuplicateSource { source_name },
        } => assert_eq!(source_name.as_str(), "certified"),
        other => panic!("expected a duplicated source to be refused, got {other:?}"),
    }
}

#[test]
fn two_sources_providing_the_same_model_are_refused_with_a_typed_element_kind() {
    // `ElementCollision::kind` used to be a `&'static str` - this crate had no test on the
    // variant at all, so this is new coverage as well as a test of the typed replacement.
    // Compile-time RED against a `main` with the old field: `ElementKind` does not exist there,
    // so `assert_eq!(kind, ElementKind::Model)` cannot compile. The mutation substitute is
    // reverting `kind` to `&'static str` and this assertion to `assert_eq!(kind, "model")` -
    // that version compiles and passes on both sides of the refactor, which is exactly why the
    // typed version is the one worth keeping.
    fn model_only(model_name: &str, contributor: &str) -> PinnedDefinitions {
        let model = Model::new(
            ModelName::parse(model_name).expect("a test model is a model"),
            source("local"),
            TableName::parse(model_name).expect("a test table is a table"),
            BTreeSet::from([column("id")]),
            Description::default(),
        );
        let definitions = Definitions::assemble(vec![model], vec![], vec![]).expect("one model holds together");
        let declared = MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure]),
            KnowledgeCapabilities::none(),
        );
        PinnedDefinitions::pin(
            version(),
            definitions,
            Knowledge::none(),
            ContributionManifest::single(source(contributor), Contribution::of(declared)),
        )
        .expect("a single model pins")
    }

    let err = assemble(&[model_only("geo", "alpha"), model_only("geo", "beta")])
        .expect_err("two sources providing the same model must not compose");
    match err {
        CompositionError::ElementCollision {
            kind,
            element,
            first,
            second,
        } => {
            assert_eq!(kind, ElementKind::Model);
            assert_eq!(element, "geo");
            assert_eq!(first.as_str(), "alpha");
            assert_eq!(second.as_str(), "beta");
        }
        other => panic!("expected an element collision, got {other:?}"),
    }
}

#[test]
fn two_sources_providing_the_same_relationship_are_refused_with_a_typed_element_kind() {
    // The model-collision test above leaves one mutation uncaught: a `check_no_element_collisions`
    // that always constructed `ElementKind::Model`, regardless of which of the six checks found
    // the collision, would still pass it - a model collision genuinely produces `ElementKind::Model`.
    // Measured directly: reverting every non-model `kind:` construction to `ElementKind::Model` and
    // running `just test` left the model-collision test (and the whole suite) green. This test
    // closes that gap with a different kind, so a collapse anywhere in the six checks has somewhere
    // to be caught.
    fn relationship_only(suffix: &str, contributor: &str) -> PinnedDefinitions {
        let origin = Model::new(
            ModelName::parse(format!("orders_{suffix}")).expect("a test model is a model"),
            source("local"),
            TableName::parse(format!("orders_{suffix}")).expect("a test table is a table"),
            BTreeSet::from([column("id"), column("customer_id")]),
            Description::default(),
        );
        let target = Model::new(
            ModelName::parse(format!("customers_{suffix}")).expect("a test model is a model"),
            source("local"),
            TableName::parse(format!("customers_{suffix}")).expect("a test table is a table"),
            BTreeSet::from([column("id")]),
            Description::default(),
        );
        let relationship = Relationship::new(
            RelationshipName::parse("fulfillment").expect("a test relationship is a name"),
            ModelName::parse(format!("orders_{suffix}")).expect("a test model is a model"),
            ModelName::parse(format!("customers_{suffix}")).expect("a test model is a model"),
            JoinType::ManyToOne,
            JoinKeys::of(vec![JoinKey::Equal {
                origin: column("customer_id"),
                target: column("id"),
            }])
            .expect("a test relationship declares one key"),
        );
        let definitions =
            Definitions::assemble(vec![origin, target], vec![relationship], vec![]).expect("one relationship holds together");
        let declared = MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure, DefinitionKind::Relationships]),
            KnowledgeCapabilities::none(),
        );
        PinnedDefinitions::pin(
            version(),
            definitions,
            Knowledge::none(),
            ContributionManifest::single(source(contributor), Contribution::of(declared)),
        )
        .expect("a single relationship pins")
    }

    // Each contributor names its own models (`orders_a`/`customers_a` vs `orders_b`/`customers_b`),
    // so no model collision fires first - only the shared relationship name does.
    let err = assemble(&[relationship_only("a", "alpha"), relationship_only("b", "beta")])
        .expect_err("two sources providing the same relationship must not compose");
    match err {
        CompositionError::ElementCollision {
            kind,
            element,
            first,
            second,
        } => {
            assert_eq!(kind, ElementKind::Relationship);
            assert_eq!(element, "fulfillment");
            assert_eq!(first.as_str(), "alpha");
            assert_eq!(second.as_str(), "beta");
        }
        other => panic!("expected an element collision, got {other:?}"),
    }
}

/// One model-only bundle under its own contributor name - factored out of the model/relationship
/// collision tests above so the weighted tests below reuse it rather than redeclaring it a third
/// time. `github.com/telekom/sutura#2127`.
///
/// The description embeds `contributor`, so two bundles colliding on the same `model_name`
/// still produce byte-DIFFERENT content: a winner test can assert on the surviving
/// description, not merely on which source name is left in the manifest - a manifest-only
/// assertion cannot tell "the right content won" from "the right label survived with the
/// wrong content underneath".
fn model_only(model_name: &str, contributor: &str) -> PinnedDefinitions {
    let model = Model::new(
        ModelName::parse(model_name).expect("a test model is a model"),
        source("local"),
        TableName::parse(model_name).expect("a test table is a table"),
        BTreeSet::from([column("id")]),
        Description::parse(format!("owned by {contributor}")).expect("a test description is a description"),
    );
    let definitions = Definitions::assemble(vec![model], vec![], vec![]).expect("one model holds together");
    let declared = MetadataCapabilities::of(
        DefinitionCapabilities::of([DefinitionKind::Structure, DefinitionKind::Descriptions]),
        KnowledgeCapabilities::none(),
    );
    PinnedDefinitions::pin(
        version(),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source(contributor), Contribution::of(declared)),
    )
    .expect("a single model pins")
}

#[test]
fn a_higher_precedence_contributor_silently_wins_a_model_collision_first_ranked_higher() {
    // `github.com/telekom/sutura#2127`: unlike `assemble` (every weight 0, always a tie),
    // `assemble_weighted_bounded` lets an unequal weight win a collision silently - no error,
    // and the composed definition is the higher-weight contributor's, not the other one's.
    let alpha = model_only("geo", "alpha");
    let beta = model_only("geo", "beta");
    let composed = assemble_weighted_bounded(
        &[(alpha, CatalogPrecedence::new(10)), (beta, CatalogPrecedence::new(1))],
        &[],
        DefinitionsByteBound::default(),
    )
    .expect("unequal precedence resolves the collision silently");
    assert_eq!(composed.manifest().count(), 1);
    assert_eq!(
        composed.manifest().entries().keys().next().map(SourceName::as_str),
        Some("alpha")
    );
    // Not just the manifest's source label - the surviving MODEL CONTENT is alpha's, proving
    // the winning value (not merely its name) made it into the composed result.
    let model = composed
        .definitions()
        .model(&ModelName::parse("geo").expect("a test model name is a name"))
        .expect("the winning model is present");
    assert_eq!(model.description(), "owned by alpha");
}

#[test]
fn a_higher_precedence_contributor_silently_wins_a_model_collision_second_ranked_higher() {
    // The same collision, weights swapped - precedence order decides the winner, not
    // contributor order in the slice. Proves the rule is "higher weight wins", not
    // "first argument wins" wearing a precedence costume.
    let alpha = model_only("geo", "alpha");
    let beta = model_only("geo", "beta");
    let composed = assemble_weighted_bounded(
        &[(alpha, CatalogPrecedence::new(1)), (beta, CatalogPrecedence::new(10))],
        &[],
        DefinitionsByteBound::default(),
    )
    .expect("unequal precedence resolves the collision silently");
    assert_eq!(composed.manifest().count(), 1);
    assert_eq!(
        composed.manifest().entries().keys().next().map(SourceName::as_str),
        Some("beta")
    );
    let model = composed
        .definitions()
        .model(&ModelName::parse("geo").expect("a test model name is a name"))
        .expect("the winning model is present");
    assert_eq!(model.description(), "owned by beta");
}

#[test]
fn equal_precedence_still_refuses_a_collision_by_name_under_the_weighted_entry_point() {
    // Equal weight is a tie, not a resolution - `assemble_weighted_bounded` refuses it exactly
    // as `assemble` (all-zero weight) always has, naming both sources.
    let alpha = model_only("geo", "alpha");
    let beta = model_only("geo", "beta");
    let err = assemble_weighted_bounded(
        &[(alpha, CatalogPrecedence::new(5)), (beta, CatalogPrecedence::new(5))],
        &[],
        DefinitionsByteBound::default(),
    )
    .expect_err("equal precedence on an actual collision must still refuse");
    match err {
        CompositionError::ElementCollision {
            kind,
            element,
            first,
            second,
        } => {
            assert_eq!(kind, ElementKind::Model);
            assert_eq!(element, "geo");
            assert_eq!(first.as_str(), "alpha");
            assert_eq!(second.as_str(), "beta");
        }
        other => panic!("expected an element collision, got {other:?}"),
    }
}

/// One metric-only bundle under its own contributor name, over the same model/column every
/// `metric_only` call shares - so two calls collide on the metric name while still being
/// byte-DIFFERENT content (the description embeds `contributor`), the same proof `model_only`
/// gives for elements. `github.com/telekom/sutura#2127`.
fn metric_only(contributor: &str) -> PinnedDefinitions {
    let model = Model::new(
        ModelName::parse("subscriptions").expect("a test model is a model"),
        source("local"),
        TableName::parse("subscriptions").expect("a test table is a table"),
        BTreeSet::from([column("mrr_cents"), column("month")]),
        Description::default(),
    );
    let metric = Metric::new(
        MetricName::parse("recurring_revenue").expect("a test metric is a name"),
        ModelName::parse("subscriptions").expect("a test model is a model"),
        Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("mrr_cents")))),
        Vec::new(),
        column("month"),
        BTreeSet::from([Grain::Month]),
        Vec::new(),
        None,
        Description::parse(format!("owned by {contributor}")).expect("a test description is a description"),
        Audience::Open,
    )
    .expect("no dimensions to duplicate");
    let definitions = Definitions::assemble(vec![model], vec![], vec![metric]).expect("one metric holds together");
    let declared = MetadataCapabilities::of(
        DefinitionCapabilities::of([
            DefinitionKind::Structure,
            DefinitionKind::Metrics,
            DefinitionKind::Grains,
            DefinitionKind::Descriptions,
        ]),
        KnowledgeCapabilities::none(),
    );
    PinnedDefinitions::pin(
        version(),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source(contributor), Contribution::of(declared)),
    )
    .expect("a single metric pins")
}

#[test]
fn a_higher_precedence_contributor_silently_wins_a_metric_collision() {
    // The same silent-win rule as the model tests above, over `resolve_metrics` rather than
    // `resolve_elements` - a distinct code path in `assemble_weighted`, so a model-only
    // regression here would not be caught by the model tests.
    let alpha = metric_only("alpha");
    let beta = metric_only("beta");
    let composed = assemble_weighted_bounded(
        &[(alpha, CatalogPrecedence::new(10)), (beta, CatalogPrecedence::new(1))],
        &[],
        DefinitionsByteBound::default(),
    )
    .expect("unequal precedence resolves the metric collision silently");
    assert_eq!(composed.manifest().count(), 1);
    assert_eq!(
        composed.manifest().entries().keys().next().map(SourceName::as_str),
        Some("alpha")
    );
    let metric = composed
        .definitions()
        .metric(&MetricName::parse("recurring_revenue").expect("a test metric name is a name"))
        .expect("the winning metric is present");
    assert_eq!(metric.description(), "owned by alpha");
}

#[test]
fn equal_precedence_still_refuses_a_metric_collision_under_the_weighted_entry_point() {
    // The metric-side equal-weight tie, through `assemble_weighted_bounded` directly (not
    // `assemble`, which only ever supplies weight 0) - proves ties are refused on the weighted
    // path itself, not merely inherited from `assemble_linked_bounded` defaulting every weight.
    let alpha = metric_only("alpha");
    let beta = metric_only("beta");
    let err = assemble_weighted_bounded(
        &[(alpha, CatalogPrecedence::new(7)), (beta, CatalogPrecedence::new(7))],
        &[],
        DefinitionsByteBound::default(),
    )
    .expect_err("equal precedence on an actual metric collision must still refuse");
    match err {
        CompositionError::MetricCollision { metric, first, second } => {
            assert_eq!(metric.as_str(), "recurring_revenue");
            assert_eq!(first.as_str(), "alpha");
            assert_eq!(second.as_str(), "beta");
        }
        other => panic!("expected a metric collision, got {other:?}"),
    }
}

/// A caveat-only bundle about `recurring_revenue`, named identically across contributors so two
/// calls collide - the knowledge-element counterpart of `model_only`/`metric_only`. Knowledge is
/// checked against the MERGED definitions, so this is meant to be composed alongside a
/// metric-providing contributor (`metric_only`/`certified`), never alone.
///
/// `Knowledge::assemble` validates a caveat's referent at construction time, before this
/// contributor's own (empty) `Definitions` is ever merged with the metric-providing one - so
/// this builds a throwaway `Definitions` carrying `recurring_revenue` for validation only. The
/// pinned bundle itself still reports no definitions: this contributor supplies knowledge, not
/// structure.
fn caveat_only(contributor: &str) -> PinnedDefinitions {
    let validation_only = {
        let model = Model::new(
            ModelName::parse("subscriptions").expect("a test model is a model"),
            source("local"),
            TableName::parse("subscriptions").expect("a test table is a table"),
            BTreeSet::from([column("mrr_cents"), column("month")]),
            Description::default(),
        );
        let metric = Metric::new(
            MetricName::parse("recurring_revenue").expect("a test metric is a name"),
            ModelName::parse("subscriptions").expect("a test model is a model"),
            Measure::Simple(Term::Aggregate(AggregatedColumn::new(Aggregate::Sum, column("mrr_cents")))),
            Vec::new(),
            column("month"),
            BTreeSet::from([Grain::Month]),
            Vec::new(),
            None,
            Description::default(),
            Audience::Open,
        )
        .expect("no dimensions to duplicate");
        Definitions::assemble(vec![model], vec![], vec![metric]).expect("the validation-only content holds together")
    };
    let caveat = Caveat::new(
        NoteName::parse("month_end_cutoff").expect("a test note name is a name"),
        vec![Referent::Metric {
            metric: MetricName::parse("recurring_revenue").expect("a test metric is a name"),
        }],
        NoteBody::parse(format!("as written by {contributor}")).expect("a test body is a body"),
    );
    let knowledge = Knowledge::assemble(
        &validation_only,
        KnowledgeInput::new(
            KnowledgeCapabilities::of([Capability::Caveats]),
            Vec::new(),
            vec![caveat],
            Vec::new(),
            Vec::new(),
        ),
    )
    .expect("a caveat about a declared metric holds together");
    let definitions = Definitions::assemble(vec![], vec![], vec![]).expect("an empty bundle holds together");
    let declared = MetadataCapabilities::of(
        DefinitionCapabilities::none(),
        KnowledgeCapabilities::of([Capability::Caveats]),
    );
    PinnedDefinitions::pin(
        version(),
        definitions,
        knowledge,
        ContributionManifest::single(source(contributor), Contribution::of(declared)),
    )
    .expect("a single caveat pins")
}

#[test]
fn a_higher_precedence_contributor_silently_wins_a_knowledge_element_collision() {
    // `resolve_elements` also covers caveats/glossary/absences/examples - the knowledge side of
    // the same rule, proven over a caveat specifically since that is the kind the mixed-catalog
    // shape (markdown knowledge over a physical model) actually layers.
    let base = metric_only("certified");
    let alpha = caveat_only("alpha");
    let beta = caveat_only("beta");
    let composed = assemble_weighted_bounded(
        &[
            (base, CatalogPrecedence::new(20)),
            (alpha, CatalogPrecedence::new(10)),
            (beta, CatalogPrecedence::new(1)),
        ],
        &[],
        DefinitionsByteBound::default(),
    )
    .expect("unequal precedence resolves the caveat collision silently");
    assert_eq!(
        composed.manifest().count(),
        2,
        "the losing caveat contributor drops out of the manifest"
    );
    let caveat = composed
        .knowledge()
        .caveats()
        .iter()
        .find_map(|(name, caveat)| (name.as_str() == "month_end_cutoff").then_some(caveat))
        .expect("the winning caveat is present");
    assert_eq!(caveat.body().as_str(), "as written by alpha");
}

#[test]
fn three_kinds_compose_with_non_colliding_entities_from_every_one_present() {
    // A three-contributor mix (the mixed-catalog-kinds shape `#2127` exists for) where every
    // entity is disjoint: nothing collides, so weight never has to break a tie, but every
    // contributor's own content must still survive into the composed bundle.
    let geo = model_only("geo", "datahub");
    let orders = model_only("orders", "rdbms");
    let composed = assemble_weighted_bounded(
        &[
            (certified(), CatalogPrecedence::new(20)),
            (geo, CatalogPrecedence::new(10)),
            (orders, CatalogPrecedence::new(5)),
        ],
        &[],
        DefinitionsByteBound::default(),
    )
    .expect("three non-colliding contributors compose");
    assert_eq!(composed.manifest().count(), 3);
    assert!(
        composed
            .definitions()
            .metric(&MetricName::parse("recurring_revenue").unwrap())
            .is_some()
    );
    assert!(composed.definitions().model(&ModelName::parse("geo").unwrap()).is_some());
    assert!(composed.definitions().model(&ModelName::parse("orders").unwrap()).is_some());
}

/// A contributor that declares nothing and supplies nothing - the "declared-empty catalog" case
/// `assemble_weighted`'s `losers`/`winners` bookkeeping comment calls out by name.
/// `github.com/telekom/sutura#2127` review: the manifest filter used to keep only `winners`,
/// which silently dropped a contributor like this one - it never wins anything, having nothing
/// to contribute - even though it never lost a collision either. Fixed to drop only a
/// contributor that actually lost one.
fn declared_empty(contributor: &str) -> PinnedDefinitions {
    let definitions = Definitions::assemble(vec![], vec![], vec![]).expect("an empty bundle holds together");
    let declared = MetadataCapabilities::of(DefinitionCapabilities::none(), KnowledgeCapabilities::none());
    PinnedDefinitions::pin(
        version(),
        definitions,
        Knowledge::none(),
        ContributionManifest::single(source(contributor), Contribution::of(declared)),
    )
    .expect("a declared-empty contributor pins")
}

#[test]
fn a_declared_empty_contributor_stays_in_the_manifest_without_colliding() {
    // `github.com/telekom/sutura#2127` review: a contributor that never enters a collision -
    // nothing to win, nothing to lose - must stay in the composed manifest. Before the fix, the
    // winners-only filter dropped it anyway, because it never won anything either.
    let alpha = model_only("geo", "alpha");
    let empty = declared_empty("quiet");
    let composed = assemble_weighted_bounded(
        &[(alpha, CatalogPrecedence::new(10)), (empty, CatalogPrecedence::new(0))],
        &[],
        DefinitionsByteBound::default(),
    )
    .expect("a non-colliding declared-empty contributor composes");
    assert_eq!(
        composed.manifest().count(),
        2,
        "a declared-empty contributor that never collided stays in the manifest"
    );
    assert!(
        composed.manifest().entries().keys().any(|name| name.as_str() == "quiet"),
        "expected the declared-empty contributor's own name still in the manifest"
    );
}

#[test]
fn a_single_declared_empty_contributor_does_not_become_no_contributors() {
    // The pre-existing single-kind/zero-precedence path through `assemble`
    // (`assemble_linked_bounded` under the hood, every weight 0): one declared-empty contributor
    // is not a collision, so it must not be read as "zero contributors" either.
    // `CompositionError::Manifest(InvalidManifest::NoContributors)` here would mean the
    // winners-only filter regression reduced a one-contributor input to an empty manifest, which
    // `CompositionError::Empty`'s own doc comment says is supposed to be unreachable from this
    // function.
    let empty = declared_empty("quiet");
    let composed = assemble(&[empty]).expect("a single declared-empty contributor composes, not NoContributors");
    assert_eq!(composed.manifest().count(), 1);
}
