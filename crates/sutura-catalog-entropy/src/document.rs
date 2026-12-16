use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use crate::concept::Definition;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    id: String,
    api_version: Option<String>,
    kind: Option<String>,
    data_product_specification: Option<String>,
    output_ports: Option<Vec<Port>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Port {
    name: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    contract_id: Option<String>,
    server: Option<BTreeMap<String, Value>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contract {
    id: Option<String>,
    api_version: Option<String>,
    kind: Option<String>,
    data_contract_specification: Option<String>,
    #[serde(default)]
    servers: Vec<Server>,
    schema: Option<Vec<Schema>>,
    #[serde(default)]
    custom_properties: Vec<CustomProperty>,
    #[serde(default)]
    authoritative_definitions: Vec<Definition>,
}

#[derive(Debug, Deserialize)]
pub struct Server {
    #[serde(rename = "type")]
    kind: String,
    #[serde(flatten)]
    fields: BTreeMap<String, Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schema {
    name: String,
    physical_name: Option<String>,
    description: Option<String>,
    #[serde(default)]
    properties: Vec<Column>,
    #[serde(default)]
    relationships: Vec<Value>,
    #[serde(default)]
    authoritative_definitions: Vec<Definition>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Column {
    name: String,
    physical_name: Option<String>,
    physical_type: Option<String>,
    logical_type: Option<String>,
    description: Option<String>,
    required: Option<bool>,
    primary_key: Option<bool>,
    unique: Option<bool>,
    #[serde(default)]
    relationships: Vec<Value>,
    #[serde(default)]
    authoritative_definitions: Vec<Definition>,
}

#[derive(Debug, Deserialize)]
pub struct CustomProperty {
    property: String,
    value: Value,
}

/// A server selected from an output port and its referenced contract.
#[derive(Debug, PartialEq, Eq)]
pub struct ResolvedServer<'a> {
    kind: &'a str,
    fields: BTreeMap<&'a str, &'a Value>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ServerError {
    #[error("the output port names a server without a type")]
    UntypedPort,
    #[error("the output port and data contract disagree on the server")]
    Conflict,
    #[error("the output port does not identify a unique contract server")]
    Ambiguous,
}

/// Resolve complementary server fields and require agreement wherever both sides declare a value.
pub fn resolve_server<'a>(port: &'a Port, contract: &'a Contract) -> Result<Option<ResolvedServer<'a>>, ServerError> {
    let Some(port_fields) = &port.server else {
        return match contract.servers.as_slice() {
            [] => Ok(None),
            [server] if port.kind.as_deref().is_none_or(|kind| kind == server.kind) => Ok(Some(ResolvedServer {
                kind: &server.kind,
                fields: fields(&server.fields).collect(),
            })),
            [_] => Err(ServerError::Conflict),
            _ => Err(ServerError::Ambiguous),
        };
    };
    let kind = port
        .kind
        .as_deref()
        .filter(|kind| !kind.is_empty())
        .ok_or(ServerError::UntypedPort)?;
    let mut matching = contract.servers.iter().filter(|server| {
        server.kind == kind
            && port_fields
                .iter()
                .all(|(name, value)| server.fields.get(name).is_none_or(|other| other == value))
    });
    let server = matching.next();
    if matching.next().is_some() {
        return Err(ServerError::Ambiguous);
    }
    if server.is_none() && !contract.servers.is_empty() {
        return Err(ServerError::Conflict);
    }
    let fields = server
        .into_iter()
        .flat_map(|server| fields(&server.fields))
        .chain(fields(port_fields))
        .collect();
    Ok(Some(ResolvedServer { kind, fields }))
}

fn fields(values: &BTreeMap<String, Value>) -> impl Iterator<Item = (&str, &Value)> {
    values.iter().map(|(name, value)| (name.as_str(), value))
}

#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
pub enum SpecificationError {
    #[error("the marketplace returned legacy DPS; ODPS v1 is required")]
    LegacyProduct,
    #[error("the marketplace returned legacy DCS; ODCS v3 is required")]
    LegacyContract,
    #[error("the marketplace product must declare kind DataProduct and an ODPS v1 version")]
    Product,
    #[error("the marketplace contract must declare kind DataContract and an ODCS v3 version")]
    Contract,
}

fn check_version(kind: Option<&str>, version: Option<&str>, expected: &str, major: &str) -> bool {
    kind == Some(expected)
        && version.is_some_and(|version| {
            let mut parts = version.split('.');
            parts.next() == Some(major)
                && parts.next().is_some_and(|part| part.parse::<u32>().is_ok())
                && parts.next().is_some_and(|part| part.parse::<u32>().is_ok())
                && parts.next().is_none()
        })
}

impl Product {
    pub fn check_specification(&self) -> Result<(), SpecificationError> {
        if self.data_product_specification.is_some() {
            return Err(SpecificationError::LegacyProduct);
        }
        check_version(self.kind.as_deref(), self.api_version.as_deref(), "DataProduct", "v1")
            .then_some(())
            .ok_or(SpecificationError::Product)
    }
    pub const fn id(&self) -> &str {
        self.id.as_str()
    }
    /// Whether a list entry is a whole product document: it names its specification and its output
    /// ports. A bare or cut-down entry does not, and is fetched by ID, so no port server is bound
    /// that the product's own document would conflict with.
    pub const fn carries_specification(&self) -> bool {
        self.kind.is_some() && self.api_version.is_some() && self.output_ports.is_some()
    }
    pub fn output_ports(&self) -> &[Port] {
        self.output_ports.as_deref().unwrap_or_default()
    }
}

impl Port {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn contract_id(&self) -> Option<&str> {
        self.contract_id.as_deref()
    }
}

impl Contract {
    pub fn check_specification(&self) -> Result<(), SpecificationError> {
        if self.data_contract_specification.is_some() {
            return Err(SpecificationError::LegacyContract);
        }
        check_version(self.kind.as_deref(), self.api_version.as_deref(), "DataContract", "v3")
            .then_some(())
            .ok_or(SpecificationError::Contract)
    }
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }
    /// Whether a list entry is a whole contract document: it names its specification and its schema
    /// list. A cut-down entry does not, and is fetched by ID rather than trusted as an empty contract.
    pub const fn carries_specification(&self) -> bool {
        self.kind.is_some() && self.api_version.is_some() && self.schema.is_some()
    }
    pub fn servers(&self) -> &[Server] {
        &self.servers
    }
    pub fn schema(&self) -> &[Schema] {
        self.schema.as_deref().unwrap_or_default()
    }
    pub fn custom_properties(&self) -> &[CustomProperty] {
        &self.custom_properties
    }
    pub fn authoritative_definitions(&self) -> &[Definition] {
        &self.authoritative_definitions
    }
}

impl Server {
    pub const fn kind(&self) -> &str {
        self.kind.as_str()
    }
    pub const fn fields(&self) -> &BTreeMap<String, Value> {
        &self.fields
    }
}

impl Schema {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn physical_name(&self) -> Option<&str> {
        self.physical_name.as_deref()
    }
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
    pub fn properties(&self) -> &[Column] {
        &self.properties
    }
    pub fn relationships(&self) -> &[Value] {
        &self.relationships
    }
    pub fn authoritative_definitions(&self) -> &[Definition] {
        &self.authoritative_definitions
    }
}

impl Column {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn physical_name(&self) -> Option<&str> {
        self.physical_name.as_deref()
    }
    pub fn physical_type(&self) -> Option<&str> {
        self.physical_type.as_deref()
    }
    pub fn logical_type(&self) -> Option<&str> {
        self.logical_type.as_deref()
    }
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }
    pub const fn required(&self) -> Option<bool> {
        self.required
    }
    pub const fn primary_key(&self) -> Option<bool> {
        self.primary_key
    }
    pub const fn unique(&self) -> Option<bool> {
        self.unique
    }
    pub fn relationships(&self) -> &[Value] {
        &self.relationships
    }
    pub fn authoritative_definitions(&self) -> &[Definition] {
        &self.authoritative_definitions
    }
}

impl CustomProperty {
    pub fn property(&self) -> &str {
        &self.property
    }
    pub const fn value(&self) -> &Value {
        &self.value
    }
}

impl ResolvedServer<'_> {
    pub const fn kind(&self) -> &str {
        self.kind
    }
    pub const fn fields(&self) -> &BTreeMap<&str, &Value> {
        &self.fields
    }
}
