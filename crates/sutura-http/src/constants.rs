//! Every path this service answers on, in one place.
//!
//! The version prefix is a constant rather than a literal at each mount point, and that is the
//! whole of the versioning story: a `v2` is a second module that mounts under a second prefix
//! beside this one, sharing the state, the layers and the generated document. Nothing existing has
//! to move, which is what "additive" means.
//!
//! The generated `OpenAPI` document is built from the same constants, so a path in the document and
//! a path in the router cannot disagree about where a handler lives.

/// The versioned API prefix.
pub const API_V1_PREFIX: &str = "/v1";

/// Liveness. Deliberately *outside* the version prefix.
///
/// A liveness probe is not part of the API contract - it is a property of the process, and it must
/// keep working across a version bump without an orchestrator being reconfigured. It is also the
/// one path that is not behind the access token, because a probe has no credential to present.
pub const HEALTH_PATH: &str = "/health";

/// Where the generated interface description is served, when it is served at all.
pub const OPENAPI_JSON_PATH: &str = "/openapi.json";

/// Where the browser interface over that description is served.
pub const SWAGGER_UI_PATH: &str = "/docs";

/// Where the agent surface (the MCP streamable-HTTP transport) is mounted, when it is mounted at all.
///
/// **Only compiled when the `agent` feature is on**, and only mounted when the deployment set
/// `server.agent_surface.enabled: true`. Without `security.inbound` it is served only on a
/// `single-user` deployment reachable from this host only or behind the token and the limiter, with no
/// impersonating source; anything else is a startup refusal (`AgentSurfaceWithoutInboundIdentity`),
/// not a silent skip. `/mcp` is the streamable-HTTP
/// transport's own conventional endpoint name, which is what an off-the-shelf MCP client already
/// tries by default. Not versioned under `API_V1_PREFIX`: MCP versions its own tool set by the
/// protocol's `protocolVersion` negotiation, a different axis, and it is not a route this crate
/// governs (one route offers many tools).
#[cfg(feature = "agent")]
pub const AGENT_MOUNT_PATH: &str = "/mcp";

/// Where the Flight surface is mounted, when it is mounted at all.
///
/// **Only compiled when the `flight` feature is on**, and only mounted when the deployment set
/// `server.flight_surface.enabled: true`. The literal `tonic` generates for
/// `arrow.flight.protocol.FlightService` - a gRPC service name, not a path this crate chose, so it
/// cannot be changed without the generated client code disagreeing. `security.inbound.mode` must be
/// `direct`; anything else is a startup refusal (`FlightSurfaceWithoutDirectInbound`), not a silent
/// skip. Not versioned under `API_V1_PREFIX`: Flight is a gRPC service, not a path this crate's own
/// REST versioning scheme reaches.
#[cfg(feature = "flight")]
pub const FLIGHT_MOUNT_PATH: &str = "/arrow.flight.protocol.FlightService";

/// Where the worker surface is mounted, when it is mounted at all.
///
/// **Only compiled when the `worker` feature is on.** The gRPC service name the query engine's
/// worker client dials, so, like [`FLIGHT_MOUNT_PATH`], not a path this crate chose.
#[cfg(feature = "worker")]
pub const WORKER_MOUNT_PATH: &str = "/worker.WorkerService";

/// The mount point of each group inside a version.
pub mod base_paths {
    /// What this catalog defines.
    pub const CATALOG: &str = "/catalog";
    /// Searches catalog models.
    pub const CATALOG_SEARCH: &str = "/catalog/search";
    /// How much of the last catalog load or refresh was dropped, by reason -
    /// `github.com/telekom/sutura#2138` part d.
    pub const CATALOG_STATUS: &str = "/catalog/status";
    /// The same drop, per element - URN, platform, element path, reason - behind its own scope,
    /// `sutura_app::Capability::DescribeCatalogStatusDetail` - `github.com/telekom/sutura#2138` part d.
    pub const CATALOG_STATUS_DETAIL: &str = "/catalog/status/detail";
    /// Asking one certified question.
    pub const QUERY: &str = "/query";
    /// Running one raw SQL statement - `docs/adr/0013`'s tool, off by default.
    pub const RUN_SQL: &str = "/sql/run";
}

#[cfg(test)]
mod tests {
    use super::{API_V1_PREFIX, HEALTH_PATH, OPENAPI_JSON_PATH, SWAGGER_UI_PATH, base_paths};

    #[test]
    fn every_path_starts_with_a_slash_and_does_not_end_with_one() {
        // An axum route with a trailing slash matches a different request than one without, and a
        // segment missing its leading slash silently concatenates with what it is nested under.
        // Both produce a route nobody can reach and no error anywhere.
        for path in [
            API_V1_PREFIX,
            HEALTH_PATH,
            OPENAPI_JSON_PATH,
            SWAGGER_UI_PATH,
            base_paths::CATALOG,
            base_paths::CATALOG_STATUS,
            base_paths::CATALOG_STATUS_DETAIL,
            base_paths::QUERY,
            base_paths::RUN_SQL,
        ] {
            assert!(path.starts_with('/'), "{path}");
            assert!(!path.ends_with('/'), "{path}");
        }
    }

    #[test]
    fn liveness_is_not_inside_the_version_prefix() {
        // Deliberate, and worth pinning: an orchestrator's probe must survive a version bump
        // without being reconfigured.
        assert!(!HEALTH_PATH.starts_with(API_V1_PREFIX));
    }
}
