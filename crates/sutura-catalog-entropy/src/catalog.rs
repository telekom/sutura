use std::collections::{BTreeMap, BTreeSet};

use sutura_domain::capabilities::{DefinitionCapabilities, DefinitionKind, MetadataCapabilities};
use sutura_domain::catalog::{Audience, Definitions, DefinitionsByteBound, InconsistentDefinitions};
use sutura_domain::definitions::NotDigestible;
use sutura_domain::knowledge::{InconsistentKnowledge, Knowledge, KnowledgeCapabilities, KnowledgeInput};
use sutura_domain::model::{
    DatasetName, IdentifierDialect, ModelName, ProjectName, QualifiedTable, SourceName, TableName, TableQualifier,
};
use sutura_domain::pinned::{
    CatalogKind, Contribution, ContributionManifest, DefinitionVersion, PinnedDefinitions, SemanticCatalog,
};

use crate::document::{ResolvedServer, Schema, resolve_server};
use crate::http::{ReadError, Reader, Snapshot};
use crate::model::{ModelError, bound_model};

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
    #[error("Entropy output port has no data contract")]
    NoContract,
    #[error("Entropy output port has no server")]
    NoServer,
    #[error("Entropy output port has no matching source binding")]
    Unbound,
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
    #[error("Entropy declares model {0} more than once")]
    DuplicateModel(ModelName),
    #[error("Entropy models exceed the configured definition budget")]
    ModelBudget,
    #[error("Entropy catalog has no queryable models")]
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
        }
    }

    #[must_use]
    pub const fn name(&self) -> &SourceName {
        &self.name
    }

    fn definitions(&self, snapshot: &Snapshot) -> Result<Definitions, CatalogError> {
        let mut models = Vec::new();
        let mut metrics = Vec::new();
        let mut relationships = Vec::new();
        let mut names = BTreeSet::new();
        let mut remaining = self.definition_bound.get();
        for product in snapshot.products() {
            for port in product.output_ports() {
                let contract = port
                    .contract_id()
                    .and_then(|id| snapshot.contracts().get(id))
                    .ok_or(CatalogError::NoContract)?;
                let server = resolve_server(port, contract)
                    .map_err(|cause| CatalogError::PortServer {
                        product: product.id().to_owned(),
                        port: port.name().to_owned(),
                        cause,
                    })?
                    .ok_or(CatalogError::NoServer)?;
                let mut matching = self.bindings.iter().filter(|binding| binding.matches(&server));
                let binding = matching.next().ok_or(CatalogError::Unbound)?;
                if matching.next().is_some() {
                    return Err(CatalogError::AmbiguousBinding);
                }
                let mut contract_models = BTreeMap::new();
                for schema in contract.schema() {
                    let name = ModelName::parse(schema.name()).map_err(|_cause| CatalogError::ModelName)?;
                    if !names.insert(name.clone()) {
                        return Err(CatalogError::DuplicateModel(name));
                    }
                    contract_models.insert(name.as_str().to_owned(), binding.kind.dialect());
                    let table = binding.kind.table(&server, schema)?;
                    let model = bound_model(schema, name, binding.source.clone(), table, binding.kind.dialect())?;
                    let model = model.with_audience(self.audience.clone());
                    let bytes = serde_json::to_vec(&model).map_err(|_cause| CatalogError::ModelBudget)?.len();
                    remaining = remaining.checked_sub(bytes).ok_or(CatalogError::ModelBudget)?;
                    models.push(model);
                }
                relationships.extend(crate::relationships::convert(contract, binding.kind.dialect())?);
                for metric in crate::metrics::certified(contract, &self.metric_property, &self.audience, &contract_models)? {
                    let bytes = serde_json::to_vec(&metric).map_err(|_cause| CatalogError::ModelBudget)?.len();
                    remaining = remaining.checked_sub(bytes).ok_or(CatalogError::ModelBudget)?;
                    metrics.push(metric);
                }
            }
        }
        if models.is_empty() {
            return Err(CatalogError::Empty);
        }
        Definitions::assemble_bounded(models, relationships, metrics, self.definition_bound).map_err(CatalogError::Definitions)
    }
}

impl SemanticCatalog for EntropyCatalog {
    type Error = CatalogError;

    const KIND: CatalogKind = CatalogKind::Declaring;

    fn capabilities() -> MetadataCapabilities {
        MetadataCapabilities::of(
            DefinitionCapabilities::of([DefinitionKind::Structure]).and_may_provide([
                DefinitionKind::Metrics,
                DefinitionKind::Relationships,
                DefinitionKind::Descriptions,
                DefinitionKind::ColumnTypes,
                DefinitionKind::ColumnDescriptions,
            ]),
            KnowledgeCapabilities::none(),
        )
    }

    fn load(&self) -> Result<PinnedDefinitions, Self::Error> {
        let definitions = self.definitions(&self.reader.snapshot()?)?;
        let knowledge = Knowledge::assemble(&definitions, KnowledgeInput::none()).map_err(CatalogError::Knowledge)?;
        PinnedDefinitions::pin(
            self.version.clone(),
            definitions,
            knowledge,
            ContributionManifest::single(self.name.clone(), Contribution::of(Self::capabilities())),
        )
        .map_err(CatalogError::Digest)
    }

    fn definitions_bound(&self) -> DefinitionsByteBound {
        self.definition_bound
    }
}
