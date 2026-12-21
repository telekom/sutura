use std::collections::{BTreeMap, BTreeSet};

use parking_lot::Mutex;
use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use sutura_domain::catalog::{Audience, Definitions, DefinitionsByteBound, InconsistentDefinitions, Metric, Model, Relationship};
use sutura_domain::definitions::NotDigestible;
use sutura_domain::knowledge::{InconsistentKnowledge, Knowledge, KnowledgeCapabilities, KnowledgeInput};
use sutura_domain::model::{
    DatasetName, IdentifierDialect, MetricName, ModelName, ProjectName, QualifiedTable, RelationshipName, SourceName, TableName,
    TableQualifier,
};
use sutura_domain::pinned::{
    CatalogKind, Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions, SemanticCatalog,
};

use crate::annotation::Annotation;
use crate::concept::Concepts;
use crate::document::{Contract, Port, Product, ResolvedServer, Schema, resolve_server};
use crate::http::{ReadError, Reader, Snapshot};
use crate::model::{ModelError, bound_model, discovery_model};
use crate::ossie::{Executable, Executables};
use crate::report::{Report, SkipReason};

/// The most times one load is assembled: the first, and one more for each metric or relationship the
/// consistency check names.
const MAX_ASSEMBLIES: usize = 32;

/// A server predicate and the source that was checked against that server's kind.
#[derive(Debug)]
pub struct Binding {
    kind: Backend,
    declared_kind: String,
    fields: BTreeMap<String, String>,
    source: SourceName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    BigQuery,
    Postgres,
    Duckdb,
}

impl Backend {
    const fn dialect(self) -> IdentifierDialect {
        match self {
            Self::BigQuery => IdentifierDialect::BigQuery,
            Self::Postgres => IdentifierDialect::Postgres,
            Self::Duckdb => IdentifierDialect::Conservative,
        }
    }

    fn table(self, server: &ResolvedServer<'_>, schema: &Schema) -> Result<QualifiedTable, CatalogError> {
        let field = |key| {
            server
                .fields()
                .get(key)
                .and_then(|value| value.as_str())
                .ok_or(CatalogError::ServerField(key))
        };
        let table = schema.physical_name().unwrap_or_else(|| schema.name());
        let table = TableName::parse_for_dialect(table, self.dialect()).map_err(|_cause| CatalogError::Table)?;
        let dataset = |key| DatasetName::parse_for_dialect(field(key)?, self.dialect()).map_err(|_cause| CatalogError::Table);
        let qualifier = match self {
            Self::BigQuery => Some(TableQualifier::in_project(
                ProjectName::parse(field("project")?).map_err(|_cause| CatalogError::Table)?,
                dataset("dataset")?,
            )),
            Self::Postgres => Some(TableQualifier::in_dataset(dataset("schema")?)),
            Self::Duckdb if server.fields().contains_key("schema") || server.fields().contains_key("catalog") => {
                return Err(CatalogError::UnsupportedDuckdbLocation);
            }
            Self::Duckdb => None,
        };
        Ok(QualifiedTable::new(qualifier, table))
    }
}

impl Binding {
    /// Only construct a binding from a declaration whose source kind matches the server kind.
    pub fn new(
        kind: Backend,
        declared_kind: String,
        fields: BTreeMap<String, String>,
        source: SourceName,
    ) -> Result<Self, CatalogError> {
        if fields.is_empty() {
            return Err(CatalogError::NoBindingFields);
        }
        Ok(Self {
            kind,
            declared_kind,
            fields,
            source,
        })
    }

    fn model(
        &self,
        server: &ResolvedServer<'_>,
        schema: &Schema,
        name: ModelName,
        annotation: &Annotation,
    ) -> Result<sutura_domain::catalog::Model, CatalogError> {
        let table = self.kind.table(server, schema)?;
        bound_model(schema, name, self.source.clone(), table, self.kind.dialect(), annotation).map_err(CatalogError::Model)
    }

    fn matches(&self, server: &ResolvedServer<'_>) -> bool {
        self.declared_kind == server.kind()
            && self.fields.iter().all(|(field, expected)| {
                server.fields().get(field.as_str()).is_some_and(|value| {
                    value.as_str().is_some_and(|text| text == expected)
                        || value.as_i64().is_some_and(|number| number.to_string() == *expected)
                })
            })
    }
}

/// A marketplace catalog snapshot over explicitly bound ODCS tables.
#[derive(Debug)]
pub struct EntropyCatalog {
    name: SourceName,
    version: DefinitionVersion,
    reader: Reader,
    bindings: Vec<Binding>,
    definition_bound: DefinitionsByteBound,
    metric_property: String,
    audience: Audience,
    reassembly_rounds: usize,
    last_status: Mutex<Option<sutura_domain::pinned::CatalogLoadStatus>>,
}

/// Why a load is refused. Only a failure of the whole read, a budget, or an empty result is here: a bad
/// item is a [`SkipReason`] in the load's [`Report`], not an error.
#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error(transparent)]
    Read(#[from] ReadError),
    #[error("Entropy server binding must match at least one field beyond the server type")]
    NoBindingFields,
    #[error("Entropy server must supply a text value for {0}")]
    ServerField(&'static str),
    #[error("Entropy DuckDB catalog or schema qualifiers cannot identify the attached database file")]
    UnsupportedDuckdbLocation,
    #[error("Entropy schema has an invalid table identifier")]
    Table,
    #[error("Entropy certified metric property is malformed or repeated")]
    MetricDocument,
    #[error("Entropy certified metric names a model outside its contract")]
    MetricModel,
    #[error("Entropy semantic models exceed the metric entity budget")]
    OssieMetricBudget,
    #[error("Entropy models exceed the configured definition budget")]
    ModelBudget,
    #[error("Entropy definitions stayed inconsistent after the most assemblies a load may take")]
    Reassembly,
    #[error("Entropy catalog has no usable models")]
    Empty,
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error("Entropy definitions are inconsistent")]
    Definitions(#[source] InconsistentDefinitions),
    #[error("Entropy knowledge is inconsistent")]
    Knowledge(#[source] InconsistentKnowledge),
    #[error("Entropy definitions cannot be pinned")]
    Digest(#[source] NotDigestible),
}

impl CatalogError {
    /// Why a schema that cannot be bound to its table stays metadata only.
    const fn unusable(&self) -> SkipReason {
        match self {
            Self::ServerField(_) => SkipReason::ServerField,
            Self::UnsupportedDuckdbLocation => SkipReason::UnsupportedDuckdbLocation,
            _ => SkipReason::UnusablePhysicalModel,
        }
    }
}

/// How one contract is reached: as discovery metadata with no query route, or bound to a source.
enum Route<'a> {
    Discovery(SkipReason),
    Bound {
        index: usize,
        binding: &'a Binding,
        server: ResolvedServer<'a>,
    },
}

impl PartialEq for Route<'_> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Discovery(left), Self::Discovery(right)) => left == right,
            (
                Self::Bound {
                    index: left,
                    server: left_server,
                    ..
                },
                Self::Bound {
                    index: right,
                    server: right_server,
                    ..
                },
            ) => left == right && left_server == right_server,
            _ => false,
        }
    }
}

struct Reach<'a> {
    product: &'a Product,
    port: &'a Port,
    contract: &'a Contract,
    route: Route<'a>,
}

/// A contract that some port reaches and every port reaching it routes the same way.
struct Served<'a> {
    contract: &'a Contract,
    route: Route<'a>,
}

/// The contracts a load serves, by contract id.
type Plan<'a> = BTreeMap<&'a str, Served<'a>>;

/// The contracts a port reaches that the plan does not serve, by contract id. They are served no
/// route, but their names stay claimed.
type Withheld<'a> = BTreeMap<&'a str, &'a Contract>;

/// The held metric names, ASCII-lowercased, then every name a reached contract declares.
type MetricClaims = (BTreeSet<String>, BTreeSet<MetricName>);

/// A schema, as the id of its contract and its name.
type SchemaKey<'a> = (&'a str, &'a str);

/// Metrics and relationships the consistency check named as the cause of a refusal. A load that hit
/// one is assembled again without them.
#[derive(Default)]
struct Exclusions {
    metrics: BTreeSet<MetricName>,
    relationships: BTreeSet<RelationshipName>,
}

impl Exclusions {
    /// Whether `cause` names a metric or relationship not yet excluded, which is now.
    fn absorb(&mut self, cause: &InconsistentDefinitions) -> bool {
        use InconsistentDefinitions as Cause;
        match cause {
            Cause::DuplicateMetric { metric }
            | Cause::DuplicateDimension { metric, .. }
            | Cause::UnknownModel { metric, .. }
            | Cause::UnknownTermModel { metric, .. }
            | Cause::UnknownMeasureColumn { metric, .. }
            | Cause::UnknownRequiredFilterColumn { metric, .. }
            | Cause::UnknownTimeColumn { metric, .. }
            | Cause::NoGrains { metric }
            | Cause::UnknownRelationship { metric, .. }
            | Cause::UnknownDimensionColumn { metric, .. }
            | Cause::RelationshipNotFromMetricModel { metric, .. }
            | Cause::JoinWouldDuplicateRows { metric, .. }
            | Cause::ChainDoesNotJoinUp { metric, .. }
            | Cause::EmptyAllowlist { metric, .. }
            | Cause::TooManyValues { metric, .. }
            | Cause::DimensionShadowsTimeBucket { metric, .. }
            | Cause::DimensionShadowsMeasure { metric, .. }
            | Cause::TwoDimensionsOneLabel { metric, .. }
            | Cause::LabelShadowsTable { metric, .. }
            | Cause::MetricLabelSpellsName { metric, .. }
            | Cause::CrossModelTermHasNoEmptyValue { metric, .. }
            | Cause::CrossModelTermDoesNotReaggregate { metric, .. }
            | Cause::AnchorOnCrossModelRatio { metric } => self.metrics.insert(metric.clone()),
            Cause::MetricsOneLabel { metrics } | Cause::MetricsOneName { metrics } => {
                let mut added = false;
                for metric in metrics {
                    added |= self.metrics.insert(metric.clone());
                }
                added
            }
            Cause::DimensionLabelsDisagree { first, second, .. } => {
                let first = self.metrics.insert(first.clone());
                let second = self.metrics.insert(second.clone());
                first || second
            }
            Cause::DuplicateRelationship { relationship }
            | Cause::RelationshipFromUnknownModel { relationship, .. }
            | Cause::RelationshipToUnknownModel { relationship, .. }
            | Cause::RelationshipUnknownColumn { relationship, .. }
            | Cause::RelationshipComparisonContradicted { relationship, .. }
            | Cause::RelationshipObjectStoreModel { relationship, .. } => self.relationships.insert(relationship.clone()),
            // Leave nothing out: a model or the byte bound, or a shared calendar, which no metric here
            // declares. `Metric::new` raises `MetricShadowsTimeBucket`, so it reaches the compile step
            // and never this assembly.
            Cause::DuplicateModel { .. }
            | Cause::UnknownPrimaryKeyColumn { .. }
            | Cause::MetricShadowsTimeBucket { .. }
            | Cause::DefinitionsTooLarge { .. }
            | Cause::SharedCalendarNotReachable { .. }
            | Cause::SharedCalendarsShareASource { .. }
            | Cause::NoSharedCalendarOnSource { .. }
            | Cause::SharedCalendarsDisagreeOnTimeType { .. } => false,
        }
    }
}

/// What one assembly reads besides the snapshot.
struct Context<'a> {
    concepts: Option<&'a Concepts>,
    excluded: &'a Exclusions,
    dropped: &'a BTreeSet<SchemaKey<'a>>,
    held: &'a BTreeSet<String>,
}

/// What one assembly has built so far.
struct Parts {
    models: Vec<Model>,
    relationships: Vec<Relationship>,
    metrics: Vec<Metric>,
    executables: Executables,
    remaining: usize,
}

impl EntropyCatalog {
    pub const fn new(
        name: SourceName,
        version: DefinitionVersion,
        reader: Reader,
        bindings: Vec<Binding>,
        definition_bound: DefinitionsByteBound,
        metric_property: String,
        audience: Audience,
    ) -> Self {
        Self {
            name,
            version,
            reader,
            bindings,
            definition_bound,
            metric_property,
            audience,
            reassembly_rounds: MAX_ASSEMBLIES,
            last_status: Mutex::new(None),
        }
    }

    /// Lowers how many times a load is assembled before it is refused.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn with_assemblies(mut self, rounds: usize) -> Self {
        self.reassembly_rounds = rounds;
        self
    }

    #[must_use]
    pub const fn name(&self) -> &SourceName {
        &self.name
    }

    /// The definitions of one snapshot. Concept text never refuses the load: when it leaves a later
    /// model or metric without room, the whole load is built again without it.
    fn definitions(&self, snapshot: &Snapshot, report: &mut Report) -> Result<Definitions, CatalogError> {
        let ambiguous = snapshot.concepts().map_or(0, Concepts::ambiguous_iris);
        if ambiguous > 0 {
            report.count_many(SkipReason::AmbiguousConceptIri.code(), ambiguous);
        }
        let mut attempt = Report::default();
        match self.settle(snapshot, snapshot.concepts(), &mut attempt) {
            Err(CatalogError::ModelBudget | CatalogError::Definitions(InconsistentDefinitions::DefinitionsTooLarge { .. }))
                if snapshot.concepts().is_some() =>
            {
                let definitions = self.settle(snapshot, None, report)?;
                report.count(SkipReason::ConceptTextOverBudget.code());
                Ok(definitions)
            }
            outcome => {
                report.merge(attempt);
                outcome
            }
        }
    }

    /// Assembles, and while the consistency check refuses one metric or relationship by name, assembles
    /// again without it. The check names one cause per round, so the rounds are capped: a load that
    /// still has causes after that many assemblies is refused as [`CatalogError::Reassembly`], with the
    /// last assembly's skips kept in the report.
    fn settle(&self, snapshot: &Snapshot, concepts: Option<&Concepts>, report: &mut Report) -> Result<Definitions, CatalogError> {
        let mut excluded = Exclusions::default();
        let mut last = Report::default();
        for _ in 0..self.reassembly_rounds {
            let mut attempt = Report::default();
            let outcome = self.assemble(snapshot, concepts, &excluded, &mut attempt);
            if let Err(CatalogError::Definitions(cause)) = &outcome
                && excluded.absorb(cause)
            {
                last = attempt;
                continue;
            }
            report.merge(attempt);
            return outcome;
        }
        report.merge(last);
        Err(CatalogError::Reassembly)
    }

    /// How a port reaches its contract, or why it does not.
    fn route<'a>(&'a self, port: &'a Port, contract: &'a Contract) -> Result<Route<'a>, SkipReason> {
        let Some(server) = resolve_server(port, contract).map_err(SkipReason::from)? else {
            return Ok(Route::Discovery(SkipReason::MissingServer));
        };
        let mut matching = self
            .bindings
            .iter()
            .enumerate()
            .filter(|(_, binding)| binding.matches(&server));
        let Some((index, binding)) = matching.next() else {
            return Ok(Route::Discovery(SkipReason::UnboundServer));
        };
        if matching.next().is_some() {
            return Err(SkipReason::AmbiguousBinding);
        }
        Ok(Route::Bound { index, binding, server })
    }

    /// The contracts to serve. A port whose contract is missing, whose server conflicts or is ambiguous,
    /// or whose server matches several bindings is skipped, and so are all the ports of a contract they
    /// route differently: nothing is bound on a guess.
    fn plan<'a>(&'a self, snapshot: &'a Snapshot, report: &mut Report) -> (Plan<'a>, Withheld<'a>) {
        let mut reached: BTreeMap<&str, Vec<Reach<'a>>> = BTreeMap::new();
        for product in snapshot.products() {
            for port in product.output_ports() {
                let Some((id, contract)) = port
                    .contract_id()
                    .and_then(|id| snapshot.contracts().get(id).map(|contract| (id, contract)))
                else {
                    report.skip(SkipReason::MissingContract, product.id(), Some(port.name()));
                    continue;
                };
                match self.route(port, contract) {
                    Ok(route) => reached.entry(id).or_default().push(Reach {
                        product,
                        port,
                        contract,
                        route,
                    }),
                    Err(reason) => report.skip(reason, product.id(), Some(port.name())),
                }
            }
        }
        let mut plan = Plan::new();
        for (id, ports) in reached {
            let agree = ports
                .first()
                .is_some_and(|first| ports.iter().all(|reach| reach.route == first.route));
            if agree {
                if let Some(first) = ports.into_iter().next() {
                    plan.insert(
                        id,
                        Served {
                            contract: first.contract,
                            route: first.route,
                        },
                    );
                }
            } else {
                for reach in &ports {
                    report.skip(SkipReason::AmbiguousBinding, reach.product.id(), Some(reach.port.name()));
                }
            }
        }
        let withheld = snapshot
            .products()
            .iter()
            .flat_map(Product::output_ports)
            .filter_map(Port::contract_id)
            .filter(|id| !plan.contains_key(id))
            .filter_map(|id| snapshot.contracts().get_key_value(id))
            .map(|(id, contract)| (id.as_str(), contract))
            .collect();
        (plan, withheld)
    }

    fn assemble(
        &self,
        snapshot: &Snapshot,
        concepts: Option<&Concepts>,
        excluded: &Exclusions,
        report: &mut Report,
    ) -> Result<Definitions, CatalogError> {
        let (plan, withheld) = self.plan(snapshot, report);
        let dropped = contested(&plan, &withheld, snapshot, report);
        let (held, declared) = self.metric_claims(&plan, &withheld);
        let cx = Context {
            concepts,
            excluded,
            dropped: &dropped,
            held: &held,
        };
        let mut parts = Parts {
            models: Vec::new(),
            relationships: Vec::new(),
            metrics: Vec::new(),
            executables: Executables::new(),
            remaining: self.definition_bound.get(),
        };
        for (&id, served) in &plan {
            match &served.route {
                Route::Discovery(reason) => {
                    for schema in served.contract.schema() {
                        if !dropped.contains(&(id, schema.name())) {
                            self.push_discovery_model(&cx, id, served.contract, schema, Some(*reason), &mut parts, report)?;
                        }
                    }
                    self.count_unexecutable_contract(id, served.contract, report);
                }
                Route::Bound { binding, server, .. } => {
                    self.bind_contract(&cx, id, served.contract, binding, server, &mut parts, report)?;
                }
            }
        }
        let model_dialects: BTreeMap<String, IdentifierDialect> = parts
            .executables
            .values()
            .map(|executable| (executable.model.as_str().to_owned(), executable.dialect))
            .collect();
        let claimed: BTreeSet<MetricName> = parts
            .metrics
            .iter()
            .map(|metric| metric.name().clone())
            .chain(declared)
            .collect();
        for metric in crate::ossie::metrics(
            snapshot.semantic_models(),
            &parts.executables,
            &self.audience,
            &model_dialects,
            &claimed,
            &excluded.metrics,
            report,
            sutura_http_client::DEFAULT_MAX_ENTITIES,
        )? {
            let bytes = serde_json::to_vec(&metric).map_err(|_cause| CatalogError::ModelBudget)?.len();
            parts.remaining = parts.remaining.checked_sub(bytes).ok_or(CatalogError::ModelBudget)?;
            parts.metrics.push(metric);
        }
        for (id, contract) in snapshot.unreferenced_contracts() {
            for schema in contract.schema() {
                if !dropped.contains(&(id.as_str(), schema.name())) {
                    self.push_discovery_model(&cx, id, contract, schema, None, &mut parts, report)?;
                }
            }
        }
        if parts.models.is_empty() {
            return Err(CatalogError::Empty);
        }
        Definitions::assemble_bounded(parts.models, parts.relationships, parts.metrics, self.definition_bound)
            .map_err(CatalogError::Definitions)
    }

    /// The metric names to hold, and every name a reached contract declares. A name declared by more
    /// than one contract, or by one that is withheld or has no query route, is held: no contract serves
    /// it. Names are compared with ASCII case folded, so a bound contract's `Revenue` is held by a
    /// withheld contract's `revenue`: the withheld contract still claims the name, and no other
    /// contract serves a name that is claimed. Two bound contracts declaring case twins are held for
    /// the same reason. One contract's own case twins are left to the consistency check.
    /// Every declared name is claimed against the semantic-model metrics, whatever became of the
    /// contract that wrote it.
    fn metric_claims(&self, plan: &Plan<'_>, withheld: &Withheld<'_>) -> MetricClaims {
        let mut writers: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        let mut held = BTreeSet::new();
        let mut declared = BTreeSet::new();
        let reached = plan
            .iter()
            .map(|(&id, served)| (id, served.contract, matches!(served.route, Route::Bound { .. })))
            .chain(withheld.iter().map(|(&id, &contract)| (id, contract, false)));
        for (id, contract, bound) in reached {
            for name in crate::metrics::declared_names(contract, &self.metric_property) {
                let folded = name.as_str().to_ascii_lowercase();
                let repeated = !declared.insert(name);
                if repeated || !bound {
                    held.insert(folded.clone());
                }
                writers.entry(folded).or_default().insert(id);
            }
        }
        held.extend(writers.into_iter().filter(|(_, ids)| ids.len() > 1).map(|(name, _)| name));
        (held, declared)
    }

    /// Builds the models, relationships and certified metrics of a contract whose server matched one
    /// binding. A schema that cannot be a model, or that the table cannot be built for, is left out or
    /// kept as metadata only, and then the contract's relationships and metrics are left out with it.
    fn bind_contract(
        &self,
        cx: &Context<'_>,
        id: &str,
        contract: &Contract,
        binding: &Binding,
        server: &ResolvedServer<'_>,
        parts: &mut Parts,
        report: &mut Report,
    ) -> Result<(), CatalogError> {
        let dialect = binding.kind.dialect();
        let mut contract_models = BTreeMap::new();
        let mut discovery_only = false;
        let mut contract_executables = Vec::new();
        for schema in contract.schema() {
            let Ok(name) = ModelName::parse(schema.name()) else {
                report.skip(SkipReason::InvalidModelName, id, Some(schema.name()));
                discovery_only = true;
                continue;
            };
            if cx.dropped.contains(&(id, schema.name())) {
                discovery_only = true;
                continue;
            }
            contract_models.insert(name.as_str().to_owned(), dialect);
            contract_executables.push((
                schema.name().to_owned(),
                Executable {
                    model: name.clone(),
                    dialect,
                    columns: schema
                        .properties()
                        .iter()
                        .map(|property| property.physical_name().unwrap_or_else(|| property.name()).to_owned())
                        .collect(),
                },
            ));
            let annotation = Annotation::resolve(cx.concepts, contract, schema, &mut |reason| report.count(reason));
            let built = build_within(&annotation, parts.remaining, report, |annotation, report| {
                let (model, discovery_only) = match binding.model(server, schema, name.clone(), annotation) {
                    Ok(model) => (model, false),
                    Err(cause) => match discovery_model(schema, name.clone(), annotation, &mut |reason| report.count(reason)) {
                        Ok(model) => {
                            report.skip(cause.unusable(), id, Some(schema.name()));
                            (model, true)
                        }
                        Err(_cause) => {
                            report.skip(SkipReason::InvalidDiscoveryModel, id, Some(schema.name()));
                            return None;
                        }
                    },
                };
                Some((model.with_audience(self.audience.clone()), discovery_only))
            })?;
            let Some((model, only, bytes)) = built else {
                discovery_only = true;
                continue;
            };
            discovery_only |= only;
            parts.remaining = parts.remaining.checked_sub(bytes).ok_or(CatalogError::ModelBudget)?;
            parts.models.push(model);
        }
        if discovery_only {
            self.count_unexecutable_contract(id, contract, report);
            return Ok(());
        }
        parts.executables.extend(
            contract_executables
                .into_iter()
                .map(|(schema, executable)| ((id.to_owned(), schema), executable)),
        );
        let converted = crate::relationships::convert(contract, dialect);
        for schema in converted.refused {
            report.skip(SkipReason::InvalidRelationship, id, Some(schema));
        }
        for join in converted.joins {
            if cx.excluded.relationships.contains(join.name()) {
                report.skip(SkipReason::InconsistentRelationship, id, Some(join.name().as_str()));
            } else {
                parts.relationships.push(join);
            }
        }
        for metric in crate::metrics::certified(contract, id, &self.metric_property, &self.audience, &contract_models, report) {
            if cx.held.contains(&metric.name().as_str().to_ascii_lowercase()) {
                report.skip(SkipReason::ContestedMetric, id, Some(metric.name().as_str()));
                continue;
            }
            if cx.excluded.metrics.contains(metric.name()) {
                report.skip(SkipReason::InconsistentMetric, id, Some(metric.name().as_str()));
                continue;
            }
            let bytes = serde_json::to_vec(&metric).map_err(|_cause| CatalogError::ModelBudget)?.len();
            parts.remaining = parts.remaining.checked_sub(bytes).ok_or(CatalogError::ModelBudget)?;
            parts.metrics.push(metric);
        }
        Ok(())
    }

    fn push_discovery_model(
        &self,
        cx: &Context<'_>,
        id: &str,
        contract: &Contract,
        schema: &Schema,
        reason: Option<SkipReason>,
        parts: &mut Parts,
        report: &mut Report,
    ) -> Result<(), CatalogError> {
        let Ok(name) = ModelName::parse(schema.name()) else {
            report.skip(SkipReason::InvalidModelName, id, Some(schema.name()));
            return Ok(());
        };
        let annotation = Annotation::resolve(cx.concepts, contract, schema, &mut |reason| report.count(reason));
        let built = build_within(&annotation, parts.remaining, report, |annotation, attempt| {
            discovery_model(schema, name.clone(), annotation, &mut |reason| attempt.count(reason))
                .ok()
                .map(|model| (model.with_audience(self.audience.clone()), ()))
        })?;
        let Some((model, (), bytes)) = built else {
            report.skip(SkipReason::InvalidDiscoveryModel, id, Some(schema.name()));
            return Ok(());
        };
        if let Some(reason) = reason {
            report.skip(reason, id, Some(schema.name()));
        }
        parts.remaining = parts.remaining.checked_sub(bytes).ok_or(CatalogError::ModelBudget)?;
        parts.models.push(model);
        Ok(())
    }

    fn count_unexecutable_contract(&self, id: &str, contract: &Contract, report: &mut Report) {
        for schema in contract.schema() {
            for _ in schema.relationships() {
                report.skip(SkipReason::RelationshipWithoutExecutableModel, id, Some(schema.name()));
            }
        }
        for property in contract.custom_properties() {
            if property.property() == self.metric_property {
                let metric_count = property.value().as_array().map_or(1, Vec::len);
                for _ in 0..metric_count {
                    report.skip(SkipReason::MetricWithoutExecutableModel, id, None);
                }
            }
        }
    }
}

/// The schemas whose model name more than one schema claims. None of the claimants is served, in
/// whatever order the products came: a name two contracts both write is not one either may keep. A
/// contract several ports reach the same way is one claimant. A contract no port reaches yields to
/// every routed claimant, and contests the name only with its own kind. A contract a port reaches but
/// the plan does not serve (ambiguous or conflicting server) still claims its names: what became of
/// one claimant never frees the name for another.
fn contested<'a>(
    plan: &Plan<'a>,
    withheld: &Withheld<'a>,
    snapshot: &'a Snapshot,
    report: &mut Report,
) -> BTreeSet<SchemaKey<'a>> {
    let mut claims: BTreeMap<ModelName, Vec<SchemaKey<'a>>> = BTreeMap::new();
    let claimants = plan
        .iter()
        .map(|(&id, served)| (id, served.contract))
        .chain(withheld.iter().map(|(&id, &contract)| (id, contract)));
    for (id, contract) in claimants {
        for schema in contract.schema() {
            if let Ok(name) = ModelName::parse(schema.name()) {
                claims.entry(name).or_default().push((id, schema.name()));
            }
        }
    }
    let mut dropped = BTreeSet::new();
    let mut drop_all = |claimants: &[SchemaKey<'a>], report: &mut Report| {
        for &(id, schema) in claimants {
            if !withheld.contains_key(id) {
                report.skip(SkipReason::DuplicateModel, id, Some(schema));
                dropped.insert((id, schema));
            }
        }
    };
    for claimants in claims.values().filter(|claimants| claimants.len() > 1) {
        drop_all(claimants, report);
    }
    let mut standalone: BTreeMap<ModelName, Vec<SchemaKey<'a>>> = BTreeMap::new();
    let mut yielded = Vec::new();
    for (id, contract) in snapshot.unreferenced_contracts() {
        for schema in contract.schema() {
            let Ok(name) = ModelName::parse(schema.name()) else {
                continue;
            };
            if claims.contains_key(&name) {
                yielded.push((id.as_str(), schema.name()));
            } else {
                standalone.entry(name).or_default().push((id.as_str(), schema.name()));
            }
        }
    }
    for claimants in standalone.values().filter(|claimants| claimants.len() > 1) {
        drop_all(claimants, report);
    }
    for (id, schema) in yielded {
        report.skip(SkipReason::DuplicateUnreferencedModel, id, Some(schema));
        dropped.insert((id, schema));
    }
    dropped
}

/// A model, what its builder returned beside it, and its serialized size; `None` for a schema that
/// cannot be a model at all.
type Built<T> = Option<(Model, T, usize)>;

/// Builds one model with its concept text. Text that would push the definitions budget over is
/// dropped and counted, and the model is built without it. Only the counts of the build that is kept
/// are merged. With no text to drop, a model over the budget is the caller's refusal, as before.
fn build_within<T>(
    annotation: &Annotation,
    remaining: usize,
    report: &mut Report,
    build: impl Fn(&Annotation, &mut Report) -> Option<(Model, T)>,
) -> Result<Built<T>, CatalogError> {
    let mut attempt = Report::default();
    let Some((model, extra)) = build(annotation, &mut attempt) else {
        report.merge(attempt);
        return Ok(None);
    };
    let bytes = serialized_len(&model)?;
    if bytes <= remaining || annotation.is_empty() {
        report.merge(attempt);
        return Ok(Some((model, extra, bytes)));
    }
    report.count(SkipReason::ConceptTextOverBudget.code());
    let mut plain = Report::default();
    let rebuilt = build(&Annotation::default(), &mut plain);
    report.merge(plain);
    rebuilt
        .map(|(model, extra)| serialized_len(&model).map(|bytes| (model, extra, bytes)))
        .transpose()
}

fn serialized_len(model: &Model) -> Result<usize, CatalogError> {
    serde_json::to_vec(model)
        .map(|bytes| bytes.len())
        .map_err(|_cause| CatalogError::ModelBudget)
}

impl SemanticCatalog for EntropyCatalog {
    type Error = CatalogError;

    const KIND: CatalogKind = CatalogKind::Declaring;

    fn capabilities() -> MetadataCapabilities {
        MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure]).and_may_provide([
                DefinitionKind::Metrics,
                DefinitionKind::RequiredFilters,
                DefinitionKind::Grains,
                DefinitionKind::AllowedValues,
                DefinitionKind::Anchors,
                DefinitionKind::Relationships,
                DefinitionKind::Cardinality,
                DefinitionKind::Descriptions,
                DefinitionKind::ColumnTypes,
                DefinitionKind::ColumnDescriptions,
            ]),
            KnowledgeCapabilities::none(),
        )
    }

    fn load(&self) -> Result<PinnedDefinitions, Self::Error> {
        let snapshot = self.reader.snapshot()?;
        let mut built = Report::default();
        let outcome = self.definitions(&snapshot, &mut built);
        let mut report = snapshot.into_skipped();
        report.merge(built);
        report.log(&self.name);
        *self.last_status.lock() = Some(report.status());
        let definitions = outcome?;
        let knowledge = Knowledge::assemble(&definitions, KnowledgeInput::none()).map_err(CatalogError::Knowledge)?;
        let pinned = PinnedDefinitions::pin(
            self.version.clone(),
            definitions,
            knowledge,
            ContributionManifest::single(self.name.clone(), Contribution::of(Self::capabilities())),
        )
        .map_err(CatalogError::Digest)?;
        Ok(pinned)
    }

    fn definitions_bound(&self) -> DefinitionsByteBound {
        self.definition_bound
    }

    fn load_status(&self) -> sutura_domain::pinned::CatalogLoadStatus {
        self.last_status.lock().clone().unwrap_or_default()
    }
}

#[cfg(test)]
mod exclusions_tests;
