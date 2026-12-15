use sutura_catalog_entropy::catalog::{Backend, Binding, EntropyCatalog};
use sutura_catalog_entropy::concept::ConceptLinkBase;
use sutura_catalog_entropy::http::Reader;
use sutura_config::SourceKind;
use sutura_config::catalog::EntropyAuth;
use sutura_http_client::delegation::{ExchangeClient, TokenEndpoint};
use sutura_http_client::token::{ClientAuth, ClientCredentials, Scopes, TokenSource};
use sutura_http_client::{DEFAULT_MAX_RESPONSE_BYTES, DEFAULT_TIMEOUT_SECONDS, Endpoint, ReadBounds, rotating_agent};

pub(super) fn open(
    settings: &sutura_config::CatalogSettings,
    outbound: Option<&sutura_tls::Declared>,
) -> Result<EntropyCatalog, String> {
    let name = settings.name();
    let setting = format!("catalogs.{name}");
    let entropy = settings
        .entropy()
        .ok_or_else(|| format!("{setting} requires Entropy settings"))?;
    let endpoint =
        Endpoint::parse(settings.endpoint().unwrap_or_default()).map_err(|cause| format!("{setting}.endpoint: {cause}"))?;
    let bounds = ReadBounds::parse(
        settings.deadline_seconds().unwrap_or(DEFAULT_TIMEOUT_SECONDS),
        settings.max_response_bytes().unwrap_or(DEFAULT_MAX_RESPONSE_BYTES),
    )
    .map_err(|cause| format!("{setting}: {cause}"))?;
    let (agent, rotation) =
        rotating_agent(bounds, outbound.cloned()).map_err(|cause| format!("Entropy outbound TLS: {cause}"))?;
    let credential = match entropy.auth() {
        EntropyAuth::ApiKey { file } => {
            TokenSource::fixed(crate::password_file::read_key(&format!("{setting}.api_key_file"), file)?)
                .map_err(|cause| format!("{setting}.api_key_file: {cause}"))?
        }
        EntropyAuth::Oidc(oidc) => {
            let endpoint =
                TokenEndpoint::parse(oidc.token_endpoint()).map_err(|cause| format!("{setting}.oidc.token_endpoint: {cause}"))?;
            let scopes = Scopes::parse(oidc.scope().into_iter().flat_map(|scope| scope.split(' ')))
                .map_err(|cause| format!("{setting}.oidc.scope: {cause}"))?;
            let secret =
                crate::password_file::read_key(&format!("{setting}.oidc.client_secret_file"), oidc.client_secret_file())?;
            let client =
                ExchangeClient::new(oidc.client_id(), secret).map_err(|cause| format!("{setting}.oidc.client_id: {cause}"))?;
            TokenSource::ClientCredentials(ClientCredentials::at(
                endpoint,
                client,
                scopes,
                ClientAuth::Basic,
                agent.clone(),
            ))
        }
    };
    let link_base = entropy
        .semantic_concepts()
        .map(ConceptLinkBase::parse)
        .transpose()
        .map_err(|cause| format!("{setting}.concept_link_base: {cause}"))?;
    let bindings = entropy
        .bindings()
        .iter()
        .map(|binding| {
            let kind = binding.server().kind();
            let (backend, source_kind) = match kind {
                "bigquery" => (Backend::BigQuery, SourceKind::BigQuery),
                "postgres" | "postgresql" => (Backend::Postgres, SourceKind::Postgres),
                "duckdb" => (Backend::Duckdb, SourceKind::Duckdb),
                _ => return Err(format!("{setting}: Entropy cannot query server type {kind:?}")),
            };
            if binding.source_kind() != source_kind {
                return Err(format!(
                    "{setting}: server type {kind:?} does not match source {} ({})",
                    binding.source(),
                    binding.source_kind().as_str()
                ));
            }
            let declared_kind = kind;
            let fields: std::collections::BTreeMap<_, _> = binding
                .server()
                .fields()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect();
            if let Some(database) = binding.postgres_database()
                && fields.get("database").map(String::as_str) != Some(database)
            {
                return Err(format!(
                    "{setting}: a PostgreSQL binding must match its source's configured database"
                ));
            }
            Binding::new(backend, declared_kind.to_owned(), fields, binding.source().clone())
                .map_err(|cause| format!("{setting}: {cause}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    crate::rotation::drive_rotation("security.outbound.transport_anchors (entropy reader)", rotation);
    Ok(EntropyCatalog::new(
        name.clone(),
        settings.version().clone(),
        Reader::new(endpoint, agent, credential, bounds)
            .with_semantic_models(entropy.semantic_models())
            .with_semantic_concepts(link_base),
        bindings,
        settings.max_definitions_bytes(),
        settings
            .metric_property()
            .ok_or_else(|| format!("{setting}.metric_property is required"))?
            .to_owned(),
        settings
            .audience()
            .cloned()
            .ok_or_else(|| format!("{setting}.audience is required"))?,
    ))
}

#[cfg(test)]
mod tests;
