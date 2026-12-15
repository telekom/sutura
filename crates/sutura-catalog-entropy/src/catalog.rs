use std::collections::{BTreeMap, BTreeSet};

use parking_lot::Mutex;
use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use sutura_domain::catalog::{Audience, Definitions, DefinitionsByteBound, InconsistentDefinitions};
use sutura_domain::definitions::NotDigestible;
use sutura_domain::knowledge::{InconsistentKnowledge, Knowledge, KnowledgeCapabilities, KnowledgeInput};
use sutura_domain::model::{
    DatasetName, IdentifierDialect, MetricName, ModelName, ProjectName, QualifiedTable, SourceName, TableName, TableQualifier,
};
use sutura_domain::pinned::{
    CatalogKind, Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions, SemanticCatalog,
};

use crate::annotation::Annotation;
use crate::concept::Concepts;
use crate::document::{Contract, ResolvedServer, Schema, resolve_server};
use crate::http::{ReadError, Reader, Snapshot};
use crate::model::{ModelError, bound_model, discovery_model};
use crate::ossie::{Executable, Executables};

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
    last_status: Mutex<Option<sutura_domain::pinned::CatalogLoadStatus>>,
}

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error(transparent)]
    Read(#[from] ReadError),
    #[error("Entropy server binding must match at least one field beyond the server type")]
    NoBindingFields,
    #[error("Entropy product {product:?} port {port:?} cannot resolve its server")]
    PortServer {
        product: String,
        port: String,
        #[source]
        cause: crate::document::ServerError,
    },
    #[error("Entropy output port matches more than one source binding")]
    AmbiguousBinding,
    #[error("Entropy server must supply a text value for {0}")]
    ServerField(&'static str),
    #[error("Entropy DuckDB catalog or schema qualifiers cannot identify the attached database file")]
    UnsupportedDuckdbLocation,
    #[error("Entropy schema has an invalid table identifier")]
    Table,
    #[error("Entropy schema has an invalid model name")]
    ModelName,
    #[error("Entropy relationship is unsupported, unresolved, or lacks unique target evidence")]
    Relationship,
    #[error("Entropy certified metric property is malformed or repeated")]
    MetricDocument,
    #[error("Entropy certified metric names a model outside its contract")]
    MetricModel,
    #[error("Entropy returned a semantic model for a loaded model that is malformed")]
    OssieDocument,
    #[error("Entropy semantic model metric {0} is also defined by a contract metric or another semantic model")]
    OssieMetricCollision(MetricName),
    #[error("Entropy semantic models exceed the metric entity budget")]
    OssieMetricBudget,
    #[error("Entropy declares model {0} more than once")]
    DuplicateModel(ModelName),
    #[error("Entropy models exceed the configured definition budget")]
    ModelBudget,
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
            last_status: Mutex::new(None),
        }
    }

    #[must_use]
    pub const fn name(&self) -> &SourceName {
        &self.name
    }

    fn definitions(&self, snapshot: &Snapshot, counts: &mut BTreeMap<&'static str, usize>) -> Result<Definitions, CatalogError> {
        let mut models = Vec::new();
        let mut metrics = Vec::new();
        let mut relationships = Vec::new();
        let mut names = BTreeSet::new();
        let mut executables = Executables::new();
        let mut remaining = self.definition_bound.get();
        for product in snapshot.products() {
            for port in product.output_ports() {
                let contract = port.contract_id().and_then(|id| snapshot.contracts().get(id));
                let Some(contract) = contract else {
                    bump(counts, "missing_contract");
                    continue;
                };
                let server = resolve_server(port, contract).map_err(|cause| CatalogError::PortServer {
                    product: product.id().to_owned(),
                    port: port.name().to_owned(),
                    cause,
                })?;
                let Some(server) = server else {
                    for schema in contract.schema() {
                        self.push_discovery_model(
                            snapshot.concepts(),
                            contract,
                            schema,
                            Some("missing_server"),
                            &mut names,
                            &mut models,
                            counts,
                            &mut remaining,
                        )?;
                    }
                    self.count_unexecutable_contract(contract, counts);
                    continue;
                };
                let mut matching = self.bindings.iter().filter(|binding| binding.matches(&server));
                let Some(binding) = matching.next() else {
                    for schema in contract.schema() {
                        self.push_discovery_model(
                            snapshot.concepts(),
                            contract,
                            schema,
                            Some("unbound_server"),
                            &mut names,
                            &mut models,
                            counts,
                            &mut remaining,
                        )?;
                    }
                    self.count_unexecutable_contract(contract, counts);
                    continue;
                };
                if matching.next().is_some() {
                    return Err(CatalogError::AmbiguousBinding);
                }
                let mut contract_models = BTreeMap::new();
                let mut contract_discovery_only = false;
                let mut contract_executables = Vec::new();
                for schema in contract.schema() {
                    let name = match ModelName::parse(schema.name()) {
                        Ok(name) => name,
                        Err(_cause) => {
                            bump(counts, "invalid_model_name");
                            contract_discovery_only = true;
                            continue;
                        }
                    };
                    if !names.insert(name.clone()) {
                        return Err(CatalogError::DuplicateModel(name));
                    }
                    contract_models.insert(name.as_str().to_owned(), binding.kind.dialect());
                    contract_executables.push((
                        schema.name().to_owned(),
                        Executable {
                            model: name.clone(),
                            dialect: binding.kind.dialect(),
                            columns: schema
                                .properties()
                                .iter()
                                .map(|property| property.physical_name().unwrap_or_else(|| property.name()).to_owned())
                                .collect(),
                        },
                    ));
                    let annotation =
                        Annotation::resolve(snapshot.concepts(), contract, schema, &mut |reason| bump(counts, reason));
                    let model = binding.model(&server, schema, name.clone(), &annotation);
                    let model = match model {
                        Ok(model) => model,
                        Err(_cause) => {
                            contract_discovery_only = true;
                            match discovery_model(schema, name, &annotation, &mut |reason| bump(counts, reason)) {
                                Ok(model) => {
                                    bump(counts, "unusable_physical_model");
                                    model
                                }
                                Err(_cause) => {
                                    bump(counts, "invalid_discovery_model");
                                    continue;
                                }
                            }
                        }
                    };
                    let model = model.with_audience(self.audience.clone());
                    let bytes = serde_json::to_vec(&model).map_err(|_cause| CatalogError::ModelBudget)?.len();
                    remaining = remaining.checked_sub(bytes).ok_or(CatalogError::ModelBudget)?;
                    models.push(model);
                }
                if contract_discovery_only {
                    self.count_unexecutable_contract(contract, counts);
                    continue;
                }
                if let Some(id) = port.contract_id() {
                    executables.extend(
                        contract_executables
                            .into_iter()
                            .map(|(schema, executable)| ((id.to_owned(), schema), executable)),
                    );
                }
                relationships.extend(crate::relationships::convert(contract, binding.kind.dialect())?);
                for metric in crate::metrics::certified(contract, &self.metric_property, &self.audience, &contract_models)? {
                    let bytes = serde_json::to_vec(&metric).map_err(|_cause| CatalogError::ModelBudget)?.len();
                    remaining = remaining.checked_sub(bytes).ok_or(CatalogError::ModelBudget)?;
                    metrics.push(metric);
                }
            }
        }
        let model_dialects: BTreeMap<String, IdentifierDialect> = executables
            .values()
            .map(|executable| (executable.model.as_str().to_owned(), executable.dialect))
            .collect();
        let mut taken: BTreeSet<MetricName> = metrics.iter().map(|metric| metric.name().clone()).collect();
        for metric in crate::ossie::metrics(
            snapshot.semantic_models(),
            &executables,
            &self.audience,
            &model_dialects,
            &mut taken,
            counts,
            sutura_http_client::DEFAULT_MAX_ENTITIES,
        )? {
            let bytes = serde_json::to_vec(&metric).map_err(|_cause| CatalogError::ModelBudget)?.len();
            remaining = remaining.checked_sub(bytes).ok_or(CatalogError::ModelBudget)?;
            metrics.push(metric);
        }
        for contract in snapshot.unreferenced_contracts().values() {
            for schema in contract.schema() {
                if ModelName::parse(schema.name()).is_ok_and(|name| names.contains(&name)) {
                    bump(counts, "duplicate_unreferenced_model");
                    continue;
                }
                self.push_discovery_model(
                    snapshot.concepts(),
                    contract,
                    schema,
                    None,
                    &mut names,
                    &mut models,
                    counts,
                    &mut remaining,
                )?;
            }
        }
        if models.is_empty() {
            return Err(CatalogError::Empty);
        }
        Definitions::assemble_bounded(models, relationships, metrics, self.definition_bound).map_err(CatalogError::Definitions)
    }

    fn push_discovery_model(
        &self,
        concepts: Option<&Concepts>,
        contract: &Contract,
        schema: &Schema,
        reason: Option<&'static str>,
        names: &mut BTreeSet<ModelName>,
        models: &mut Vec<sutura_domain::catalog::Model>,
        counts: &mut BTreeMap<&'static str, usize>,
        remaining: &mut usize,
    ) -> Result<(), CatalogError> {
        let name = match ModelName::parse(schema.name()) {
            Ok(name) => name,
            Err(_cause) => {
                bump(counts, "invalid_model_name");
                return Ok(());
            }
        };
        if !names.insert(name.clone()) {
            return Err(CatalogError::DuplicateModel(name));
        }
        let annotation = Annotation::resolve(concepts, contract, schema, &mut |reason| bump(counts, reason));
        match discovery_model(schema, name, &annotation, &mut |reason| bump(counts, reason)) {
            Ok(model) => {
                if let Some(reason) = reason {
                    bump(counts, reason);
                }
                let model = model.with_audience(self.audience.clone());
                let bytes = serde_json::to_vec(&model).map_err(|_cause| CatalogError::ModelBudget)?.len();
                *remaining = remaining.checked_sub(bytes).ok_or(CatalogError::ModelBudget)?;
                models.push(model);
            }
            Err(_cause) => bump(counts, "invalid_discovery_model"),
        }
        Ok(())
    }

    fn count_unexecutable_contract(&self, contract: &crate::document::Contract, counts: &mut BTreeMap<&'static str, usize>) {
        for schema in contract.schema() {
            for _ in schema.relationships() {
                bump(counts, "relationship_without_executable_model");
            }
        }
        for property in contract.custom_properties() {
            if property.property() == self.metric_property {
                let metric_count = property.value().as_array().map_or(1, Vec::len);
                for _ in 0..metric_count {
                    bump(counts, "metric_without_executable_model");
                }
            }
        }
    }
}

fn bump(counts: &mut BTreeMap<&'static str, usize>, reason: &'static str) {
    *counts.entry(reason).or_default() += 1;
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
        let mut counts = BTreeMap::new();
        let definitions = self.definitions(&self.reader.snapshot()?, &mut counts)?;
        let knowledge = Knowledge::assemble(&definitions, KnowledgeInput::none()).map_err(CatalogError::Knowledge)?;
        let pinned = PinnedDefinitions::pin(
            self.version.clone(),
            definitions,
            knowledge,
            ContributionManifest::single(self.name.clone(), Contribution::of(Self::capabilities())),
        )
        .map_err(CatalogError::Digest)?;
        let total = counts.values().sum();
        let status = sutura_domain::pinned::CatalogLoadStatus::new(total, counts);
        *self.last_status.lock() = Some(status);
        Ok(pinned)
    }

    fn definitions_bound(&self) -> DefinitionsByteBound {
        self.definition_bound
    }

    fn load_status(&self) -> sutura_domain::pinned::CatalogLoadStatus {
        self.last_status.lock().clone().unwrap_or_default()
    }
}
