use std::collections::{BTreeMap, BTreeSet};

use super::{DataHubPlatform, InvalidDataHubPlatform, InvalidPlatformInstanceKey, PlatformInstanceKey};

/// Metadata-only `DataHub` scope by platform; an empty instance set selects every instance on that platform.
pub type PlatformScope = BTreeMap<DataHubPlatform, BTreeSet<PlatformInstanceKey>>;

/// Why a metadata discovery scope cannot be applied.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidPlatformScope {
    #[error("requires `metadata_only: true`")]
    RequiresMetadataOnly,
    #[error("is read only when `kind` is `datahub`")]
    OnOtherKind,
    #[error("is empty - remove the key for an unscoped catalog, or name a platform")]
    Empty,
    #[error("has key `{written}`, which is not a platform name: {cause}")]
    InvalidPlatform {
        written: String,
        #[source]
        cause: InvalidDataHubPlatform,
    },
    #[error("writes platform `{platform}` twice")]
    DuplicatePlatform { platform: DataHubPlatform },
    #[error("entry `{platform}` has invalid instance `{written}`: {cause}")]
    InvalidInstance {
        platform: DataHubPlatform,
        written: String,
        #[source]
        cause: InvalidPlatformInstanceKey,
    },
    #[error("entry `{platform}` writes instance `{instance}` twice")]
    DuplicateInstance { platform: DataHubPlatform, instance: String },
}
